//! One layer-shell surface on the selected output, with no pointer input.
//! Keep the session outside Wayland callbacks so that key events in one batch
//! result in at most one redraw, and errors propagate to the command line.

mod controls;
mod paint;
mod repeat;
pub mod tools;

use anyhow::{Context, Result, ensure};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers, RepeatInfo},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{
        wl_keyboard::WlKeyboard,
        wl_output::{Transform, WlOutput},
        wl_seat::WlSeat,
        wl_shm::Format,
        wl_surface::WlSurface,
    },
};

use crate::{
    desktop::Desktop,
    pointer::Action,
    session::{Key, Point, Session, View},
};
use controls::{Controls, Input};
use std::{ops::ControlFlow, time::Duration};

trait Ui {
    type Selection;
    fn view(&self, output: &str) -> View;
    fn handle_input(&mut self, input: Input) -> Result<ControlFlow<Option<Self::Selection>>>;
    fn wakeup(&self) -> Option<Duration> {
        None
    }
    fn expiry(&self) -> Option<Self::Selection> {
        None
    }
    fn repeat_arrows(&self) -> bool {
        false
    }
    fn repeat_movement(&self) -> bool {
        false
    }
    fn loading(&self) -> bool {
        false
    }
    fn update(&mut self) -> Result<bool> {
        Ok(false)
    }
    fn resize(&mut self, _w: u32, _h: u32) {}
}

// A refresh replaces the layer, not the user's choice of confirmation or click.
// A latched modifier applies to one completed selection, including in --repeat.
#[derive(Clone, Copy)]
pub struct SelectionOptions {
    precise: bool,
    latched: Option<Action>,
}

impl SelectionOptions {
    pub fn new(precise: bool) -> Self {
        Self {
            precise: precise || crate::config::style().precise,
            latched: None,
        }
    }
}

pub enum Choice {
    Pick {
        point: Point,
        action: Action,
        from: Option<Point>,
    },
    Refresh {
        search: Option<String>,
        ocr: bool,
    },
}

struct Navigation<'a> {
    pending: Option<crate::navigation::Pending<'a>>,
    controls: Controls,
    allow_scan: bool,
    initial_hints: bool,
    refresh: Option<Duration>,
    last_key: std::time::Instant,
}

impl Ui for Navigation<'_> {
    type Selection = Choice;
    fn repeat_arrows(&self) -> bool {
        !self.loading()
            && (self.controls.session.query().is_none() || self.controls.adjusting.is_some())
    }
    fn view(&self, _: &str) -> View {
        if self.loading() {
            let query = self.controls.session.query().unwrap_or_default();
            return View {
                status: format!("HINTS    Reading text...   {query}    Esc: cancel"),
                ..View::default()
            };
        }
        self.controls.view()
    }
    fn loading(&self) -> bool {
        self.pending.is_some()
    }
    fn update(&mut self) -> Result<bool> {
        if let Some(pending) = &mut self.pending
            && let Some(session) = pending.poll(self.controls.session.query())?
        {
            self.controls.session = session;
            self.pending = None;
            self.last_key = std::time::Instant::now();
            return Ok(true);
        }
        Ok(false)
    }
    fn handle_input(&mut self, input: Input) -> Result<ControlFlow<Option<Choice>>> {
        self.last_key = std::time::Instant::now();
        if self.loading() {
            // Keep focus and accept search input during recognition. Never
            // queue a click before the user can see the matching labels.
            match input {
                Input::Press(Key::Escape) => return Ok(ControlFlow::Break(None)),
                Input::Press(key)
                    if self.controls.session.query().is_some() || key == Key::Symbol('/') =>
                {
                    self.controls.session.on_key(key);
                }
                Input::Modifiers(_) | Input::Press(Key::Symbol('.') | Key::Function(_)) => {
                    let _ = self.controls.handle(input);
                }
                _ => {}
            }
            return Ok(ControlFlow::Continue(()));
        }
        let session = &self.controls.session;
        if self.allow_scan && self.controls.refreshing(&input) {
            return Ok(ControlFlow::Break(Some(Choice::Refresh {
                search: session.query().map(str::to_string),
                ocr: false,
            })));
        }
        // Contour labels have no text. Capture an unobstructed image after
        // closing the old overlay, including when auto fell back to the grid.
        if self.allow_scan
            && self.initial_hints
            && self.controls.from.is_none()
            && self.controls.adjusting.is_none()
            && matches!(input, Input::Press(Key::Symbol('/')))
            && !session.can_search()
        {
            return Ok(ControlFlow::Break(Some(Choice::Refresh {
                search: Some(String::new()),
                ocr: true,
            })));
        }
        Ok(self.controls.handle(input).map_break(|result| {
            result.map(|(point, action)| Choice::Pick {
                point,
                action,
                from: self.controls.from,
            })
        }))
    }
    fn resize(&mut self, w: u32, h: u32) {
        self.controls.session.resize(w, h);
    }
    fn wakeup(&self) -> Option<Duration> {
        if self.loading() || !self.controls.idle() {
            return None;
        }
        Some(self.refresh?.saturating_sub(self.last_key.elapsed()))
    }
    fn expiry(&self) -> Option<Choice> {
        self.wakeup()
            .filter(Duration::is_zero)
            .map(|_| Choice::Refresh {
                search: None,
                ocr: false,
            })
    }
}

