//! Modes that use the keyboard directly, separately from hint selection.
use super::{Input, Modifiers, Ui, present};
use crate::{
    commands::{self, Commands},
    desktop::Desktop,
    pointer::{Action, Pointer},
    session::{self, Badge, Key, Point, Rect, View},
    vim::{self, Vim},
};
use anyhow::Result;
use std::ops::ControlFlow::{self, Break, Continue};

#[derive(serde::Serialize)]
pub struct Monitor {
    name: String,
    label: String,
    #[serde(flatten)]
    rect: Rect,
}

pub struct Monitors {
    pub targets: Vec<Monitor>,
    prefix: String,
}

impl Monitors {
    pub fn new(desktop: &Desktop, alphabet: &str, reverse: bool) -> Result<Self> {
        let labels = session::labels(alphabet, desktop.outputs.len(), reverse)?;
        let targets = desktop
            .outputs
            .iter()
            .zip(labels)
            .map(|(output, label)| Monitor {
                name: output.name.clone(),
                rect: output.rect,
                label,
            })
            .collect();
        Ok(Self {
            targets,
            prefix: String::new(),
        })
    }

    fn view(&self, output: &str) -> View {
        let mut view = View {
            status: format!("MONITOR    {output}    Type a label   Esc: cancel"),
            ..View::default()
        };
        if let Some(target) = self
            .targets
            .iter()
            .find(|t| t.name == output && t.label.starts_with(&self.prefix))
        {
            view.badges.push(Badge {
                rect: Rect {
                    x: (target.rect.w / 2) as i32,
                    y: (target.rect.h / 2) as i32,
                    w: 1,
                    h: 1,
                },
                label: target.label.clone(),
                typed: self.prefix.len(),
            });
        }
        view
    }

    fn choose(&mut self, key: Key) -> Option<String> {
        match key {
            Key::Letter(letter) => {
                let mut candidate = self.prefix.clone();
                candidate.push(letter.to_ascii_uppercase());
                if let Some(target) = self
                    .targets
                    .iter()
                    .find(|t| t.label.starts_with(&candidate))
                {
                    if target.label == candidate {
                        return Some(target.name.clone());
                    }
                    self.prefix = candidate;
                }
            }
            Key::Backspace => {
                self.prefix.pop();
            }
            Key::Space => self.prefix.clear(),
            _ => {}
        }
        None
    }
}

pub enum Tool {
    Commands(Commands),
    Vim(Box<Vim>),
    Reading(crate::vision::Reading, bool),
    Monitor(Monitors),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Scroll { dx: i32, dy: i32 },
    Click(Action),
    Launch(Vec<String>),
    Copy(String),
    Edit(vim::Edit),
    Select(Point),
    Monitor(String),
}

struct ToolUi<'a> {
    tool: Tool,
    pointer: Option<&'a mut Pointer>,
    modifiers: Modifiers,
    pending: Option<Effect>,
}

pub fn run(desktop: &Desktop, tool: Tool, pointer: Option<&mut Pointer>) -> Result<Option<Effect>> {
    let all_outputs = matches!(tool, Tool::Monitor(_));
    let mut ui = ToolUi {
        tool,
        pointer,
        modifiers: Modifiers::default(),
        pending: None,
    };
    present(desktop, all_outputs, &mut ui)
}

