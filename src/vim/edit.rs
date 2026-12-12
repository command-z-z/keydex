//! Changes are plain data until focus has returned and the target field has
//! passed accessibility checks. No OCR text is ever interpreted as a command.
use super::{Outcome, Vim, prompt::Prompt};
use crate::{
    accessibility,
    desktop::{Desktop, Window},
    pointer::{Action, Pointer},
    session::Point,
};
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    ops::Range,
    process::{Command, Stdio},
};

#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    pub at: Point,
    pub change: Change,
    pub(super) expected: String,
    pub(super) before: usize,
    // AT-SPI offsets count Unicode scalars. Vim counts grapheme clusters.
    pub(super) replace_chars: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Change {
    Write { count: usize, text: String },
    DeleteLine,
    Substitute { text: String },
    Paste,
    Undo,
    Redo,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Scope {
    #[default]
    Fixed,
    Words(usize),
    ToEnd,
}

// Only the user's command and replacement content survive re-recognition.
// Position, source text, AT-SPI selection and focus must all be obtained anew.
#[derive(Clone)]
pub(super) struct RepeatChange {
    scope: Scope,
    after: bool,
    change: Change,
}

impl Vim {
    pub(super) fn repeat_change(&mut self) -> Outcome {
        let Some(RepeatChange {
            scope,
            after,
            mut change,
        }) = self.last_change.clone()
        else {
            return Outcome::Continue;
        };
        let mut start = self.cursor;
        let line_end = self.text.lines[self.text.line(start)].end;
        if let Change::Write { ref mut count, .. } = change {
            match scope {
                Scope::Fixed => (),
                Scope::ToEnd => *count = line_end - start,
                Scope::Words(n) => {
                    let words = &self.text.words;
                    let first = words.partition_point(|w| w.end <= start);
                    let Some(last) = words.get(first + n - 1) else {
                        self.notice = Some("Not enough words to repeat");
                        return Outcome::Continue;
                    };
                    start = words[first].start;
                    *count = last.end - start;
                }
            }
            if *count > 512 || start + *count > line_end {
                self.notice = Some("Repeat must fit on one line");
                return Outcome::Continue;
            }
        }
        self.scope = scope;
        self.plan(start, after, change)
    }

    fn edge(&self, index: usize, after: bool) -> Point {
        let rect = self.text.cells[index].rect;
        let offset = if after {
            rect.w - 1 - rect.w / 4
        } else {
            rect.w / 4
        };
        Point {
            x: rect.x + offset as i32,
            y: rect.center().y,
        }
    }

    // Compare the entire OCR token at the caret, even when replacing only one
    // character. For a longer visual range include every character to be removed.
    pub(super) fn plan(&mut self, index: usize, after: bool, change: Change) -> Outcome {
        let count = match change {
            Change::Write { count, .. } => count,
            _ => 0,
        };
        let i = self.text.words.partition_point(|w| w.end <= index);
        let range = match self.text.words.get(i) {
            _ if matches!(change, Change::DeleteLine | Change::Substitute { .. }) => {
                self.text.lines[self.text.line(index)].clone()
            }
            Some(word) if word.contains(&index) => word.start..word.end.max(index + count),
            _ => index..index + count.max(1),
        };
        self.last_change = match change {
            Change::Write { .. } | Change::DeleteLine => Some(RepeatChange {
                scope: self.scope,
                after,
                change: change.clone(),
            }),
            Change::Substitute { .. } | Change::Paste | Change::Undo | Change::Redo => None,
        };
        Outcome::Edit(Edit {
            at: self.edge(index, after),
            before: self
                .text
                .copy(range.start..index + usize::from(after))
                .chars()
                .count(),
            replace_chars: self.text.copy(index..index + count).chars().count(),
            expected: self.text.copy(range),
            change,
        })
    }

    pub(super) fn replace(&mut self, range: Range<usize>, key: char) -> Outcome {
        if range.len() > 512 || self.text.line(range.start) != self.text.line(range.end - 1) {
            self.notice = Some("Select up to 512 characters on one line");
            return Outcome::Continue;
        }
        let index = range.start;
        let count = range.len();
        if key == 'c' {
            self.prompt = Some(Prompt::Write {
                index,
                after: false,
                count,
                text: String::new(),
                overwrite: false,
            });
        } else if key == 'r' {
            self.prompt = Some(Prompt::Replace { index, count });
        } else {
            return self.plan(
                index,
                false,
                Change::Write {
                    count,
                    text: String::new(),
                },
            );
        }
        Outcome::Continue
    }

    pub(super) fn edit(&mut self, key: char, count: usize) -> Outcome {
        if !self.edit {
            self.notice = Some("Read only    Start keydex vim --edit to modify an editable field");
            return Outcome::Continue;
        }
        if (self.visual.is_some() && (count > 1 || !matches!(key, 'x' | 'd' | 'c' | 'r')))
            || (count > 1 && !matches!(key, 'x' | 'r' | 'd' | 'c'))
        {
            self.notice = Some("Unsupported selection or count");
            return Outcome::Continue;
        }
        let after = matches!(key, 'a' | 'p');
        let line = &self.text.lines[self.text.line(self.cursor)];
        let change = match key {
            'i' | 'a' | 'R' => {
                self.prompt = Some(Prompt::Write {
                    index: self.cursor,
                    after,
                    count: 0,
                    text: String::new(),
                    overwrite: key == 'R',
                });
                return Outcome::Continue;
            }
            'r' | 'x' | 'd' | 'c' if self.visual.is_some() => {
                let v = self.visual.as_ref().unwrap();
                if v.block {
                    self.notice = Some("Block selection supports copy only");
                    return Outcome::Continue;
                }
                return self.replace(self.range(v.anchor, v.linewise), key);
            }
            'r' | 'x' => {
                return self.replace(self.cursor..(self.cursor + count).min(line.end), key);
            }
            'D' | 'C' => {
                self.scope = Scope::ToEnd;
                return self.replace(self.cursor..line.end, key.to_ascii_lowercase());
            }
            'd' | 'c' => {
                self.pending.prefix = Some(key);
                self.pending.operator_count = count;
                return Outcome::Continue;
            }
            'p' | 'P' if self.named.is_some() => {
                let Some(text) = self.registers.text.get(&self.named.unwrap()) else {
                    self.notice = Some("Session register is empty");
                    return Outcome::Continue;
                };
                if text.is_empty() || validate(text).is_err() {
                    self.notice = Some("Choose a single line of up to 4096 bytes");
                    return Outcome::Continue;
                }
                Change::Write {
                    count: 0,
                    text: text.to_owned(),
                }
            }
            'p' | 'P' => Change::Paste,
            'u' => Change::Undo,
            _ => unreachable!(),
        };
        self.plan(self.cursor, after, change)
    }
}

pub(super) fn validate(text: &str) -> Result<()> {
    ensure!(
        text.len() <= 4096
            && !text
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
        "Vim edits require single-line text up to 4096 bytes without control characters"
    );
    Ok(())
}

struct Keystrokes {
    args: Vec<&'static str>,
    input: String,
}

impl Change {
    fn keys(self) -> Result<Keystrokes> {
        let mut args = Vec::new();
        let mut input = String::new();
        match self {
            Self::Write { count, text } => {
                ensure!(count <= 512, "selection too large");
                if count > 0 && text.is_empty() {
                    args.extend(["-k", "Delete"]);
                }
                input = text;
            }
            // The precise logical line was selected and checked through
            // AT-SPI. Home/End could instead follow visual wrapping.
            Self::DeleteLine => args.extend(["-k", "Delete"]),
            Self::Substitute { text } => {
                ensure!(text.len() <= 1024, "substitution exceeds 1024 bytes");
                if text.is_empty() {
                    args.extend(["-k", "Delete"]);
                }
                input = text;
            }
            Self::Paste => {
                let out = Command::new("wl-paste")
                    .args(["--no-newline", "--type", "text"])
                    .output()
                    .context("read text with wl-paste")?;
                ensure!(out.status.success(), "clipboard has no text");
                input = String::from_utf8(out.stdout)?;
                ensure!(!input.is_empty(), "clipboard is empty");
            }
            Self::Undo => args.extend(["-M", "ctrl", "-k", "z", "-m", "ctrl"]),
            Self::Redo => args.extend(["-M", "ctrl", "-k", "y", "-m", "ctrl"]),
        }
        validate(&input)?;
        if !input.is_empty() {
            args.push("-");
        }
        Ok(Keystrokes { args, input })
    }
}

impl Edit {
    pub fn execute(self, desktop: &Desktop, window: Window, pointer: Pointer) -> Result<()> {
        let check = || -> Result<()> {
            ensure!(
                Desktop::current()? == *desktop && desktop.window()? == Some(window),
                "active window or display changed, edit cancelled"
            );
            Ok(())
        };
        let edit_check = accessibility::EditCheck {
            text: &self.expected,
            before: self.before,
            line: match self.change {
                Change::DeleteLine => Some(accessibility::LineEdit::Delete),
                Change::Substitute { .. } => Some(accessibility::LineEdit::Substitute),
                _ => None,
            },
            replace_chars: self.replace_chars,
        };
        let keys = self.change.keys()?;
        check()?;
        let target = accessibility::edit_target(window.pid, window.rect, self.at)?
            .context("edit cancelled: AT-SPI could not verify an editable text field here")?;
        check()?;
        pointer.perform(desktop, self.at, Action::LeftClick)?;
        ensure!(
            target.prepare(window.rect, edit_check),
            "edit cancelled: focused text at caret does not match the OCR target"
        );
        check()?;
        // Setting a selection can synchronously move focus to another field
        // without changing the compositor's active window.
        ensure!(
            target.focused(window.rect),
            "edit cancelled: text field lost focus"
        );
        let mut child = Command::new("wtype")
            .args(keys.args)
            .stdin(Stdio::piped())
            .spawn()
            .context("start wtype for Vim editing")?;
        let write = child
            .stdin
            .take()
            .context("missing wtype stdin")?
            .write_all(keys.input.as_bytes());
        let status = child.wait()?;
        ensure!(status.success(), "wtype failed with {status}");
        write.context("sending text to wtype")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replace_only_edits_the_verified_selection() {
        let delete = Change::Write {
            count: 4,
            text: String::new(),
        }
        .keys()
        .unwrap();
        assert_eq!(delete.args, ["-k", "Delete"]);
        let replace = Change::Write {
            count: 4,
            text: "new".into(),
        }
        .keys()
        .unwrap();
        assert_eq!(replace.args, ["-"]);
    }
    #[test]
    fn data_is_never_parsed_as_options_or_control_keys() {
        let keys = Change::Write {
            count: 0,
            text: "-k Return".into(),
        }
        .keys()
        .unwrap();
        assert_eq!(keys.args, ["-"]);
        assert_eq!(keys.input, "-k Return");
        for text in ["a\n", "b\r", "x\t", "\0", "\u{1b}"] {
            assert!(validate(text).is_err());
        }
    }
}
