//! Text queries, labelled word jumps and buffered one-line changes all run
//! inside the keyboard grab. Only a confirmed change can escape the overlay.
use super::{Change, Key, Outcome, View, Vim};
use crate::session::{Badge, labels};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) enum Prompt {
    WriteOverflow,
    Substitute(super::substitute::Command),
    Character {
        command: char,
        count: usize,
        yank: bool,
    },
    Find {
        query: String,
        matches: Matches,
    },
    Jump {
        prefix: String,
        codes: Vec<String>,
    },
    Write {
        index: usize,
        after: bool,
        count: usize,
        text: String,
        overwrite: bool,
    },
    Replace {
        index: usize,
        count: usize,
    },
}

#[derive(Default)]
pub(super) struct Matches {
    pub backward: bool,
    pub ranges: Vec<Range<usize>>,
}

impl Matches {
    fn next(&self, from: usize, reverse: bool, count: usize) -> Option<usize> {
        let len = self.ranges.len();
        if len == 0 {
            return None;
        }
        let index = if self.backward ^ reverse {
            self.ranges.partition_point(|r| r.start < from) + len - count % len
        } else {
            self.ranges.partition_point(|r| r.start <= from) + count - 1
        };
        Some(self.ranges[index % len].start)
    }
}

pub(super) fn printable(key: Key, shift: bool) -> Option<char> {
    let c = match key {
        Key::Letter(c) if shift => c.to_ascii_uppercase(),
        Key::Letter(c) | Key::Symbol(c) => c,
        Key::Space => ' ',
        Key::Digit(d) => char::from_digit(u32::from(d), 10)?,
        _ => return None,
    };
    (!c.is_control()).then_some(c)
}

fn modify(s: &mut String, key: Key, shift: bool, max: usize) -> bool {
    if key == Key::Backspace {
        if let Some((start, _)) = s.grapheme_indices(true).next_back() {
            s.truncate(start);
        }
    } else if let Some(c) = printable(key, shift) {
        if s.len() + c.len_utf8() > max {
            return false;
        }
        s.push(c);
    }
    true
}

impl Vim {
    pub(super) fn prompt_view(&self, view: &mut View) {
        match &self.prompt {
            Some(Prompt::WriteOverflow) => {
                view.status = "VIM    Input exceeds 1024 bytes    Esc: discard".into();
            }
            Some(Prompt::Substitute(command)) => command.view(self, view),
            Some(Prompt::Character { command, .. }) => {
                view.status =
                    format!("VIM    {command}    Type a character on this line    Esc: cancel");
            }
            Some(Prompt::Find { query, matches }) => {
                let marker = if matches.backward { '?' } else { '/' };
                view.status = format!(
                    "VIM  {marker}{query}    {} matches   Enter: find   Esc: cancel",
                    matches.ranges.len()
                );
                view.highlights = matches
                    .ranges
                    .iter()
                    .flat_map(|r| self.text.cells[r.clone()].iter().map(|c| c.rect))
                    .collect();
            }
            Some(Prompt::Jump { prefix, codes }) => {
                view.status = format!("VIM  JUMP    {prefix}   Type a word label   Esc: cancel");
                view.badges = codes
                    .iter()
                    .zip(&self.text.words)
                    .filter(|(label, _)| label.starts_with(prefix))
                    .map(|(label, r)| Badge {
                        label: label.clone(),
                        rect: self.text.cells[r.start].rect,
                        typed: prefix.len(),
                    })
                    .collect();
            }
            Some(Prompt::Write {
                text,
                count,
                overwrite,
                ..
            }) => {
                let mode = if *overwrite || *count > 0 {
                    "REPLACE"
                } else {
                    "INSERT"
                };
                view.status = format!(
                    "VIM {mode}    {}|    Enter: apply    Esc: discard",
                    text.chars()
                        .rev()
                        .take(56)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<String>()
                );
            }
            Some(Prompt::Replace { .. }) => {
                view.status = "VIM  REPLACE    Type one character    Esc: discard".into()
            }
            None if !self.matches.ranges.is_empty() && self.visual.is_none() => {
                view.highlights = self
                    .matches
                    .ranges
                    .iter()
                    .flat_map(|r| self.text.cells[r.clone()].iter().map(|c| c.rect))
                    .collect();
            }
            None => {}
        }
    }