pub fn run(
    desktop: &Desktop,
    session: Session,
    cli: &crate::Cli,
    options: &mut SelectionOptions,
    pending: Option<crate::navigation::Pending<'_>>,
) -> Result<Option<Choice>> {
    let allow_scan = cli.targets.is_none();
    let mut nav = Navigation {
        pending,
        controls: Controls::new(
            session,
            cli.action.unwrap_or(Action::LeftClick),
            cli.dry_run,
        ),
        allow_scan,
        initial_hints: cli.mode == crate::CommandName::Hints
            && cli.strategy != crate::Strategy::Axtree,
        refresh: (allow_scan && cli.refresh_ms > 0).then(|| Duration::from_millis(cli.refresh_ms)),
        last_key: std::time::Instant::now(),
    };
    nav.controls.options = *options;
    let choice = present(desktop, false, &mut nav)?;
    *options = nav.controls.options;
    if matches!(choice, Some(Choice::Pick { .. })) {
        options.latched = None;
    }
    Ok(choice)
}

struct Panel {
    output: String,
    layer: LayerSurface,
    scale: i32,
    size: Option<(u32, u32)>,
    layout: paint::Layout,
    previous: Option<View>,
}

fn present<U: Ui>(
    desktop: &Desktop,
    all_outputs: bool,
    ui: &mut U,
) -> Result<Option<U::Selection>> {
    let conn = Connection::connect_to_env().context("connect to the Wayland display")?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shell = LayerShell::bind(&globals, &qh).context("Wayland layer-shell is unavailable")?;
    let mut state = State {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        shm: Shm::bind(&globals, &qh)?,
        panels: vec![],
        redraw: false,
        cancelled: false,
        inputs: vec![],
        repeat: repeat::Repeat::default(),
        repeat_movement: false,
        repeat_arrows: false,
    };
    // Fetch output names and seat capabilities before opening a keyboard grab.
    queue.roundtrip(&mut state)?;
    let seat = state
        .seats
        .seats()
        .find(|seat| state.seats.info(seat).is_some_and(|info| info.has_keyboard))
        .context("no keyboard available on this Wayland seat")?;
    let _keyboard = state.seats.get_keyboard(&qh, &seat, None)?;

    let mut pool = SlotPool::new(4096, &state.shm)?;
    let empty = Region::new(&compositor)?;
    for display in &desktop.outputs {
        let primary = display.name == desktop.output;
        if !primary && !all_outputs {
            continue;
        }
        let (monitor, scale) = state
            .outputs
            .outputs()
            .find_map(|monitor| {
                let info = state.outputs.info(&monitor)?;
                (info.name.as_deref() == Some(&display.name))
                    .then_some((monitor, info.scale_factor))
            })
            .with_context(|| format!("Wayland output {:?} not found", display.name))?;
        let surface = compositor.create_surface(&qh);
        surface.set_input_region(Some(empty.wl_region()));
        let layer = shell.create_layer_surface(
            &qh,
            surface,
            Layer::Overlay,
            Some("keydex"),
            Some(&monitor),
        );
        layer.set_anchor(Anchor::all());
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        // Only one surface may own the keyboard grab, even when every
        // output needs its own label.
        if primary {
            layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        }
        layer.commit();
        state.panels.push(Panel {
            output: display.name.clone(),
            layer,
            scale: scale.max(1),
            size: None,
            layout: paint::Layout::default(),
            previous: None,
        });
    }

    let selected = 'events: loop {
        state.repeat_movement = ui.repeat_movement();
        state.repeat_arrows = ui.repeat_arrows();
        let timeout = state
            .repeat
            .remaining()
            .or_else(|| ui.wakeup())
            .or_else(|| ui.loading().then_some(Duration::from_millis(40)));
        dispatch(&mut queue, &mut state, timeout)?;
        if let Some(key) = state.repeat.take_due() {
            state.repeat_key_event(key);
        }
        if state.cancelled {
            break None;
        }
        if state.redraw {
            for panel in &state.panels {
                if let Some((w, h)) = panel.size {
                    ensure!(w > 0 && h > 0, "compositor reported an empty output size");
                    if panel.output == desktop.output {
                        ui.resize(w, h);
                    }
                }
            }
        }
        for input in state.inputs.drain(..) {
            if let ControlFlow::Break(result) = ui.handle_input(input)? {
                break 'events result;
            }
            state.redraw = true;
        }
        if let Some(expired) = ui.expiry() {
            break Some(expired);
        }
        state.redraw |= ui.update()?;
        if !state.redraw {
            continue;
        }
        for panel in &mut state.panels {
            let Some(size) = panel.size else { continue };
            let view = ui.view(&panel.output);
            // A wheel tick often leaves the status unchanged. Avoid copying
            // a full-screen buffer for every repeat in that case.
            if panel.previous.as_ref() == Some(&view) {
                continue;
            }
            let image = paint::render(size, panel.scale, &view, &mut panel.layout)?;
            panel.previous = Some(view);
            let (w, h) = (image.width(), image.height());
            let (buffer, bytes) = pool.create_buffer(w, h, image.stride(), Format::Argb8888)?;
            image.with_data(|data| bytes.copy_from_slice(data))?;
            let surface = panel.layer.wl_surface();
            surface.set_buffer_scale(panel.scale);
            buffer.attach_to(surface)?;
            surface.damage_buffer(0, 0, w, h);
            panel.layer.commit();
        }
        state.redraw = false;
    };
    // Ensure focus has been returned before the caller injects an action on
    // a separate connection to the compositor.
    state.panels.clear();
    queue.roundtrip(&mut state)?;
    if selected.is_none() && std::env::var_os("KEYDEX_MACRO_STEP").is_some() {
        anyhow::bail!("macro cancelled");
    }
    Ok(selected)
}

