//! Local screen capture for visual hints and Vim text navigation.
mod ocr;
pub use ocr::Reading;

use crate::{
    CaptureScope, Cli, CommandName, Strategy,
    desktop::{Desktop, Window},
    session::Rect,
    vim::Word,
};
use anyhow::{Context, Result, ensure};
use std::{env, path::PathBuf, process::Command};

/// A local rectangle and its matching global grim selection. A named screen
/// is used for full captures. An explicit window never widens to a screen.
pub struct Capture {
    selector: &'static str,
    value: String,
    rect: Rect,
}

impl Capture {
    pub fn new(desk: &Desktop, window: Option<Window>, scope: CaptureScope) -> Result<Self> {
        let s = desk.screen;
        if scope != CaptureScope::Screen
            && let Some(window) = window
        {
            let rect = window
                .rect
                .clip(s)
                .context("focused window lies outside the selected output")?;
            let value = format!("{},{} {}x{}", s.x + rect.x, s.y + rect.y, rect.w, rect.h);
            return Ok(Self {
                selector: "-g",
                value,
                rect,
            });
        }
        ensure!(
            scope != CaptureScope::Window,
            "no focused window to capture"
        );
        Ok(Self {
            selector: "-o",
            value: desk.output.clone(),
            rect: Rect { x: 0, y: 0, ..s },
        })
    }

    fn ppm(&self, logical: bool) -> Result<Vec<u8>> {
        let mut grim = Command::new("grim");
        if logical {
            grim.args(["-s", "1"]);
        }
        let capture = grim
            .args([self.selector, &self.value, "-t", "ppm", "-"])
            .output()
            .context("cannot run grim for visual hints")?;
        ensure!(
            capture.status.success(),
            "grim could not capture the selected region"
        );
        Ok(capture.stdout)
    }

    pub fn detect(&self) -> Result<Vec<Rect>> {
        let ppm = self.ppm(true)?;
        Ok(Frame::parse(&ppm)?.regions(self.rect))
    }

    pub fn read(&self, cli: &Cli) -> Result<Reading> {
        let options = Options {
            rect: self.rect,
            segment: cli.strategy == Strategy::Segment,
            hints: cli.mode == CommandName::Hints,
            confidence: cli.min_confidence,
        };
        Reading::start(self.ppm(options.segment)?, options, &cli.lang)
    }
}

#[derive(Clone, Copy)]
struct Options {
    rect: Rect,
    hints: bool,
    segment: bool,
    confidence: u8,
}

#[derive(Debug)]
pub struct Scan {
    pub words: Vec<Word>,
    pub shapes: Vec<Rect>,
    /// Individual Han glyphs, indexed by the original hint rectangle. OCR
    /// supplies word boxes, so only subdivide within a single token.
    pub han: Vec<(Rect, Vec<Rect>)>,
}

struct Frame<'a> {
    width: usize,
    height: usize,
    rgb: &'a [u8],
}

impl<'a> Frame<'a> {
    fn parse(ppm: &'a [u8]) -> Result<Self> {
        // grim writes a P6 header of exactly three lines. The next byte may
        // itself be a newline, space, or '#', so don't trim the pixel data.
        let mut parts = ppm.splitn(4, |&b| b == b'\n');
        let error = "invalid PPM frame from grim";
        ensure!(parts.next() == Some(b"P6"), error);
        let (w, h) = std::str::from_utf8(parts.next().context(error)?)?
            .split_once(' ')
            .context(error)?;
        let width: usize = w.parse().context(error)?;
        let height: usize = h.parse().context(error)?;
        ensure!(
            width > 0 && height > 0 && parts.next() == Some(b"255"),
            error
        );
        let rgb = parts.next().context(error)?;
        ensure!(
            width.checked_mul(height).and_then(|n| n.checked_mul(3)) == Some(rgb.len()),
            error
        );
        Ok(Self { width, height, rgb })
    }

    fn convert(&self, r: Rect, bounds: Rect) -> Option<Rect> {
        let local = self.logical(r, bounds.w, bounds.h)?;
        Some(Rect {
            x: local.x + bounds.x,
            y: local.y + bounds.y,
            ..local
        })
    }

    fn regions(&self, bounds: Rect) -> Vec<Rect> {
        contours(self)
            .into_iter()
            .filter_map(|r| self.convert(r, bounds))
            .collect()
    }

