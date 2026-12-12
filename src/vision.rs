//! Local screen capture for visual hints and Vim text navigation.
mod ocr;
pub use ocr::Reading;

use crate::{session::Rect, vim::Word};
use anyhow::{Context, Result, ensure};
use std::{env, path::PathBuf, process::Command};

pub fn detect(output: &str, width: u32, height: u32) -> Result<Vec<Rect>> {
    let ppm = capture(output, width, height, true)?;
    let frame = Frame::parse(&ppm)?;
    Ok(contours(&frame)
        .into_iter()
        .filter_map(|rect| frame.logical(rect, width, height))
        .collect())
}

pub fn words(output: &str, width: u32, height: u32, languages: &str) -> Result<Vec<Word>> {
    Reading::start(output, width, height, languages)?.wait()
}

fn capture(output: &str, width: u32, height: u32, contour: bool) -> Result<Vec<u8>> {
    ensure!(
        !output.is_empty() && width > 0 && height > 0,
        "invalid output"
    );
    let mut grim = Command::new("grim");
    if contour {
        // Keep the edge thresholds in logical pixels even on HiDPI outputs.
        grim.args(["-s", "1"]);
    }
    let capture = grim
        .args(["-o", output, "-t", "ppm", "-"])
        .output()
        .context("cannot run grim for visual hints")?;
    ensure!(
        capture.status.success(),
        "grim could not capture the selected output"
    );
    Ok(capture.stdout)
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

    fn logical_words(&self, words: Vec<Word>, width: u32, height: u32) -> Vec<Word> {
        words
            .into_iter()
            .filter_map(|mut word| {
                word.rect = self.logical(word.rect, width, height)?;
                Some(word)
            })
            .collect()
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

fn parse_ocr(bytes: &[u8]) -> Result<Vec<Word>> {
    let tsv = std::str::from_utf8(bytes).context("invalid Tesseract response")?;
    ensure!(
        tsv.starts_with("level\tpage_num\t"),
        "Tesseract returned no TSV header"
    );
    Ok(tsv.lines().filter_map(word).collect())
}

fn word(line: &str) -> Option<Word> {
    let mut fields = line.splitn(12, '\t');
    if fields.next()? != "5" {
        return None;
    }
    let x = fields.nth(5)?.parse().ok()?;
    let y = fields.next()?.parse().ok()?;
    let w = fields.next()?.parse().ok()?;
    let h = fields.next()?.parse().ok()?;
    let confidence: f32 = fields.next()?.parse().ok()?;
    let text = fields.next()?.trim();
    (confidence >= 35.0 && !text.is_empty()).then(|| Word {
        rect: Rect { x, y, w, h },
        text: text.to_owned(),
    })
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
        assert!(parse_ocr(b"Save settings\n").is_err());
        assert!(parse_ocr(b"level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n").unwrap().is_empty());
    }

    #[test]
    fn ocr_preserves_utf8_for_vim_and_scales_to_output_pixels() {
        let data = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n5\t1\t1\t1\t1\t1\t20\t10\t30\t12\t97.3\t文件\n";
        let frame = Frame {
            width: 200,
            height: 100,
            rgb: &[],
        };
        let words = frame.logical_words(parse_ocr(data.as_bytes()).unwrap(), 100, 50);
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
        let r = word(row).unwrap().rect;
        assert_eq!((r.x, r.y, r.w, r.h), (100, 24, 30, 18));
        assert!(word(&row.replacen('5', "4", 1)).is_none());
        assert!(word(&row.replace("72.6", "2.5")).is_none());
        assert!(word(&row.replace("设置", " ")).is_none());
        assert!(word("5\t1").is_none());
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