// Sleep on the Wayland fd until an input event or the next repeat/scan tick.
// Process releases before ticking so a queued release stops repeat immediately.
fn dispatch(
    queue: &mut wayland_client::EventQueue<State>,
    state: &mut State,
    timeout: Option<Duration>,
) -> Result<()> {
    use rustix::event::{PollFd, PollFlags, poll};
    let Some(timeout) = timeout else {
        queue.blocking_dispatch(state)?;
        return Ok(());
    };
    if queue.dispatch_pending(state)? != 0 {
        return Ok(());
    }
    queue.flush()?;
    if let Some(guard) = queue.prepare_read() {
        let mut fds = [PollFd::from_borrowed_fd(
            guard.connection_fd(),
            PollFlags::IN,
        )];
        match poll(&mut fds, Some(&timeout.try_into()?)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => return Ok(()),
            Ok(_) => match guard.read() {
                Ok(_) => {}
                // Like wayland-client's blocking read, retry on a spurious wakeup.
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            },
            Err(e) => return Err(e.into()),
        }
    }
    queue.dispatch_pending(state)?;
    Ok(())
}

struct State {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    panels: Vec<Panel>,
    redraw: bool,
    cancelled: bool,
    inputs: Vec<Input>,
    repeat: repeat::Repeat,
    repeat_movement: bool,
    repeat_arrows: bool,
}

