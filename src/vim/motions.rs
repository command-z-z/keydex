//! Session-local movement registers. Never record typed text, clicks or edits.
use super::Vim;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct Motion {
    pub key: char,
    pub count: usize,
    pub counted: bool,
}

#[derive(Default)]
pub(super) struct Registers {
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
