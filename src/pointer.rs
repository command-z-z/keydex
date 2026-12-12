//! Wayland virtual pointer. No device file, input group or helper daemon.
mod modifiers;
mod motion;

use crate::{desktop::Desktop, session::Point};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use motion::Target;
use std::time::Duration;
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_pointer::{Axis, AxisSource, ButtonState},
        wl_registry,
    },
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum Action {
    LeftClick,
    RightClick,
    MiddleClick,
    DoubleClick,
    TripleClick,
    CtrlClick,
    ShiftClick,
    AltClick,
    Drag,
    DragRight,
    DragMiddle,
    BoxSelect,
    MoveMouse,
}

// Linux input-event-codes.h, BTN_LEFT through BTN_MIDDLE.
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
const MIDDLE: u32 = 0x112;

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftClick => "Left click",
            Self::RightClick => "Right click",
            Self::MiddleClick => "Middle click",
            Self::DoubleClick => "Double click",
            Self::TripleClick => "Triple click",
            Self::CtrlClick => "Ctrl + click",
            Self::ShiftClick => "Shift + click",
            Self::AltClick => "Alt + click",
            Self::Drag => "Drag",
            Self::DragRight => "Drag (right)",
            Self::DragMiddle => "Drag (middle)",
            Self::BoxSelect => "Box select",
            Self::MoveMouse => "Move only",
        }
    }

    pub fn is_drag(self) -> bool {
        matches!(
            self,
            Self::Drag | Self::DragRight | Self::DragMiddle | Self::BoxSelect
        )
    }

    fn button(self) -> u32 {
        match self {
            Self::RightClick | Self::DragRight => RIGHT,
            Self::MiddleClick | Self::DragMiddle => MIDDLE,
            _ => LEFT,
        }
    }

    fn count(self) -> u8 {
        match self {
            Self::DoubleClick => 2,
            Self::TripleClick => 3,
            Self::MoveMouse => 0,
            drag if drag.is_drag() => 0,
            _ => 1,
        }
    }

    fn modifier(self) -> Option<&'static str> {
        use xkbcommon::xkb;
        match self {
            Self::CtrlClick => Some(xkb::MOD_NAME_CTRL),
            Self::AltClick => Some(xkb::MOD_NAME_ALT),
            Self::ShiftClick => Some(xkb::MOD_NAME_SHIFT),
            _ => None,
        }
    }
}

struct Input;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Input {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Input: ZwlrVirtualPointerManagerV1);
delegate_noop!(Input: ZwlrVirtualPointerV1);

pub fn check() -> Result<()> {
    let conn = Connection::connect_to_env().context("connect to Wayland")?;
    let (globals, _) = registry_queue_init::<Input>(&conn)?;
    for protocol in ["zwlr_layer_shell_v1", "zwlr_virtual_pointer_manager_v1"] {
        ensure!(
            globals
                .contents()
                .with_list(|items| items.iter().any(|g| g.interface == protocol)),
            "missing Wayland protocol {protocol}"
        );
        println!("{protocol}: available");
    }
    Ok(())
}

// Wayland input time is a 32-bit millisecond counter. Keep the same
// monotonic origin between invocations so two separate clicks stay separate.
fn time() -> u32 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    (t.tv_sec as u32)
        .wrapping_mul(1000)
        .wrapping_add(t.tv_nsec as u32 / 1_000_000)
}
#[test]
fn pointer_clock_is_consistent_across_processes() {
    use rustix::time::{ClockId, clock_gettime};
    fn now() -> u32 {
        let t = clock_gettime(ClockId::Monotonic);
        ((t.tv_sec as u64) * 1000 + t.tv_nsec as u64 / 1_000_000) as u32
    }
    let start = now();
    let stamp = time();
    assert!(stamp.wrapping_sub(start) <= now().wrapping_sub(start));
}

pub struct Pointer {
    conn: Connection,
    globals: GlobalList,
    queue: wayland_client::EventQueue<Input>,
    pointer: ZwlrVirtualPointerV1,
}
impl Pointer {
    // Announce the pointer before showing the overlay. An application on a
    // keyboard-only seat must have time to bind wl_pointer before the click.
    pub fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env().context("connect to Wayland")?;
        let (globals, mut queue) = registry_queue_init::<Input>(&conn)?;
        let qh = queue.handle();
        let manager: ZwlrVirtualPointerManagerV1 = globals
            .bind(&qh, 1..=2, ())
            .context("compositor lacks virtual pointer support")?;
        let pointer = manager.create_virtual_pointer(None, &qh, ());