    fn scan(&self, bytes: &[u8], options: Options) -> Result<Scan> {
        let mut words: Vec<Word> = Vec::new();
        let mut han: Vec<(Rect, Vec<Rect>)> = Vec::new();
        let mut previous = None;
        for (line, mut word) in parse_ocr(bytes, options.confidence)? {
            let Some(rect) = self.convert(word.rect, options.rect) else {
                continue;
            };
            word.rect = rect;
            // Never join separate OCR blocks. Keep Latin words individually
            // addressable even when Tesseract assigns two buttons one line.
            if options.hints && word.text.chars().all(is_han) {
                if previous == Some(line)
                    && let Some(last) = words.last_mut()
                    && let Some((bounds, cells)) = han.last_mut()
                    && join_han(last, &word)
                {
                    *bounds = last.rect;
                    append_han(cells, &word);
                    continue;
                }
                let mut cells = Vec::new();
                append_han(&mut cells, &word);
                han.push((rect, cells));
                previous = Some(line);
            } else {
                previous = None;
            }
            words.push(word);
        }
        // Segment uses a single frame. A word has a more precise click point
        // than a surrounding outline. Keep text-free shapes such as icons.
        let mut shapes = if options.segment {
            self.regions(options.rect)
        } else {
            vec![]
        };
        shapes.retain(|shape| {
            !words.iter().any(|word| {
                let p = word.rect.center();
                (shape.x..shape.x + shape.w as i32).contains(&p.x)
                    && (shape.y..shape.y + shape.h as i32).contains(&p.y)
            })
        });
        Ok(Scan { words, shapes, han })
    }

    fn logical(&self, rect: Rect, width: u32, height: u32) -> Option<Rect> {
        // Map edges separately so that rounding never pushes a click outside
        // the output, even for a word at the far edge of a scaled screenshot.
        fn axis(pos: i32, len: u32, src: usize, dst: u32) -> Option<(i32, u32)> {
            let start = u32::try_from(pos).ok()?;
            let end = start.saturating_add(len);
            let (src, dst) = (src as u64, u64::from(dst));
            let first = u64::from(start) * dst / src;
            let last = (u64::from(end) * dst).div_ceil(src).min(dst);
            if len == 0 || first >= last {
                return None;
            }
            Some((i32::try_from(first).ok()?, (last - first) as u32))
        }
        let (x, w) = axis(rect.x, rect.w, self.width, width)?;
        let (y, h) = axis(rect.y, rect.h, self.height, height)?;
        Some(Rect { x, y, w, h })
    }
}

// A per-user install should not hide system languages or an explicit prefix.
pub fn local_tessdata(languages: &str) -> Option<PathBuf> {
    if env::var_os("TESSDATA_PREFIX").is_some() {
        return None;
    }
    let path = PathBuf::from(env::var_os("HOME")?).join(".local/share/keydex/tessdata");
    languages
        .split('+')
        .all(|lang| path.join(format!("{lang}.traineddata")).is_file())
        .then_some(path)
}

type Line = [u32; 4];

fn parse_ocr(bytes: &[u8], threshold: u8) -> Result<impl Iterator<Item = (Line, Word)> + '_> {
    let tsv = std::str::from_utf8(bytes).context("invalid Tesseract response")?;
    ensure!(
        tsv.starts_with("level\tpage_num\t"),
        "Tesseract returned no TSV header"
    );
    Ok(tsv.lines().filter_map(move |s| word(s, threshold)))
}

fn word(line: &str, threshold: u8) -> Option<(Line, Word)> {
    let mut fields = line.splitn(12, '\t');
    if fields.next()? != "5" {
        return None;
    }
    let mut id = [0; 4];
    for field in &mut id {
        *field = fields.next()?.parse().ok()?;
    }
    let x = fields.nth(1)?.parse().ok()?;
    let y = fields.next()?.parse().ok()?;
    let w = fields.next()?.parse().ok()?;
    let h = fields.next()?.parse().ok()?;
    let confidence: f32 = fields.next()?.parse().ok()?;
    let text = fields.next()?.trim();
    (confidence >= f32::from(threshold) && !text.is_empty()).then(|| {
        (
            id,
            Word {
                rect: Rect { x, y, w, h },
                text: text.to_owned(),
            },
        )
    })
}

