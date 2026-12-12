//! Use the same layout for labels, selection and help text.
use super::{Badge, Mode, Rect, alphabet_keys};
use anyhow::{Result, ensure};

#[derive(Clone)]
pub struct GridKeys {
    pub subgrid: bool,
    pub levels: Vec<Vec<String>>,
    pub row_keys: String,
    pub column_keys: String,
    pub subgrid_keys: String,
    pub recursive_keys: String,
}

impl Default for GridKeys {
    fn default() -> Self {
        Self {
            subgrid: true,
            levels: Vec::new(),
            row_keys: "asdfghjkl".into(),
            column_keys: "asdfghjkl".into(),
            subgrid_keys: "asdfghjkl".into(),
            recursive_keys: "rtyfghvbn".into(),
        }
    }
}

impl GridKeys {
    pub fn check(&self) -> Result<()> {
        for (name, keys, fixed) in [
            ("grid.row_keys", &self.row_keys, false),
            ("grid.column_keys", &self.column_keys, false),
            ("grid.subgrid_keys", &self.subgrid_keys, true),
            ("recursive_grid.keys", &self.recursive_keys, true),
        ] {
            ensure!(
                (!fixed || keys.len() == 9)
                    && keys.len() <= 26
                    && alphabet_keys(keys).is_ok_and(|v| v.len() == keys.len()),
                "{name} must have {} unique ASCII letters",
                if fixed { "9" } else { "2..26" }
            );
        }
        for (i, rows) in self.levels.iter().enumerate() {
            let width = rows.first().map_or(0, String::len);
            let keys = rows.concat();
            ensure!(
                width > 0
                    && rows.iter().all(|row| row.len() == width)
                    && alphabet_keys(&keys).is_ok_and(|v| v.len() == keys.len()),
                "recursive_grid.levels[{}] needs equal-length rows with 2..26 unique ASCII letters",
                i
            );
        }
        Ok(())
    }

    // Levels track selection history, so Backspace and reset rewind the layout.
    fn layout(&self, mode: Mode, depth: usize) -> Option<Vec<&str>> {
        let keys = match mode {
            Mode::RecursiveGrid => {
                if let Some(rows) = self.levels.get(depth).or_else(|| self.levels.last()) {
                    return Some(rows.iter().map(String::as_str).collect());
                }
                &self.recursive_keys
            }
            Mode::Grid if depth > 0 => &self.subgrid_keys,
            _ => return None,
        };
        Some(vec![&keys[..3], &keys[3..6], &keys[6..]])
    }

    pub(super) fn cells(&self, region: Rect, mode: Mode, depth: usize) -> Vec<Badge> {
        let sub = self.layout(mode, depth);
        let (rows, cols) = if let Some(keys) = &sub {
            (keys.len() as u32, keys[0].len() as u32)
        } else {
            (self.row_keys.len() as u32, self.column_keys.len() as u32)
        };
        let mut badges = Vec::with_capacity((rows * cols) as usize);
        for row in 0..rows {
            for col in 0..cols {
                let x = col * region.w / cols;
                let y = row * region.h / rows;
                let w = (col + 1) * region.w / cols - x;
                let h = (row + 1) * region.h / rows - y;
                if w == 0 || h == 0 {
                    continue;
                }
                let rect = Rect {
                    x: region.x + x as i32,
                    y: region.y + y as i32,
                    w,
                    h,
                };
                let label = if let Some(keys) = &sub {
                    letter(keys[row as usize], col).to_string()
                } else {
                    format!(
                        "{}{}",
                        letter(&self.row_keys, row),
                        letter(&self.column_keys, col)
                    )
                };
                badges.push(Badge {
                    label,
                    rect,
                    typed: 0,
                });
            }
        }
        badges
    }

    pub(super) fn status(&self, mode: Mode, depth: usize) -> String {
        let Some(keys) = self.layout(mode, depth) else {
            let action = if self.subgrid { "refine" } else { "select" };
            return format!(
                "GRID   {} × {}   Row + column: {action}",
                self.row_keys.len(),
                self.column_keys.len()
            );
        };
        let (name, action) = if mode == Mode::Grid {
            ("GRID", "center")
        } else {
            ("ZOOM", "select   Space: reset")
        };
        let rows = keys
            .iter()
            .map(|row| {
                row.chars()
                    .map(|c| c.to_ascii_uppercase().to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(" / ");
        format!("{name}   {rows}   Enter: {action}")
    }
}

fn letter(keys: &str, index: u32) -> char {
    char::from(keys.as_bytes()[index as usize]).to_ascii_uppercase()
}