impl Ui for ToolUi<'_> {
    type Selection = Effect;

    fn loading(&self) -> bool {
        matches!(self.tool, Tool::Reading(..))
    }

    fn update(&mut self) -> Result<bool> {
        if let Tool::Reading(reading, edit) = &mut self.tool
            && let Some(words) = reading.poll()?
        {
            self.tool = Tool::Vim(Box::new(Vim::new(words)?.with_edit(*edit)));
            return Ok(true);
        }
        Ok(false)
    }

    fn repeat_movement(&self) -> bool {
        match &self.tool {
            Tool::Vim(vim) => vim.repeat_movement(),
            Tool::Commands(map) => map.is_scroll(),
            _ => false,
        }
    }

    fn view(&self, output: &str) -> View {
        let mut view = match &self.tool {
            Tool::Reading(..) => View {
                status: "VIM    Reading text...    Esc: cancel".into(),
                ..View::default()
            },
            Tool::Vim(vim) => vim.view(),
            Tool::Commands(commands) => View {
                status: commands.status(),
                ..View::default()
            },
            Tool::Monitor(monitors) => monitors.view(output),
        };
        if self.pending.is_some() {
            view.status = "Release modifiers to confirm    Esc: cancel".into();
        }
        if self.pointer.is_none() {
            view.status.insert_str(0, "PREVIEW    ");
        }
        view
    }

    fn handle_input(&mut self, input: Input) -> Result<ControlFlow<Option<Effect>>> {
        match input {
            Input::SpaceUp => return Ok(Continue(())),
            Input::Modifiers(m) => self.modifiers = m,
            Input::Press(Key::Escape) if self.pending.is_some() => return Ok(Break(None)),
            Input::Press(_) if self.pending.is_some() => return Ok(Continue(())),
            Input::Press(key) => {
                let m = self.modifiers;
                if (m.logo || m.alt) && key != Key::Escape {
                    return Ok(Continue(()));
                }
                let key = match (m.ctrl, key) {
                    (true, Key::Letter(c)) if matches!(self.tool, Tool::Vim(_)) => Key::Ctrl(c),
                    (true, _) if key != Key::Escape => return Ok(Continue(())),
                    _ => key,
                };
                self.pending = match &mut self.tool {
                    Tool::Commands(commands) => match commands.handle(key, m.shift) {
                        commands::Outcome::Cancel => return Ok(Break(None)),
                        commands::Outcome::Continue => None,
                        commands::Outcome::Click(action) => Some(Effect::Click(action)),
                        commands::Outcome::Launch(args) => Some(Effect::Launch(args)),
                        commands::Outcome::Scroll { dx, dy } => Some(Effect::Scroll { dx, dy }),
                    },
                    Tool::Reading(..) => {
                        if key == Key::Escape {
                            return Ok(Break(None));
                        }
                        None
                    }
                    Tool::Vim(vim) => match vim.handle(key, m.shift) {
                        vim::Outcome::Cancel => return Ok(Break(None)),
                        vim::Outcome::Continue => None,
                        vim::Outcome::Copy(text) => Some(Effect::Copy(text)),
                        vim::Outcome::Select(point) => Some(Effect::Select(point)),
                        vim::Outcome::Edit(edit) => Some(Effect::Edit(edit)),
                    },
                    Tool::Monitor(monitors) => {
                        if key == Key::Escape {
                            return Ok(Break(None));
                        }
                        monitors.choose(key).map(Effect::Monitor)
                    }
                };
            }
        }
        // Shift + vertical wheel is horizontal in some apps. Defer actions
        // until key release, just as we do for modified hint selections.
        let m = self.modifiers;
        if m.logo || m.alt || m.ctrl || m.shift {
            return Ok(Continue(()));
        }
        match self.pending.take() {
            None => Ok(Continue(())),
            Some(Effect::Scroll { dx, dy }) => {
                if let Some(pointer) = self.pointer.as_mut() {
                    if crate::config::style().smooth_scroll {
                        pointer.scroll_smooth(dx, dy)?;
                    } else {
                        pointer.scroll(dx, dy)?;
                    }
                } else {
                    println!("scroll {dx} {dy}");
                }
                Ok(Continue(()))
            }
            selection => Ok(Break(selection)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_scroll_waits_for_release_and_can_be_cancelled() {
        let mut ui = ToolUi {
            tool: Tool::Commands(Commands::scroll()),
            pointer: None,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            pending: None,
        };
        assert_eq!(
            ui.handle_input(Input::Press(Key::Letter('g'))).unwrap(),
            Continue(())
        );
        assert!(matches!(ui.pending, Some(Effect::Scroll { dy: 100, .. })));
        assert_eq!(
            ui.handle_input(Input::Press(Key::Escape)).unwrap(),
            Break(None)
        );
    }
}
