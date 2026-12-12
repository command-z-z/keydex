//! A case-sensitive, literal substitution on one complete OCR line. The
//! preview and submission use the same parser. No regular expressions,
//! expansion, shell escapes or implicit last search.
use super::{Change, Key, Outcome, View, Vim, edit::validate, prompt::printable};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Command {
    text: String,
    disabled: Option<&'static str>,
}

struct Preview {
    result: String,
    first_offset: usize,
    matches: Vec<Range<usize>>,
}

impl Command {
    pub(super) fn new(vim: &Vim) -> Self {
        let disabled = if !vim.edit {
            Some("Read only. Start vim --edit")
        } else if vim.visual.is_some()
            || vim.pending != super::Pending::default()
            || vim.named.is_some()
        {
            Some("Use :s from normal mode")
        } else {
            None
        };
        Self {
            text: String::new(),
            disabled,
        }
    }

    fn preview(&self, vim: &Vim) -> Result<Preview, &'static str> {
        if let Some(reason) = self.disabled {
            return Err(reason);
        }
        let syntax = "Use :s/old/new/ or :s/old/new/g";
        let mut fields = self.text.strip_prefix("s/").ok_or(syntax)?.split('/');
        let old = fields.next().ok_or(syntax)?;
        let new = fields.next().ok_or(syntax)?;
        let flags = fields.next().ok_or(syntax)?;
        if old.is_empty() || !matches!(flags, "" | "g") || fields.next().is_some() {
            return Err(syntax);
        }
        let line = vim.text.lines[vim.text.line(vim.cursor)].clone();
        if line.len() > 512 {
            return Err("Line exceeds 512 characters");
        }
        let source = vim.text.copy(line.clone());
        if validate(&source).is_err() {
            return Err("Invalid source line");
        }
        let boundaries: Vec<_> = source
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .chain(std::iter::once(source.len()))
            .collect();
        if boundaries.len() != line.len() + 1 {
            return Err("Ambiguous OCR characters");
        }
        let index = |offset| {
            boundaries
                .binary_search(&offset)
                .map(|index| line.start + index)
                .map_err(|_| "Match includes only part of a character")
        };
        let mut matches = vec![];
        let mut result = String::new();
        let mut offset = 0;
        let mut first_offset = 0;
        for (start, needle) in source.match_indices(old) {
            if matches.is_empty() {
                first_offset = start;
            }
            let end = start + needle.len();
            matches.push(index(start)?..index(end)?);
            result.push_str(&source[offset..start]);
            result.push_str(new);
            if result.len() > 1024 {
                return Err("Result exceeds 1024 bytes");
            }
            offset = end;
            if flags.is_empty() {
                break;
            }
        }
        result.push_str(&source[offset..]);
        if matches.is_empty() || source == result {
            return Err("No change");
        }
        if result.len() > 1024 || result.graphemes(true).count() > 512 || validate(&result).is_err()
        {
            return Err("Invalid or oversized result");
        }
        Ok(Preview {
            result,
            first_offset,
            matches,
        })
    }

    pub(super) fn view(&self, vim: &Vim, view: &mut View) {
        let input: String = self
            .text
            .chars()
            .rev()
            .take(32)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let command = format!(":{input}|");
        match self.preview(vim) {
            Ok(preview) => {
                let full = &preview.result;
                // Show the changed portion even if it lies beyond the first
                // few dozen glyphs of an otherwise unchanged line.
                let start = if full.graphemes(true).count() <= 42 {
                    0
                } else {
                    full[..preview.first_offset]
                        .grapheme_indices(true)
                        .rev()
                        .nth(9)
                        .map_or(0, |(i, _)| i)
                };
                let end = full[start..]
                    .grapheme_indices(true)
                    .nth(42)
                    .map_or(full.len(), |(i, _)| start + i);
                let prefix = if start > 0 { "..." } else { "" };
                let suffix = if end < full.len() { "..." } else { "" };
                view.status = format!(
                    "VIM {command}  {}x  -> [{prefix}{}{suffix}]    Enter: apply   Esc: cancel",
                    preview.matches.len(),
                    &full[start..end]
                );
                view.highlights = preview
                    .matches
                    .into_iter()
                    .flat_map(|range| vim.text.cells[range].iter().map(|c| c.rect))
                    .collect();
            }
            Err(message) => view.status = format!("VIM {command}    {message}    Esc: cancel"),
        }
    }

    pub(super) fn input(&mut self, vim: &mut Vim, key: Key, shift: bool) -> Option<Outcome> {
        // Invalid input stays in the prompt. In particular, x or dd must
        // never be interpreted as an edit after a malformed command.
        if self.disabled.is_some() {
            return None;
        }
        if key == Key::Enter {
            if let Ok(preview) = self.preview(vim) {
                return Some(vim.plan(
                    vim.cursor,
                    false,
                    Change::Substitute {
                        text: preview.result,
                    },
                ));
            }
        } else if key == Key::Backspace {
            if let Some((start, _)) = self.text.grapheme_indices(true).next_back() {
                self.text.truncate(start);
            }
        } else if let Some(c) = printable(key, shift) {
            if self.text.len() + c.len_utf8() > 1024 {
                self.disabled = Some("Command exceeds 1024 bytes");
            } else {
                self.text.push(c);
            }
        } else {
            self.disabled = Some("Unsupported command key");
        }
        None
    }
}