    pub(super) fn search(&mut self, key: char, count: usize) {
        match key {
            '/' | '?' => {
                self.prompt = Some(Prompt::Find {
                    query: String::new(),
                    matches: Matches {
                        backward: key == '?',
                        ranges: Vec::new(),
                    },
                });
            }
            's' => {
                let codes = labels(
                    "asdfghjklqwertyuiopzxcvbnm",
                    self.text.words.len().min(1024),
                    false,
                )
                .unwrap();
                self.prompt = Some(Prompt::Jump {
                    prefix: String::new(),
                    codes,
                });
            }
            _ => {
                if let Some(target) = self.matches.next(self.cursor, key == 'N', count) {
                    self.cursor = target;
                    self.goal_x = None;
                }
            }
        }
    }

    pub(super) fn handle_prompt(&mut self, mut prompt: Prompt, key: Key, shift: bool) -> Outcome {
        if key == Key::Escape {
            return Outcome::Continue;
        }
        match &mut prompt {
            Prompt::WriteOverflow => {}
            Prompt::Substitute(command) => {
                if let Some(outcome) = command.input(self, key, shift) {
                    return outcome;
                }
            }
            Prompt::Character {
                command,
                count,
                yank,
            } => {
                if let Some(target) = printable(key, shift) {
                    let find = super::motions::CharacterFind {
                        command: *command,
                        target,
                    };
                    self.last_find = Some(find);
                    return self.find_character(find, *count, *yank, false, false);
                }
            }
            Prompt::Find { query, matches } => {
                if key == Key::Enter {
                    if !query.is_empty() {
                        self.matches = std::mem::take(matches);
                        self.last_query = std::mem::take(query);
                    }
                    self.search('n', 1);
                    return Outcome::Continue;
                }
                modify(query, key, shift, 96);
                matches.ranges = self.text.find(query);
            }
            Prompt::Jump { prefix, codes } => {
                if key == Key::Backspace {
                    prefix.pop();
                } else if let Key::Letter(c) = key {
                    prefix.push(c.to_ascii_uppercase());
                    if let Some(i) = codes.iter().position(|code| code == prefix) {
                        self.cursor = self.text.words[i].start;
                        self.goal_x = None;
                        return Outcome::Continue;
                    }
                    if !codes.iter().any(|code| code.starts_with(prefix.as_str())) {
                        prefix.pop();
                    }
                }
            }
            Prompt::Write {
                index,
                after,
                count,
                text,
                overwrite,
            } => {
                if key == Key::Enter {
                    if text.is_empty() {
                        return Outcome::Continue;
                    }
                    let len = if *overwrite {
                        let line = &self.text.lines[self.text.line(self.cursor)];
                        text.graphemes(true).count().min(line.end - self.cursor)
                    } else {
                        *count
                    };
                    return self.plan(
                        *index,
                        *after,
                        Change::Write {
                            count: len,
                            text: std::mem::take(text),
                        },
                    );
                }
                if !modify(text, key, shift, 1024) {
                    // Never submit a prefix or let trailing input become commands.
                    prompt = Prompt::WriteOverflow;
                }
            }
            Prompt::Replace { index, count } => {
                if let Some(c) = printable(key, shift) {
                    return self.plan(
                        *index,
                        false,
                        Change::Write {
                            count: *count,
                            text: c.to_string().repeat(*count),
                        },
                    );
                }
            }
        }
        self.prompt = Some(prompt);
        Outcome::Continue
    }
}
