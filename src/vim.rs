//! Vim motions over an immutable snapshot. Navigation and visual mode only
//! affect the overlay. The caller handles copy, clicks or verified changes.
mod edit;
mod motions;
mod prompt;
mod substitute;
mod text;
use crate::session::{Key, Point, Rect, View};
pub use edit::{Change, Edit};
use prompt::{Matches, Prompt};
use std::ops::Range;
use text::Text;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Word {
    #[serde(flatten)]
    pub rect: Rect,
    pub text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Cancel,
    Copy(String),
    Select(Point),
    Edit(Edit),
}

#[derive(Default, PartialEq)]
struct Pending {
    count: usize,
    yank: Option<usize>,
    prefix: Option<char>,
    operator_count: usize,
}

impl Pending {
    fn label(&self) -> String {
        let mut s = String::new();
        if let Some(n) = self.yank {
            if n > 0 {
                s.push_str(&n.to_string());
            }
            s.push('y');
        }
        if self.operator_count > 1 {
            s.push_str(&self.operator_count.to_string());
        }
        if let Some(op) = self.prefix {
            match op {
                'D' => s.push_str("di"),
                'C' => s.push_str("ci"),
                _ => s.push(op),
            }
        }
        if self.count > 0 {
            s.push_str(&self.count.to_string());
        }

        s
    }
}

struct Visual {
    anchor: usize,
    linewise: bool,
    block: bool,
}

pub struct Vim {
    text: Text,
    cursor: usize,
    visual: Option<Visual>,
    goal_x: Option<i32>,
    pending: Pending,
    edit: bool,
    prompt: Option<Prompt>,
    registers: motions::Registers,
    matches: Matches,
    last_find: Option<motions::CharacterFind>,
    last_query: String,
    named: Option<char>,
    scope: edit::Scope,
    last_change: Option<edit::RepeatChange>,
    notice: Option<&'static str>,
}

impl Vim {
    pub fn new(words: Vec<Word>) -> anyhow::Result<Self> {
        Ok(Self {
            text: Text::new(words)?,
            cursor: 0,
            visual: None,
            goal_x: None,
            pending: Pending::default(),
            edit: false,
            prompt: None,
            registers: motions::Registers::default(),
            matches: Matches::default(),
            last_find: None,
            last_query: String::new(),
            named: None,
            scope: edit::Scope::default(),
            last_change: None,
            notice: None,
        })
    }

    pub fn with_edit(mut self, enabled: bool) -> Self {
        self.edit = enabled;
        self
    }

    /// Restore a screen position, never a cell index from a different image.
    pub fn resume_at(&mut self, point: Point) {
        self.cursor = self
            .text
            .cells
            .iter()
            .enumerate()
            .min_by_key(|(_, cell)| {
                let center = cell.rect.center();
                u128::from(center.x.abs_diff(point.x)).pow(2)
                    + u128::from(center.y.abs_diff(point.y)).pow(2)
            })
            .map_or(0, |(i, _)| i);
        self.goal_x = None;
    }

    /// Transfer only commands that remain meaningful after a fresh capture.
    pub fn carry_from(&mut self, previous: &mut Vim) {
        self.registers = std::mem::take(&mut previous.registers);
        self.last_find = previous.last_find.take();
        if self.edit && previous.edit {
            self.last_change = previous.last_change.take();
        }
        self.last_query = std::mem::take(&mut previous.last_query);
        self.matches = Matches {
            backward: previous.matches.backward,
            ranges: self.text.find(&self.last_query),
        };
    }

    pub fn repeat_movement(&self) -> bool {
        self.prompt.is_none()
    }

    fn selection(&self, visual: &Visual) -> Vec<Range<usize>> {
        if !visual.block {
            return std::iter::once(self.range(visual.anchor, visual.linewise)).collect();
        }
        let a = self.text.line(visual.anchor);
        let b = self.text.line(self.cursor);
        let first = self.text.cells[visual.anchor].rect;
        let last = self.text.cells[self.cursor].rect;
        // Use the outer glyph edges as column boundaries. OCR cells vary in
        // width, and separate lines need not share a left margin.
        let left = first.x.min(last.x);
        let right = (first.x + first.w as i32).max(last.x + last.w as i32);
        self.text.lines[a.min(b)..=a.max(b)]
            .iter()
            .map(|line| {
                let cells = &self.text.cells[line.clone()];
                let inside = |c: &text::Cell| (left..right).contains(&c.rect.center().x);
                let Some(start) = cells.iter().position(inside) else {
                    return line.end..line.end;
                };
                let end = cells.iter().rposition(inside).unwrap();
                line.start + start..line.start + end + 1
            })
            .collect()
    }

