//! Repeated wheel actions and named keymaps. Only the caller performs effects,
//! allowing preview and cancellation without starting programs or sending input.
use crate::{pointer::Action, session::Key};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{collections::BTreeMap, fs::File, io::Read, os::unix::fs::MetadataExt, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Cancel,
    Finish,
    Scroll { dx: i32, dy: i32 },
    Launch(Vec<String>),
    Click(Action),
}

pub struct Commands {
    custom: Option<(String, BTreeMap<char, Outcome>)>,
    count: i32,
    pending_g: bool,
}

// Wheel distances are in detents. The application decides how far a detent
// moves its content. Large jumps approximate the start/end of a document.
const WHEEL: [(char, &str, i32, i32); 8] = [
    ('h', "scroll_left", -1, 0),
    ('j', "scroll_down", 0, 1),
    ('k', "scroll_up", 0, -1),
    ('l', "scroll_right", 1, 0),
    ('d', "page_down", 0, 6),
    ('u', "page_up", 0, -6),
    ('g', "top", 0, -100),
    ('G', "bottom", 0, 100),
];

#[derive(Deserialize)]
struct Config {
    modes: BTreeMap<String, BTreeMap<String, Binding>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Binding {
    Named(String),
    Program(Vec<String>),
}

impl Binding {
    fn into_outcome(self) -> Result<Outcome> {
        match self {
            Self::Program(args) => {
                ensure!(
                    args.first().is_some_and(|s| !s.trim().is_empty())
                        && args.iter().all(|s| !s.contains('\0')),
                    "expected [program, arg, ...] with a nonempty program and no NUL bytes"
                );
                Ok(Outcome::Launch(args))
            }
            Self::Named(name) => {
                if let Some((_, _, dx, dy)) =
                    WHEEL.into_iter().find(|(_, action, ..)| *action == name)
                {
                    return Ok(Outcome::Scroll { dx, dy });
                }
                Ok(Outcome::Click(match name.as_str() {
                    "left_click" => Action::LeftClick,
                    "right_click" => Action::RightClick,
                    "middle_click" => Action::MiddleClick,
                    "double_click" => Action::DoubleClick,
                    "triple_click" => Action::TripleClick,
                    "ctrl_click" => Action::CtrlClick,
                    "shift_click" => Action::ShiftClick,
                    "alt_click" => Action::AltClick,
                    _ => bail!("unknown action {name:?}"),
                }))
            }
        }
    }
}

impl Commands {
    pub fn scroll() -> Self {
        Self {
            custom: None,
            count: 0,
            pending_g: false,
        }
    }

    pub fn custom(name: &str, config: &Path) -> Result<Self> {
        // A binding can run a program. Check the open file itself so a path
        // replacement cannot substitute another file between check and read.
        let mut file = File::open(config).with_context(|| format!("open {}", config.display()))?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file()
                && meta.uid() == rustix::process::geteuid().as_raw()
                && meta.mode() & 0o022 == 0,
            "{} must be a regular file you own, without group or other write access",
            config.display()
        );
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Self::parse(name, &text).with_context(|| format!("in {}", config.display()))
    }

    pub(crate) fn parse(name: &str, text: &str) -> Result<Self> {
        let mut config: Config = toml::from_str(text).context("invalid keymap TOML")?;
        let entries = config
            .modes
            .remove(name)
            .with_context(|| format!("unknown mode {name:?}"))?;
        ensure!(!entries.is_empty(), "mode {name:?} has no bindings");
        let mut keys = BTreeMap::new();
        for (key, binding) in entries {
            let ch = key
                .parse::<char>()
                .ok()
                .filter(char::is_ascii_alphanumeric)
                .with_context(|| format!("expected one ASCII letter or digit, got {key:?}"))?;
            keys.insert(
                ch,
                binding
                    .into_outcome()
                    .with_context(|| format!("binding {name}.{key}"))?,
            );
        }
        Ok(Self {
            custom: Some((name.to_owned(), keys)),
            ..Self::scroll()
        })
    }

    pub fn is_scroll(&self) -> bool {
        self.custom.is_none()
    }

    pub fn status(&self) -> String {
        if let Some((name, keys)) = &self.custom {
            let labels: String = keys.keys().copied().collect();
            return format!("{name}    Keys: {labels}    Enter: done   Esc: cancel");
        }
        let count = if self.count > 0 {
            self.count.to_string()
        } else {
            String::new()
        };
        let pending = if self.pending_g { "g" } else { "" };
        format!(
            "SCROLL {count}{pending}    hjkl: wheel   d/u: page   gg/G: jump   Enter: done   Esc: cancel"
        )
    }

    pub fn handle(&mut self, key: Key, shift: bool) -> Outcome {
        let ch = match key {
            Key::Escape => return Outcome::Cancel,
            Key::Enter => return Outcome::Finish,
            Key::Letter(c) if shift => c.to_ascii_uppercase(),
            Key::Letter(c) => c,
            Key::Digit(n @ 0..=9) => char::from(b'0' + n),
            Key::Arrow(c) if self.custom.is_none() => c,
            _ => {
                self.pending_g = false;
                self.count = 0;
                return Outcome::Continue;
            }
        };
        if let Some((_, keys)) = &self.custom {
            return keys.get(&ch).cloned().unwrap_or(Outcome::Continue);
        }
        let pending_g = std::mem::take(&mut self.pending_g);
        if let Some(n) = ch.to_digit(10) {
            self.count = (self.count * 10 + n as i32).min(99);
            return Outcome::Continue;
        }
        if ch == 'g' && !pending_g {
            self.pending_g = true;
            return Outcome::Continue;
        }
        let count = std::mem::take(&mut self.count).max(1);
        match WHEEL.into_iter().find(|(key, ..)| *key == ch) {
            Some((_, _, x, y)) => Outcome::Scroll {
                dx: x * count,
                dy: y * count,
            },
            None => Outcome::Continue,
        }
    }
}

#[cfg(test)]
mod tests;
