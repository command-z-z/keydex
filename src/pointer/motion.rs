//! Absolute motion in compositor coordinates, including other displays to
//! the left of the origin. Both drag endpoints are checked before any input.
use super::{Action, ButtonState, Desktop, Input, Point, Pointer, Result, ensure, time};
use std::{
    process::Command,
    time::{Duration, Instant},
};

type Position = (u32, u32);

pub(super) struct Target {
    pub(super) pos: Position,
    pub(super) extent: Position,
}

impl Target {
    pub(super) fn new(desktop: &Desktop, p: Point) -> Result<Self> {
        let (x, y, w, h) = desktop.pointer_position(p)?;
        Ok(Self {
            pos: (x, y),
            extent: (w, h),
        })
    }

    pub(super) fn current(&self, desktop: &Desktop, p: Point) -> Option<Position> {
        // Sway does not report pointer coordinates in its IPC. A single move
        // is safer than starting animation at an invented cursor position.
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let output = Command::new("hyprctl")
            .args(["-j", "cursorpos"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        #[derive(serde::Deserialize)]
        struct Cursor {
            x: i32,
            y: i32,
        }
        let Cursor { x, y } = serde_json::from_slice(&output.stdout).ok()?;
        self.origin(
            Point {
                x: desktop.screen.x + p.x,
                y: desktop.screen.y + p.y,
            },
            Point { x, y },
        )
    }

    pub(super) fn origin(&self, end: Point, start: Point) -> Option<Position> {
        let axis = |pos: u32, from: i32, to: i32| {
            u32::try_from(i64::from(pos) + i64::from(from) - i64::from(to)).ok()
        };
        let x = axis(self.pos.0, start.x, end.x)?;
        let y = axis(self.pos.1, start.y, end.y)?;
        (x < self.extent.0 && y < self.extent.1).then_some((x, y))
    }
}

pub(super) fn interpolate(from: Position, to: Position, t: f64) -> Position {
    let smooth = t * t * (3. - 2. * t);
    let axis =
        |a: u32, b: u32| (f64::from(a) + (f64::from(b) - f64::from(a)) * smooth).round() as u32;
    (axis(from.0, to.0), axis(from.1, to.1))
}

// On error or unwind, send a release while the pointer is still connected.
struct HeldButton {
    pointer: super::ZwlrVirtualPointerV1,
    button: u32,
    conn: wayland_client::Connection,
}
impl Drop for HeldButton {
    fn drop(&mut self) {
        self.pointer
            .button(time(), self.button, ButtonState::Released);
        self.pointer.frame();
        let _ = self.conn.flush();
    }
}

impl Pointer {
    pub fn drag(
        &mut self,
        desktop: &Desktop,
        from: Point,
        to: Point,
        button: Action,
        duration_ms: u64,
    ) -> Result<()> {
        ensure!(
            button.is_drag()
                || matches!(
                    button,
                    Action::LeftClick | Action::RightClick | Action::MiddleClick
                ),
            "unsupported drag button"
        );
        let start = Target::new(desktop, from)?;
        let target = Target::new(desktop, to)?;
        let origin = start.pos;
        self.move_to(start, None, 0)?;
        let held = HeldButton {
            pointer: self.pointer.clone(),
            button: button.button(),
            conn: self.conn.clone(),
        };
        self.pointer
            .button(time(), held.button, ButtonState::Pressed);
        self.pointer.frame();
        self.queue.roundtrip(&mut Input)?;
        self.move_to(target, Some(origin), duration_ms)?;
        drop(held);
        self.queue.roundtrip(&mut Input)?;
        Ok(())
    }

    pub(super) fn move_to(
        &mut self,
        target: Target,
        start: Option<Position>,
        duration_ms: u64,
    ) -> Result<()> {
        let (w, h) = target.extent;
        if let Some(origin) = start
            && origin != target.pos
            && duration_ms > 0
        {
            let duration = Duration::from_millis(duration_ms);
            let begin = Instant::now();
            let mut last = origin;
            loop {
                let wait = duration
                    .saturating_sub(begin.elapsed())
                    .min(Duration::from_millis(8));
                std::thread::sleep(wait);
                let elapsed = begin.elapsed();
                if elapsed >= duration {
                    break;
                }
                let step = interpolate(
                    origin,
                    target.pos,
                    elapsed.as_secs_f64() / duration.as_secs_f64(),
                );
                if step == target.pos {
                    break;
                }
                if step != last {
                    self.pointer.motion_absolute(time(), step.0, step.1, w, h);
                    self.pointer.frame();
                    self.conn.flush()?;
                    last = step;
                }
            }
        }
        self.pointer
            .motion_absolute(time(), target.pos.0, target.pos.1, w, h);
        self.pointer.frame();
        self.queue.roundtrip(&mut Input)?;
        Ok(())
    }
}
