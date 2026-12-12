//! Read in screen order. Sparse-text OCR can report each UI label as its own
//! block, so align boxes by their vertical centres before sorting left to right.
use super::{Rect, Word};
use anyhow::{Result, ensure};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Cell {
    pub rect: Rect,
    byte: usize,
}

// Motions and selections always index graphemes, including inter-word spaces.
// Line breaks live only in the string, so a cursor never lands on a newline.
#[derive(Default)]
pub(super) struct Text {
    content: String,
    pub cells: Vec<Cell>,
    pub lines: Vec<Range<usize>>,
    pub words: Vec<Range<usize>>,
}

impl Text {
    pub fn new(mut input: Vec<Word>) -> Result<Self> {
        input.retain(|w| w.rect.w > 0 && w.rect.h > 0 && !w.text.trim().is_empty());
        ensure!(!input.is_empty(), "no readable text found for Vim mode");
        for word in &input {
            let r = word.rect;
            ensure!(
                r.x >= 0
                    && r.y >= 0
                    && r.x.checked_add_unsigned(r.w).is_some()
                    && r.y.checked_add_unsigned(r.h).is_some(),
                "invalid word position"
            );
        }
        input.sort_by_key(|w| w.rect.center().y);
        let mut text = Text::default();
        let mut rest = input.as_mut_slice();
        while let Some(first) = rest.first() {
            let bottom = first.rect.y + first.rect.h as i32;
            let count = rest.partition_point(|w| w.rect.center().y < bottom);
            let (row, tail) = rest.split_at_mut(count);
            row.sort_by_key(|w| w.rect.x);
            text.add_row(row);
            rest = tail;
        }
        Ok(text)
    }

    fn add_row(&mut self, row: &[Word]) {
        if !self.lines.is_empty() {
            self.content.push('\n');
        }
        let start = self.cells.len();
        for (index, word) in row.iter().enumerate() {
            if index > 0
                && let Some(space) = gap(&row[index - 1], word)
            {
                self.push(" ", space);
            }

            // Tesseract TSV gives word boxes, not individual glyph bearings.
            // Divide the box into graphemes and keep even the last one inside it.
            let mut r = word.rect;
            // Some CJK tokens span the next several tokens in Tesseract TSV.
            if let Some(next) = row.get(index + 1)
                && next.rect.x > r.x
            {
                r.w = r.w.min(next.rect.x.abs_diff(r.x));
            }
            let glyphs = word.text.trim().graphemes(true);
            let count = glyphs.clone().count() as u64;
            let edge = |i: usize| (i as u64 * u64::from(r.w) / count) as u32;
            let mut start_word = true;
            for (i, glyph) in glyphs.enumerate() {
                let left = edge(i);
                let rect = Rect {
                    x: r.x + left as i32,
                    w: (edge(i + 1) - left).max(1),
                    ..r
                };
                if glyph.trim().is_empty() {
                    start_word = true;
                } else if start_word {
                    let pos = self.cells.len();
                    self.words.push(pos..pos + 1);
                    start_word = false;
                } else {
                    self.words.last_mut().unwrap().end += 1;
                }
                self.push(glyph, rect);
            }
        }
        self.lines.push(start..self.cells.len());
    }

    fn push(&mut self, glyph: &str, rect: Rect) {
        self.cells.push(Cell {
            rect,
            byte: self.content.len(),
        });
        self.content.push_str(glyph);
    }

    pub fn line(&self, cursor: usize) -> usize {
        self.lines.partition_point(|line| line.end <= cursor)
    }

    pub fn find(&self, query: &str) -> Vec<Range<usize>> {
        if query.is_empty() {
            return Vec::new();
        }
        let needle = query.to_ascii_lowercase();
        let mut matches = Vec::new();
        for line in &self.lines {
            let mut text = self.copy(line.clone());
            text.make_ascii_lowercase();
            let base = self.cells[line.start].byte;
            for (at, part) in text.match_indices(&needle) {
                let start = self.cells.partition_point(|c| c.byte <= base + at) - 1;
                let end = self
                    .cells
                    .partition_point(|c| c.byte < base + at + part.len());
                matches.push(start..end);
            }
        }
        if !matches.is_empty() || query.trim().is_empty() {
            return matches;
        }
        // Only fall back to phonetic matches when there is no literal match.
        for line in &self.lines {
            let index = crate::search::Index::new(self.copy(line.clone()));
            let base = self.cells[line.start].byte;
            let ranges = index.ranges(query);
            if ranges.is_empty() {
                continue;
            }
            // The phonetic index returns Unicode scalar offsets. Use UTF-8
            // positions to map them back onto whole displayed graphemes.
            let mut offsets: Vec<_> = index.text.char_indices().map(|(i, _)| base + i).collect();
            offsets.push(base + index.text.len());
            for found in ranges {
                let start = self
                    .cells
                    .partition_point(|c| c.byte <= offsets[found.start])
                    - 1;
                let end = self.cells.partition_point(|c| c.byte < offsets[found.end]);
                matches.push(start..end);
            }
        }
        matches
    }

    pub fn starts_with(&self, index: usize, c: char) -> bool {
        self.content[self.cells[index].byte..].starts_with(c)
    }

    pub fn copy(&self, range: Range<usize>) -> String {
        let byte = |i: usize| self.cells.get(i).map_or(self.content.len(), |c| c.byte);
        self.content[byte(range.start)..byte(range.end)]
            .trim_end_matches('\n')
            .to_owned()
    }
}

fn gap(left: &Word, right: &Word) -> Option<Rect> {
    let x = left.rect.x + left.rect.w as i32;
    let w = u32::try_from(right.rect.x - x).ok()?;
    let h = left.rect.h.min(right.rect.h);
    // Tesseract commonly splits adjacent Han characters into separate tokens.
    let cjk = |c| {
        matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' |
        '\u{f900}'..='\u{faff}' | '\u{ff01}'..='\u{ff60}' | '\u{20000}'..='\u{323af}')
    };
    let adjacent = left.text.trim().ends_with(cjk) || right.text.trim().starts_with(cjk);
    if w == 0
        || (adjacent && w < h.div_ceil(2))
        || right
            .text
            .trim()
            .starts_with([',', '.', '!', ':', ';', '?', ')', ']'])
    {
        return None;
    }
    Some(Rect {
        x,
        y: left.rect.y,
        w,
        h,
    })
}
