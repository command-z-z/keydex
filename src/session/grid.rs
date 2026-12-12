//! Use the same layout for labels, selection and help text.
use super::{Badge, Mode, Rect, alphabet_keys};
use anyhow::{Result, ensure};

#[derive(Clone)]
pub struct GridKeys {
    pub row_keys: String,
    pub column_keys: String,
    pub subgrid_keys: String,
    pub recursive_keys: String,
}

impl Default for GridKeys {
    fn default() -> Self {
        Self {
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
        Ok(())
    }

    pub(super) fn cells(&self, region: Rect, mode: Mode, refined: bool) -> Vec<Badge> {
        let sub = match mode {
            Mode::RecursiveGrid => Some(&self.recursive_keys),
            Mode::Grid if refined => Some(&self.subgrid_keys),
            _ => None,
        };
        let (rows, cols) = if sub.is_some() {
            (3, 3)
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
                let label = if let Some(keys) = sub {
                    letter(keys, row * cols + col).to_string()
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

    pub(super) fn status(&self, mode: Mode, refined: bool) -> String {
        if mode == Mode::Grid && !refined {
            return format!(
                "GRID   {} × {}   Row + column",
                self.row_keys.len(),
                self.column_keys.len()
            );
        }
        let (name, keys, action) = if mode == Mode::Grid {
            ("GRID", &self.subgrid_keys, "center")
        } else {
            ("ZOOM", &self.recursive_keys, "select   Space: reset")
        };
        let row = |i| {
            format!(
                "{} {} {}",
                letter(keys, i),
                letter(keys, i + 1),
                letter(keys, i + 2)
            )
        };
        format!(
            "{name}   {} / {} / {}   Enter: {action}",
            row(0),
            row(3),
            row(6)
        )
    }
}

fn letter(keys: &str, index: u32) -> char {
    char::from(keys.as_bytes()[index as usize]).to_ascii_uppercase()
}