        manager.destroy();
        queue.roundtrip(&mut Input)?;
        Ok(Self {
            conn,
            globals,
            queue,
            pointer,
        })
    }

    pub fn perform(self, desktop: &Desktop, p: Point, action: Action) -> Result<()> {
        self.perform_smooth(desktop, p, action, 0)
    }

    pub fn perform_smooth(
        mut self,
        desktop: &Desktop,
        p: Point,
        action: Action,
        duration_ms: u64,
    ) -> Result<()> {
        ensure!(
            !action.is_drag(),
            "drag requires both a start and an end point"
        );
        let target = Target::new(desktop, p)?;
        let start = if duration_ms == 0 {
            None
        } else {
            target.current(desktop, p)
        };
        self.move_to(target, start, duration_ms)?;
        self.click(action)
    }

    pub fn scroll(&mut self, dx: i32, dy: i32) -> Result<()> {
        let stamp = time();
        for (axis, value, steps) in wheel_steps(dx, dy) {
            self.pointer.axis_discrete(stamp, axis, value, steps);
            self.pointer.axis_source(AxisSource::Wheel);
        }
        self.pointer.frame();
        self.queue.roundtrip(&mut Input)?;
        Ok(())
    }

    pub fn scroll_smooth(&mut self, dx: i32, dy: i32) -> Result<()> {
        for (i, (x, y)) in wheel_frames(dx, dy).enumerate() {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(8));
            }
            let stamp = time();
            for (axis, step) in [(Axis::HorizontalScroll, x), (Axis::VerticalScroll, y)] {
                if step != 0. {
                    self.pointer.axis(stamp, axis, step);
                    self.pointer.axis_source(AxisSource::Continuous);
                }
            }
            self.pointer.frame();
            self.conn.flush()?;
        }
        for (axis, _, _) in wheel_steps(dx, dy) {
            self.pointer.axis_stop(time(), axis);
            self.pointer.axis_source(AxisSource::Continuous);
        }
        self.pointer.frame();
        self.queue.roundtrip(&mut Input)?;
        Ok(())
    }

    pub fn click(&mut self, action: Action) -> Result<()> {
        ensure!(
            !action.is_drag(),
            "drag requires both a start and an end point"
        );
        let modifier = action
            .modifier()
            .map(|name| self.hold_modifier(name))
            .transpose()?;
        for i in 0..action.count() {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(45));
            }
            for state in [ButtonState::Pressed, ButtonState::Released] {
                self.pointer.button(time(), action.button(), state);
                self.pointer.frame();
            }
            self.queue.roundtrip(&mut Input)?;
        }
        if modifier.is_some() {
            drop(modifier);
            self.queue.roundtrip(&mut Input)?;
        }
        Ok(())
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        self.pointer.destroy();
        let _ = self.conn.flush();
    }
}

// Send both a smooth distance and a count of physical wheel detents. Apps
// may consume either representation, so keep direction and magnitude aligned.
fn wheel_steps(dx: i32, dy: i32) -> impl Iterator<Item = (Axis, f64, i32)> {
    [(Axis::HorizontalScroll, dx), (Axis::VerticalScroll, dy)]
        .into_iter()
        .filter(|(_, n)| *n != 0)
        .map(|(axis, n)| (axis, f64::from(n) * 15.0, n))
}

// Eight equal time slices of a smoothstep curve. These weights sum to one
// and are exact in Wayland's 24.8 fixed point, even for a single notch.
fn wheel_frames(dx: i32, dy: i32) -> impl Iterator<Item = (f64, f64)> {
    [11, 29, 41, 47, 47, 41, 29, 11]
        .into_iter()
        .filter(move |_| dx != 0 || dy != 0)
        .map(move |w| {
            let k = f64::from(w) * 15. / 256.;
            (f64::from(dx) * k, f64::from(dy) * k)
        })
}

#[test]
fn wheel_signs_and_steps_map_to_the_right_axes() {
    use wayland_client::protocol::wl_pointer::Axis::{HorizontalScroll, VerticalScroll};
    assert_eq!(
        wheel_steps(1, 0).collect::<Vec<_>>(),
        [(HorizontalScroll, 15., 1)]
    );
    assert_eq!(
        wheel_steps(0, -6).collect::<Vec<_>>(),
        [(VerticalScroll, -90., -6)]
    );
    assert!(wheel_steps(0, 0).next().is_none());
}

#[cfg(test)]
mod tests;