impl State {
    fn repeat_key_event(&mut self, key: Key) {
        if self.repeat_arrows
            && let Key::Arrow(d) = key
        {
            self.inputs.push(Input::Press(Key::HeldArrow(d)));
        } else if self.repeat_movement {
            self.inputs.push(Input::Press(key));
        }
    }
}

fn key_for(sym: Keysym) -> Option<Key> {
    Some(match sym {
        Keysym::Escape => Key::Escape,
        Keysym::F2 => Key::Function(2),
        Keysym::F3 => Key::Function(3),
        Keysym::F4 => Key::Function(4),
        Keysym::F5 => Key::Refresh,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Return | Keysym::KP_Enter => Key::Enter,
        Keysym::space => Key::Space,
        Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
        Keysym::Up => Key::Arrow('k'),
        Keysym::Down => Key::Arrow('j'),
        Keysym::Left => Key::Arrow('h'),
        Keysym::Right => Key::Arrow('l'),
        _ => match sym.key_char()? {
            c if c.is_ascii_alphabetic() => Key::Letter(c.to_ascii_lowercase()),
            c if c.is_ascii_digit() => Key::Digit(c as u8 - b'0'),
            c if !c.is_control() => Key::Symbol(c),
            _ => return None,
        },
    })
}

impl KeyboardHandler for State {
    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.repeat.stop();
        if let Some(key) = key_for(event.keysym) {
            if self.repeat_movement || (self.repeat_arrows && matches!(key, Key::Arrow(_))) {
                self.repeat.press(key, event.raw_code);
            }
            self.inputs.push(Input::Press(key));
        }
    }
    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: &WlSurface,
        _: u32,
    ) {
        self.cancelled = true;
    }
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: &WlSurface,
        _: u32,
        _: &[u32],
        held: &[Keysym],
    ) {
        // Space may already be down while targets are being detected. Wayland
        // reports it on focus entry without sending a new key press.
        if held.contains(&Keysym::space) {
            self.inputs.push(Input::Press(Key::Space));
        }
    }
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        if (self.repeat_movement || self.repeat_arrows)
            && let Some(key @ (Key::Letter('h' | 'j' | 'k' | 'l') | Key::Arrow(_))) =
                key_for(event.keysym)
        {
            self.repeat.stop();
            self.repeat_key_event(key);
        }
    }
    fn update_repeat_info(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        info: RepeatInfo,
    ) {
        self.repeat.configure(info);
    }
    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.repeat.release(event.raw_code);
        if event.keysym == Keysym::space {
            self.inputs.push(Input::SpaceUp);
        }
    }
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.repeat.stop();
        self.inputs.push(Input::Modifiers(modifiers));
    }
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.cancelled = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        event: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(panel) = self.panels.iter_mut().find(|p| &p.layer == layer) {
            panel.previous = None;
            panel.size = Some(event.new_size);
        }
        self.redraw = true;
    }
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &WlSurface,
        scale: i32,
    ) {
        if let Some(panel) = self
            .panels
            .iter_mut()
            .find(|p| p.layer.wl_surface() == surface)
        {
            panel.previous = None;
            self.redraw |= scale != panel.scale;
            panel.scale = scale.max(1);
        }
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {}
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {
        self.cancelled = true;
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn new_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat, _: Capability) {}
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: WlSeat,
        capability: Capability,
    ) {
        self.cancelled |= capability == Capability::Keyboard;
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {
        self.cancelled = true;
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(State);
delegate_dispatch2!(State);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_only_supported_symbols() {
        assert!(matches!(key_for(Keysym::Escape), Some(Key::Escape)));
        assert!(matches!(key_for(Keysym::A), Some(Key::Letter('a'))));
        assert!(matches!(key_for(Keysym::KP_Enter), Some(Key::Enter)));
        assert!(key_for(Keysym::Super_L).is_none());
        assert_eq!(key_for(Keysym::_0), Some(Key::Digit(0)));
        assert_eq!(key_for(Keysym::dollar), Some(Key::Symbol('$')));
        assert_eq!(key_for(Keysym::Down), Some(Key::Arrow('j')));
    }
}