    fn range(&self, anchor: usize, linewise: bool) -> Range<usize> {
        let start = anchor.min(self.cursor);
        let end = anchor.max(self.cursor);
        if linewise {
            self.text.lines[self.text.line(start)].start..self.text.lines[self.text.line(end)].end
        } else {
            start..end + 1
        }
    }

    pub fn view(&self) -> View {
        let (mode, hints) = match &self.visual {
            Some(v) => (
                if v.block {
                    "BLOCK"
                } else if v.linewise {
                    "VISUAL LINE"
                } else {
                    "VISUAL"
                },
                "y: copy   Esc: normal",
            ),
            None => (
                if self.edit { "EDIT" } else { "NORMAL" },
                if self.edit {
                    "/: find  s: jump   i/a: type   v: select   Esc: exit"
                } else {
                    "/: find   s: jump   v/V: select   yy: copy line   Enter: choose   Esc: exit"
                },
            ),
        };
        let mut prefix = self.pending.label();
        if let Some(name) = self.named {
            prefix.insert(0, name);
            prefix.insert(0, '"');
        }
        let row = self.text.line(self.cursor) + 1;
        let rows = self.text.lines.len();
        let highlights = self
            .visual
            .as_ref()
            .map(|v| {
                self.selection(v)
                    .into_iter()
                    .flat_map(|range| self.text.cells[range].iter())
                    .map(|c| c.rect)
                    .collect()
            })
            .unwrap_or_default();
        let mut view = View {
            badges: Vec::new(),
            region: None,
            status: format!("VIM {mode}  {row}/{rows}   hjkl  w b e   {hints}   {prefix}"),
            highlights,
            cursor: Some(self.text.cells[self.cursor].rect),
        };
        if let Some(recording) = self.registers.recording {
            view.status.insert_str(0, &format!("REC @{recording}   "));
        }
        self.prompt_view(&mut view);
        if let Some(notice) = self.notice {
            view.status = notice.into();
        }
        view
    }

    pub fn handle(&mut self, key: Key, shift: bool) -> Outcome {
        self.notice = None;
        if self.prompt.is_none() && matches!(key, Key::Letter(':') | Key::Symbol(':')) {
            self.prompt = Some(Prompt::Substitute(substitute::Command::new(self)));
            self.pending = Pending::default();
            self.named = None;
            return Outcome::Continue;
        }
        if self.pending.prefix == Some('"') {
            self.pending = Pending::default();
            if let Key::Letter(name) = key
                && name.is_ascii_alphabetic()
                && !shift
            {
                self.named = Some(name);
            }
            return Outcome::Continue;
        }
        let result = self.interpret(key, shift);
        if let Some(name) = self.named
            && self.pending == Pending::default()
            && self.prompt.is_none()
        {
            self.named = None;
            if let Outcome::Copy(text) = result {
                self.visual = None;
                if text.len() > 65536 {
                    self.notice = Some("Selection exceeds the 64 KiB register limit");
                    self.registers.text.remove(&name);
                } else {
                    self.registers.text.insert(name, text);
                    self.notice = Some("Copied to session register");
                }
                return Outcome::Continue;
            }
        }
        result
    }

