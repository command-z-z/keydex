//! Session-local registers. Motion recordings never include typed text, clicks or edits.
use super::{Outcome, Vim};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct Motion {
    pub key: char,
    pub count: usize,
    pub counted: bool,
}

#[derive(Default)]
pub(super) struct Registers {
    pub text: BTreeMap<char, String>,
    pub recording: Option<char>,
    pub last: Option<Motion>,
    sequences: BTreeMap<char, Vec<Motion>>,
    previous: Option<char>,
}

impl Registers {
    pub fn remember(&mut self, motion: Motion) {
        self.last = Some(motion);
        if let Some(name) = self.recording {
            let sequence = self.sequences.entry(name).or_default();
            sequence.push(motion);
            if sequence.len() >= 128 {
                self.recording = None;
            }
        }
    }
}

impl Vim {
    pub(super) fn register(&mut self, op: char, name: char, count: usize) {
        let name = if op == '@' && name == '@' {
            let Some(last) = self.registers.previous else {
                return;
            };
            last
        } else if name.is_ascii_alphabetic() {
            name.to_ascii_lowercase()
        } else {
            return;
        };
        if op == 'q' {
            self.registers.sequences.remove(&name);
            self.registers.recording = Some(name);
            return;
        }
        if let Some(sequence) = self.registers.sequences.get(&name).cloned() {
            self.registers.previous = Some(name);
            for _ in 0..count.min(100) {
                for step in &sequence {
                    self.motion(step.key, step.count, step.counted);
                    self.registers.last = Some(*step);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CharacterFind {
    pub command: char,
    pub target: char,
}

impl Vim {
    pub(super) fn find_character(
        &mut self,
        find: CharacterFind,
        count: usize,
        yank: bool,
        repeating: bool,
        reverse: bool,
    ) -> Outcome {
        let backwards = find.command.is_uppercase() ^ reverse;
        let till = matches!(find.command, 't' | 'T');
        let line = &self.text.lines[self.text.line(self.cursor)];
        let from = self.cursor;
        // Repeating t/T must skip the adjacent glyph that just stopped us.
        let skip = usize::from(till && repeating);
        let matches = |i: &usize| self.text.starts_with(*i, find.target);
        let hit = if backwards {
            (line.start..from.saturating_sub(skip))
                .rev()
                .filter(matches)
                .nth(count - 1)
        } else {
            (from + 1 + skip..line.end).filter(matches).nth(count - 1)
        };
        let Some(hit) = hit else {
            self.notice = Some("Character not found on this line");
            return Outcome::Continue;
        };
        self.cursor = if backwards {
            hit + usize::from(till)
        } else {
            hit - usize::from(till)
        };
        self.goal_x = None;
        if yank {
            let end = if backwards { from } else { self.cursor + 1 };
            let start = self.cursor.min(from);
            if start < end {
                return Outcome::Copy(self.text.copy(start..end));
            }
        }
        Outcome::Continue
    }
}