fn is_han(c: char) -> bool {
    matches!(c,'㐀'..='鿿'|'豈'..='﫿'|'𠀀'..='𲎯')
}

fn append_han(cells: &mut Vec<Rect>, word: &Word) {
    let r = word.rect;
    // Tesseract sometimes reports a token whose right edge spans the next
    // token. Stop the preceding glyph at the next known left edge.
    if let Some(previous) = cells.last_mut()
        && r.x > previous.x
    {
        previous.w = previous.w.min(r.x.abs_diff(previous.x));
    }
    let count = word.text.chars().count() as u64;
    let edge = |i| (i * u64::from(r.w) / count) as u32;
    for i in 0..count {
        let left = edge(i);
        cells.push(Rect {
            x: r.x + left as i32,
            w: (edge(i + 1) - left).max(1),
            ..r
        });
    }
}

fn join_han(last: &mut Word, word: &Word) -> bool {
    let a = last.rect;
    let b = word.rect;
    let height = a.h.min(b.h);
    // Keep distinct multi-character buttons separate across a visible gap.
    let separate_words = last.text.chars().nth(1).is_some() && word.text.chars().nth(1).is_some();
    let gap = if separate_words {
        height / 8
    } else if b.w <= height * 3 / 4 && word.text.chars().nth(1).is_none() {
        // A narrow single glyph may only cover part of its character cell.
        height / 2
    } else {
        height / 4
    };
    if b.x < a.x
        || b.x > a.x + a.w as i32 + gap as i32
        || a.center().y.abs_diff(b.center().y) > height / 3
    {
        return false;
    }
    last.rect.y = a.y.min(b.y);
    last.rect.h = (a.y + a.h as i32)
        .max(b.y + b.h as i32)
        .abs_diff(last.rect.y);
    last.rect.w = a.w.max((b.x + b.w as i32).abs_diff(a.x));
    last.text.push_str(&word.text);
    true
}