    fn interpret(&mut self, key: Key, shift: bool) -> Outcome {
        if let Some(prompt) = self.prompt.take() {
            return self.handle_prompt(prompt, key, shift);
        }
        self.scope = edit::Scope::default();
        if self.named.is_some() && key == Key::Escape {
            self.pending = Pending::default();
            return Outcome::Continue;
        }
        if (self.pending != Pending::default() || self.named.is_some())
            && matches!(key, Key::Ctrl(_) | Key::Enter)
        {
            self.pending = Pending::default();
            return Outcome::Continue;
        }
        let key = match key {
            Key::Ctrl('v') => {
                self.visual = match self.visual.take() {
                    Some(v) if v.block => None,
                    _ => Some(Visual {
                        anchor: self.cursor,
                        linewise: false,
                        block: true,
                    }),
                };
                self.pending = Pending::default();
                return Outcome::Continue;
            }
            Key::Ctrl('r') if self.edit && self.visual.is_none() => {
                return self.plan(self.cursor, false, Change::Redo);
            }
            Key::Letter(c) if shift => c.to_ascii_uppercase(),
            Key::Letter(c) | Key::Arrow(c) | Key::Symbol(c) => c,
            Key::Digit(0) if self.pending.count == 0 => '0',
            Key::Digit(digit) => {
                self.pending.count = (self.pending.count * 10 + usize::from(digit)).min(9999);
                return Outcome::Continue;
            }
            Key::Escape => {
                let pending = std::mem::take(&mut self.pending);
                return if self.visual.take().is_none() && pending == Pending::default() {
                    Outcome::Cancel
                } else {
                    Outcome::Continue
                };
            }
            Key::Enter => return Outcome::Select(self.text.cells[self.cursor].rect.center()),
            _ => {
                self.pending = Pending::default();
                return Outcome::Continue;
            }
        };

        let Pending {
            count,
            yank,
            prefix,
            operator_count,
        } = std::mem::take(&mut self.pending);
        let n = count
            .max(1)
            .saturating_mul(yank.unwrap_or(1).max(1))
            .saturating_mul(operator_count.max(1))
            .min(9999);
        if self.named.is_some() && yank.is_none() && !matches!(key, 'y' | 'Y' | 'p' | 'P') {
            return Outcome::Continue;
        }
        // Reject invalid yank suffixes before dispatching commands. In
        // particular, an accidental yx must never issue a delete request.
        if yank.is_some()
            && !matches!(
                key,
                'y' | 'Y'
                    | 'i'
                    | 'g'
                    | 'G'
                    | 'h'
                    | 'j'
                    | 'k'
                    | 'l'
                    | 'w'
                    | 'b'
                    | 'e'
                    | '0'
                    | '$'
                    | 'f'
                    | 'F'
                    | 't'
                    | 'T'
                    | ';'
                    | ','
            )
        {
            return Outcome::Continue;
        }
        let before = self.cursor;
        match (prefix, key) {
            (None, '"') if count == 0 => self.pending.prefix = Some('"'),
            (Some(op @ ('q' | '@')), register) => self.register(op, register, n),
            (None, 'q') if self.registers.recording.take().is_some() => {}
            (None, 'q' | '@') => {
                self.pending.prefix = Some(key);
                self.pending.count = count;
            }
            (None, '.') => {
                if self.edit && self.last_change.is_some() {
                    if self.visual.is_some() || count > 0 {
                        self.notice = Some("Repeat one change from normal mode");
                        return Outcome::Continue;
                    }
                    return self.repeat_change();
                }
                if let Some(last) = self.registers.last {
                    self.motion(
                        last.key,
                        if count > 0 { count } else { last.count },
                        count > 0 || last.counted,
                    );
                }
            }
            (None, 'f' | 'F' | 't' | 'T') => {
                self.prompt = Some(Prompt::Character {
                    command: key,
                    count: n,
                    yank: yank.is_some(),
                });
            }
            (None, ';' | ',') => {
                if let Some(last) = self.last_find {
                    return self.find_character(last, n, yank.is_some(), true, key == ',');
                }
            }
            (None, '/' | '?' | 's' | 'n' | 'N') => self.search(key, n),
            (Some('d'), 'd') if n == 1 => {
                return self.plan(before, false, Change::DeleteLine);
            }
            (Some('c' | 'd'), 'i') => {
                self.pending.prefix = Some(if prefix == Some('c') { 'C' } else { 'D' });
                self.pending.operator_count = n;
            }
            (Some('c' | 'd'), '$') if n == 1 => {
                self.scope = edit::Scope::ToEnd;
                let end = self.text.lines[self.text.line(before)].end;
                return self.replace(before..end, prefix.unwrap());
            }
            (None, 'i' | 'a' | 'x' | 'c' | 'd' | 'p' | 'P' | 'u' | 'r' | 'R' | 'C' | 'D')
                if key != 'i' || (yank.is_none() && self.visual.is_none()) =>
            {
                return self.edit(key, n);
            }
            (Some('i' | 'C' | 'D'), 'w') => {
                let words = &self.text.words;
                let first = words.partition_point(|w| w.end <= before);
                let start = words[first].start;
                let last = first + n - 1;
                let end = words[last.min(words.len() - 1)].end;
                if matches!(prefix, Some('C' | 'D')) {
                    if last >= words.len() || self.text.line(before) != self.text.line(end - 1) {
                        self.notice = Some("Select existing words on one line");
                        return Outcome::Continue;
                    }
                    self.scope = edit::Scope::Words(n);
                    return self.replace(start..end, if prefix == Some('C') { 'c' } else { 'd' });
                }
                if yank.is_some() {
                    return Outcome::Copy(self.text.copy(start..end));
                }
                self.visual = Some(Visual {
                    anchor: start,
                    linewise: false,
                    block: false,
                });
                self.cursor = end - 1;
                self.goal_x = None;
            }
            (None, 'g') | (None, 'i') if key == 'g' || yank.is_some() || self.visual.is_some() => {
                self.pending = Pending {
                    count,
                    yank,
                    prefix: Some(key),
                    operator_count: 0,
                };
            }
            (None, 'v' | 'V') => {
                let linewise = key == 'V';
                self.visual = match self.visual.take() {
                    Some(v) if !v.block && v.linewise == linewise => None,
                    Some(v) => Some(Visual {
                        linewise,
                        block: false,
                        ..v
                    }),
                    None => Some(Visual {
                        anchor: before,
                        linewise,
                        block: false,
                    }),
                };
            }
            (None, 'y' | 'Y') => {
                if let Some(v) = &self.visual {
                    return Outcome::Copy(
                        self.selection(v)
                            .into_iter()
                            .map(|range| self.text.copy(range))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                }
                if yank.is_some() || key == 'Y' {
                    let row = self.text.line(before);
                    let end = self.text.lines[(row + n - 1).min(self.text.lines.len() - 1)].end;
                    return Outcome::Copy(self.text.copy(self.text.lines[row].start..end));
                }
                self.pending.yank = Some(count);
            }
            (Some('g'), 'g') | (None, _) => {
                let Some(range) = self.motion(key, n, count > 0) else {
                    return Outcome::Continue;
                };
                if yank.is_some() {
                    return Outcome::Copy(self.text.copy(range));
                }
                self.registers.remember(motions::Motion {
                    key,
                    count: n,
                    counted: count > 0,
                });
            }
            _ => {}
        }
        Outcome::Continue
    }

    // Return the text range an operator would cover, which differs from an
    // inclusive visual selection for linewise and exclusive motions.
    fn motion(&mut self, key: char, n: usize, counted: bool) -> Option<Range<usize>> {
        let before = self.cursor;
        let row = self.text.line(before);
        let last_line = self.text.lines.len() - 1;
        let line = &self.text.lines[row];
        let words = &self.text.words;
        let mut exclusive = matches!(key, 'h' | 'l' | '0' | 'b');
        self.cursor = match key {
            'h' => before.saturating_sub(n).max(line.start),
            'l' => (before + n).min(line.end - 1),
            '0' => line.start,
            '$' => self.text.lines[(row + n - 1).min(last_line)].end - 1,
            'g' | 'G' => {
                let target = if counted {
                    n - 1
                } else if key == 'G' {
                    last_line
                } else {
                    0
                };
                self.text.lines[target.min(last_line)].start
            }
            'j' | 'k' => {
                let target = if key == 'k' {
                    row.saturating_sub(n)
                } else {
                    (row + n).min(last_line)
                };
                let x = *self
                    .goal_x
                    .get_or_insert(self.text.cells[before].rect.center().x);
                self.text.lines[target]
                    .clone()
                    .min_by_key(|&i| self.text.cells[i].rect.center().x.abs_diff(x))?
            }
            'b' => {
                let i = words.partition_point(|w| w.start < before);
                words[i.saturating_sub(n)].start
            }
            'w' => {
                let i = words.partition_point(|w| w.start <= before) + n - 1;
                exclusive = i < words.len();
                words.get(i).map_or(self.text.cells.len() - 1, |w| w.start)
            }
            'e' => {
                let i = words.partition_point(|w| w.end <= before + 1) + n - 1;
                words[i.min(words.len() - 1)].end - 1
            }
            _ => return None,
        };
        if !matches!(key, 'j' | 'k') {
            self.goal_x = None;
        }
        let mut range = self.range(before, matches!(key, 'j' | 'k' | 'g' | 'G'));
        if exclusive && before != self.cursor {
            range.end -= 1;
        }
        Some(range)
    }
}

#[cfg(test)]
mod tests;
