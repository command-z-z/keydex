//! Keep modifier changes and key presses in Wayland event order, even when
//! selection and modifier release arrive in the same dispatch.
use super::Modifiers;
use crate::{
    pointer::Action,
    session::{Key, Outcome, Point, Session, View},
};
use std::ops::ControlFlow::{self, Break, Continue};

pub(super) enum Input {
    Press(Key),
    SpaceUp,
    Modifiers(Modifiers),
}

#[derive(PartialEq, Eq)]
enum Space {
    Up,
    Held,
    Used,
}

pub(super) struct Controls {
    pub(super) session: Session,
    default: Action,
    preview: bool,
    modifiers: Modifiers,
    space: Space,
    pub(super) from: Option<Point>,
    pending: Option<(Point, Action)>,
}

impl Controls {
    pub(super) fn new(session: Session, default: Action, preview: bool) -> Self {
        Self {
            session,
            default,
            preview,
            modifiers: Modifiers::default(),
            space: Space::Up,
            from: None,
            pending: None,
        }
    }

    fn action(&self) -> Option<Action> {
        let m = self.modifiers;
        if self.default.is_drag() {
            return (!m.logo).then_some(self.default);
        }
        if self.space != Space::Up {
            return Some(Action::MoveMouse);
        }
        if m.logo {
            return None;
        }
        match (m.shift, m.ctrl, m.alt) {
            (false, false, false) => Some(self.default),
            (true, false, false) => Some(Action::RightClick),
            (false, true, false) => Some(Action::MiddleClick),
            (false, false, true) => Some(Action::DoubleClick),
            _ => None,
        }
    }

    pub(super) fn view(&self) -> View {
        let mut view = self.session.view();
        let preview = if self.preview { "PREVIEW    " } else { "" };
        view.status = if let Some((_, action)) = self.pending {
            format!(
                "{preview}{}    Release keys to confirm    Esc: cancel",
                action.label()
            )
        } else {
            let label = self.action().map_or("Release modifiers", Action::label);
            format!("{preview}{label}    {}", view.status)
        };
        if let Some(from) = self.from {
            view.status.insert_str(0, "END    ");
            view.highlights.push(crate::session::Rect {
                x: from.x - 8,
                y: from.y - 8,
                w: 16,
                h: 16,
            });
        } else if self.default.is_drag() {
            view.status.insert_str(0, "START    ");
        }
        view
    }

    pub(super) fn idle(&self) -> bool {
        let m = self.modifiers;
        self.pending.is_none()
            && self.from.is_none()
            && self.space == Space::Up
            && !(m.ctrl || m.shift || m.alt || m.logo)
            && self.session.can_refresh()
    }

    pub(super) fn refreshing(&self, input: &Input) -> bool {
        self.pending.is_none()
            && self.from.is_none()
            && self.session.is_hints()
            && (matches!(input, Input::Press(Key::Refresh))
                || (self.modifiers.ctrl && matches!(input, Input::Press(Key::Letter('r')))))
    }

    pub(super) fn handle(&mut self, input: Input) -> ControlFlow<Option<(Point, Action)>> {
        let key = match input {
            Input::Press(Key::Escape)
                if self.pending.is_none() && self.session.query().is_some() =>
            {
                self.session.on_key(Key::Escape);
                return Continue(());
            }
            Input::Press(Key::Escape) => return Break(None),
            Input::Modifiers(modifiers) => {
                self.modifiers = modifiers;
                None
            }
            Input::Press(Key::Space) if self.session.query().is_some() => Some(Key::Space),
            Input::Press(Key::Space) => {
                if self.space == Space::Up {
                    self.space = Space::Held;
                }
                None
            }
            Input::SpaceUp => {
                let tap = self.space == Space::Held;
                self.space = Space::Up;
                tap.then_some(Key::Space)
            }
            Input::Press(key) => {
                if self.space == Space::Held {
                    self.space = Space::Used;
                }
                Some(key)
            }
        };

        if self.pending.is_none()
            && let Some(key) = key
            && let Some(action) = self.action()
        {
            match self.session.on_key(key) {
                Outcome::Continue => {}
                Outcome::Cancel => return Break(None),
                Outcome::Select(point) => self.pending = Some((point, action)),
            }
        }

        // Freeze the choice, but retain keyboard focus until release. Otherwise
        // the target app receives a modified click (e.g. Ctrl + middle button).
        let m = self.modifiers;
        if self.pending.is_some()
            && self.space == Space::Up
            && !(m.shift || m.ctrl || m.alt || m.logo)
        {
            if self.default.is_drag() && self.from.is_none() {
                self.from = self.pending.take().map(|(point, _)| point);
                if self.session.query().is_some() {
                    self.session.on_key(Key::Escape);
                }
                self.session.on_key(Key::Space);
                return Continue(());
            }
            return Break(self.pending);
        }
        Continue(())
    }
}

#[cfg(test)]
mod tests;