fn contours(frame: &Frame<'_>) -> Vec<Rect> {
    // Mark 3x3 cells containing a strong color transition. Grouping edges
    // at this resolution connects small gaps in icons and rounded borders.
    const CELL: usize = 3;
    let cols = frame.width.div_ceil(CELL);
    let rows = frame.height.div_ceil(CELL);
    let mut edges = vec![false; cols * rows];
    let stride = frame.width * 3;
    for y in 1..frame.height {
        let row = &mut edges[y / CELL * cols..][..cols];
        // Checkerboard sampling halves the work and still crosses thin
        // horizontal and vertical lines in every full cell.
        for x in (1 + y % 2..frame.width).step_by(2) {
            let i = y * stride + x * 3;
            if (i..i + 3).any(|p| {
                let channel = frame.rgb[p];
                channel.abs_diff(frame.rgb[p - 3]) >= 42
                    || channel.abs_diff(frame.rgb[p - stride]) >= 42
            }) {
                row[x / CELL] = true;
            }
        }
    }

    let mut boxes = Vec::new();
    let mut stack = Vec::new();
    for seed in 0..edges.len() {
        if !std::mem::take(&mut edges[seed]) {
            continue;
        }
        let top = seed / cols;
        let (mut left, mut right, mut bottom) = (seed % cols, seed % cols, top);
        stack.push(seed);
        while let Some(index) = stack.pop() {
            let (x, y) = (index % cols, index / cols);
            left = left.min(x);
            right = right.max(x);
            bottom = bottom.max(y);
            for r in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for c in x.saturating_sub(1)..=(x + 1).min(cols - 1) {
                    let neighbor = r * cols + c;
                    if std::mem::take(&mut edges[neighbor]) {
                        stack.push(neighbor);
                    }
                }
            }
        }
        // Reject tiny specks, long separators and window-sized frames.
        let w = (right - left + 1) * CELL;
        let h = (bottom - top + 1) * CELL;
        if !(12..=480).contains(&w) || !(9..=180).contains(&h) || w > 16 * h || h > 4 * w {
            continue;
        }
        boxes.push(Rect {
            x: (left * CELL) as i32,
            y: (top * CELL) as i32,
            w: w as u32,
            h: h as u32,
        });
        // A button border and its internal lettering make one target.
        for r in top..=bottom {
            edges[r * cols + left..=r * cols + right].fill(false);
        }
    }
    boxes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppm_preserves_first_pixel_and_rejects_truncated_data() {
        let ppm = b"P6\n1 1\n255\n\n #";
        assert_eq!(Frame::parse(ppm).unwrap().rgb, b"\n #");
        assert!(Frame::parse(&ppm[..ppm.len() - 1]).is_err());
        assert!(Frame::parse(b"P6\n0 0\n255\n").is_err());
    }

    #[test]
    fn plain_ocr_text_indicates_a_missing_tsv_output_mode() {
        assert!(parse_ocr(b"Save settings\n", 35).is_err());
        assert!(parse_ocr(b"level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n",35).unwrap().next().is_none());
    }

    #[test]
    fn ocr_preserves_utf8_for_vim_and_scales_to_output_pixels() {
        let data = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n5\t1\t1\t1\t1\t1\t20\t10\t30\t12\t97.3\t文件\n";
        let frame = Frame {
            width: 200,
            height: 100,
            rgb: &[],
        };
        let words = frame
            .scan(
                data.as_bytes(),
                Options {
                    rect: Rect {
                        x: 0,
                        y: 0,
                        w: 100,
                        h: 50,
                    },
                    segment: false,
                    hints: false,
                    confidence: 35,
                },
            )
            .unwrap()
            .words;
        assert_eq!(words[0].text, "文件");
        assert_eq!(
            words[0].rect,
            Rect {
                x: 10,
                y: 5,
                w: 15,
                h: 6
            }
        );
    }

    #[test]
    fn ocr_accepts_confident_word_boxes_only() {
        let row = "5\t1\t7\t2\t3\t4\t100\t24\t30\t18\t72.6\t设置";
        let r = word(row, 35).unwrap().1.rect;
        assert_eq!((r.x, r.y, r.w, r.h), (100, 24, 30, 18));
        assert!(word(&row.replacen('5', "4", 1), 35).is_none());
        assert!(word(&row.replace("72.6", "2.5"), 35).is_none());
        assert!(word(&row.replace("设置", " "), 35).is_none());
        assert!(word("5\t1", 35).is_none());
    }

    #[test]
    fn logical_coordinates_cover_even_a_single_scaled_pixel() {
        let frame = Frame {
            width: 150,
            height: 120,
            rgb: &[],
        };
        let edge = Rect {
            x: 149,
            y: 119,
            w: 1,
            h: 1,
        };
        let r = frame.logical(edge, 100, 80).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (99, 79, 1, 1));
        assert!(frame.logical(Rect { x: 150, ..edge }, 100, 80).is_none());
        assert!(frame.logical(Rect { w: 0, ..edge }, 100, 80).is_none());
    }

    #[test]
    fn contours_separate_controls_and_skip_nested_text_and_dividers() {
        let mut rgb = vec![0; 180 * 90 * 3];
        for (x, y, w, h) in [
            (12, 15, 81, 42),
            (30, 27, 33, 15),
            (120, 15, 30, 30),
            (5, 72, 160, 1),
        ] {
            for row in y..y + h {
                for col in x..x + w {
                    if row == y || row == y + h - 1 || col == x || col == x + w - 1 {
                        rgb[(row * 180 + col) * 3] = 230;
                    }
                }
            }
        }
        let frame = Frame {
            width: 180,
            height: 90,
            rgb: &rgb,
        };
        let boxes = contours(&frame);
        assert_eq!(boxes.len(), 2);
        assert_eq!((boxes[0].x, boxes[0].y), (12, 15));
        assert_eq!((boxes[1].x, boxes[1].y), (120, 15));
    }
}

#[test]
fn split_han_glyphs_stay_searchable_after_opening_visual_hints() {
    let frame = Frame {
        width: 120,
        height: 90,
        rgb: &[],
    };
    let ocr = "level\tpage_num\t...\n5\t1\t1\t1\t1\t1\t0\t4\t12\t16\t98\t设\n5\t1\t1\t1\t1\t2\t13\t4\t12\t16\t98\t置\n5\t1\t1\t1\t1\t3\t60\t4\t12\t16\t98\t另";
    let items = frame
        .scan(
            ocr.as_bytes(),
            Options {
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: 120,
                    h: 90,
                },
                segment: false,
                hints: true,
                confidence: 35,
            },
        )
        .unwrap()
        .words;
    assert_eq!(items.len(), 2);
    assert!(crate::search::matches(&items[0].text, "sz"));
    assert_eq!(items[0].rect.w, 25);
}
