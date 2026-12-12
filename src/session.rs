use anyhow::Result;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    #[serde(rename = "width")]
    pub w: u32,
    #[serde(rename = "height")]
    pub h: u32,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Key {
    Letter(char),
    Digit(u8),
    Symbol(char),
    Ctrl(char),
    Refresh,
    Arrow(char),
    Backspace,
    Escape,
    Enter,
    Space,
    Tab,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Cancel,
    Select(Point),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub rect: Rect,
    pub label: String,
    pub typed: usize,
}
#[derive(Default, PartialEq, Eq)]
pub struct View {
    pub highlights: Vec<Rect>,
    pub cursor: Option<Rect>,
    pub badges: Vec<Badge>,
    pub status: String,
    pub region: Option<Rect>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Hints,
    Grid,
    Bisect,
    RecursiveGrid,
}

// Normal and reverse label order and bisect semantics follow Neru 7e4ad347a.
// See LICENSE-NERU and the replay fixtures under tests/fixtures.
impl Rect {
    pub fn center(self) -> Point {
        Point {
            x: self.x + (self.w / 2) as i32,
            y: self.y + (self.h / 2) as i32,
        }
    }
    pub fn clip(self, bounds: Self) -> Option<Self> {
        let x = self.x.max(0);
        let y = self.y.max(0);
        let right = self.x.saturating_add_unsigned(self.w).min(bounds.w as i32);
        let bottom = self.y.saturating_add_unsigned(self.h).min(bounds.h as i32);
        (right > x && bottom > y).then(|| Self {
            x,
            y,
            w: (right - x) as u32,
            h: (bottom - y) as u32,
        })
    }
    fn cut(mut self, key: char) -> Self {
        fn half(origin: &mut i32, size: &mut u32, low: bool, high: bool) {
            let n = *size / 2;
            if n < 2 {
                return;
            }
            if low {
                *size = n;
            }
            if high {
                *origin += n as i32;
                *size -= n;
            }
        }
        half(
            &mut self.x,
            &mut self.w,
            "hyb".contains(key),
            "lun".contains(key),
        );
        half(
            &mut self.y,
            &mut self.h,
            "kyu".contains(key),
            "jbn".contains(key),
        );
        self
    }
}

pub fn alphabet_keys(alphabet: &str) -> Result<Vec<char>> {
    let mut keys = Vec::new();
    for key in alphabet.chars() {
        anyhow::ensure!(
            key.is_ascii_alphabetic(),
            "label keys must be ASCII letters"
        );
        let key = key.to_ascii_uppercase();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    anyhow::ensure!(
        keys.len() >= 2,
        "at least two distinct letters are required"
    );
    Ok(keys)
}

pub fn labels(alphabet: &str, count: usize, reverse: bool) -> Result<Vec<String>> {
    let keys = alphabet_keys(alphabet)?;
    let base = keys.len();
    anyhow::ensure!(count <= base.pow(3), "too many labels for this alphabet");
    if reverse {
        let len = if count <= base {
            1
        } else if count <= base * base {
            2
        } else {
            3
        };
        return Ok((0..count)
            .map(|mut i| {
                (0..len)
                    .map(|_| {
                        let letter = keys[i % base];
                        i /= base;
                        letter
                    })
                    .collect()
            })
            .collect());
    }

    // Keep as many short codes as possible. Every expanded prefix buys
    // base-1 more leaves. Only expand the tail so early keys stay short.
    let mut pending: Vec<String> = keys.iter().map(char::to_string).collect();
    let mut result = Vec::with_capacity(count);
    while result.len() + pending.len() < count {
        let extra = count - result.len() - pending.len();
        let keep = pending.len().saturating_sub(extra.div_ceil(base - 1));
        result.extend(pending.drain(..keep));
        pending = pending
            .iter()
            .flat_map(|prefix| keys.iter().map(move |c| format!("{prefix}{c}")))
            .collect();
    }
    result.extend(pending.into_iter().take(count - result.len()));
    Ok(result)
}

fn grid(region: Rect, sub: bool, keys: &[u8; 9]) -> Vec<Badge> {
    let n = if sub { 3 } else { 9 };
    let mut badges = Vec::with_capacity((n * n) as usize);
    for row in 0..n {
        for col in 0..n {
            let x = col * region.w / n;
            let y = row * region.h / n;
            let w = (col + 1) * region.w / n - x;
            let h = (row + 1) * region.h / n - y;
            if w == 0 || h == 0 {
                continue;
            }
            let rect = Rect {
                x: region.x + x as i32,
                y: region.y + y as i32,
                w,
                h,
            };
            let label = if sub {
                char::from(keys[(row * n + col) as usize]).to_string()
            } else {
                format!(
                    "{}{}",
                    keys[row as usize] as char, keys[col as usize] as char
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

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Target {
    #[serde(flatten)]
    pub rect: Rect,
    #[serde(default, alias = "title", alias = "name")]
    pub text: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Default)]
struct Query {
    pattern: String,
    selected: usize,
}

pub struct Session {
    names: std::collections::HashMap<String, (crate::search::Index, String)>,
    query: Option<Query>,
    mode: Mode,
    screen: Rect,
    hints: Vec<Badge>,
    prefix: String,
    history: Vec<(Rect, String)>,
}

impl Session {
    pub fn new(
        mode: Mode,
        w: u32,
        h: u32,
        rects: Vec<Rect>,
        alphabet: &str,
        reverse: bool,
    ) -> Result<Self> {
        anyhow::ensure!(w > 0 && h > 0, "empty output");
        let screen = Rect { x: 0, y: 0, w, h };
        let mut targets: Vec<_> = rects.into_iter().filter_map(|r| r.clip(screen)).collect();
        targets.sort_unstable_by_key(|r| (r.y, r.x, r.w, r.h));
        let mut unique: Vec<Rect> = Vec::new();
        let limit = 512.min(alphabet_keys(alphabet)?.len().pow(3));
        for rect in targets {
            let c = rect.center();
            if unique.iter().all(|r| {
                let p = r.center();
                p.x.abs_diff(c.x) > 2 || p.y.abs_diff(c.y) > 2
            }) {
                unique.push(rect);
                if unique.len() == limit {
                    break;
                }
            }
        }
        let codes = labels(alphabet, unique.len(), reverse)?;
        let hints = unique
            .into_iter()
            .zip(codes)
            .map(|(rect, label)| Badge {
                rect,
                label,
                typed: 0,
            })
            .collect();
        Ok(Self {
            names: Default::default(),
            query: None,
            mode,
            screen,
            hints,
            prefix: String::new(),
            history: Vec::new(),
        })
    }

    pub fn describe(&mut self, targets: Vec<Target>) {
        let mut by_rect = std::collections::HashMap::new();
        for t in targets {
            if let Some(r) = t.rect.clip(self.screen) {
                by_rect.entry(r).or_insert(t);
            }
        }
        for badge in &self.hints {
            if let Some(t) = by_rect.remove(&badge.rect) {
                self.names.insert(
                    badge.label.clone(),
                    (crate::search::Index::new(t.text), t.role),
                );
            }
        }
    }

    pub fn description(&self, label: &str) -> (&str, &str) {
        self.names.get(label).map_or(("", ""), |(index, role)| {
            (index.text.as_str(), role.as_str())
        })
    }

    pub fn can_search(&self) -> bool {
        self.names.values().any(|(name, _)| !name.text.is_empty())
    }

    pub fn start_search(&mut self, pattern: String) {
        self.prefix.clear();
        self.query = Some(Query {
            pattern,
            selected: 0,
        });
    }
    pub fn query(&self) -> Option<&str> {
        self.query.as_ref().map(|q| q.pattern.as_str())
    }
    pub fn is_hints(&self) -> bool {
        self.mode == Mode::Hints
    }
    pub fn can_refresh(&self) -> bool {
        self.is_hints() && self.query.is_none() && self.prefix.is_empty()
    }

    fn results(&self) -> impl Iterator<Item = &Badge> {
        let query = self.query().unwrap_or_default();
        self.hints.iter().filter(move |b| {
            query.is_empty()
                || self
                    .names
                    .get(&b.label)
                    .is_some_and(|(index, _)| index.matches(query))
        })
    }

    fn search_key(&mut self, key: Key) -> Outcome {
        let count = self.results().count();
        let q = self.query.as_mut().unwrap();
        match key {
            Key::Escape => self.query = None,
            Key::Tab | Key::Arrow('j' | 'l') if count > 0 => q.selected = (q.selected + 1) % count,
            Key::Arrow('h' | 'k') if count > 0 => q.selected = (q.selected + count - 1) % count,
            Key::Enter => {
                let selected = q.selected;
                if let Some(b) = self.results().nth(selected) {
                    return Outcome::Select(b.rect.center());
                }
            }
            Key::Backspace => {
                q.pattern.pop();
                q.selected = 0;
            }
            _ => {
                let c = match key {
                    Key::Letter(c) | Key::Symbol(c) => c,
                    Key::Digit(n) => char::from(b'0' + n),
                    Key::Space => ' ',
                    _ => return Outcome::Continue,
                };
                if q.pattern.len() < 256 {
                    q.pattern.push(c);
                    q.selected = 0;
                }
            }
        }
        Outcome::Continue
    }

    fn region(&self) -> Rect {
        self.history.last().map(|(r, _)| *r).unwrap_or(self.screen)
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if (self.screen.w, self.screen.h) == (w, h) || w == 0 || h == 0 {
            return;
        }
        for badge in &mut self.hints {
            let r = &mut badge.rect;
            r.x = (i64::from(r.x) * i64::from(w) / i64::from(self.screen.w)) as i32;
            r.y = (i64::from(r.y) * i64::from(h) / i64::from(self.screen.h)) as i32;
            r.w = ((u64::from(r.w) * u64::from(w) / u64::from(self.screen.w)) as u32).max(1);
            r.h = ((u64::from(r.h) * u64::from(h) / u64::from(self.screen.h)) as u32).max(1);
        }
        self.screen.w = w;
        self.screen.h = h;
        self.history.clear();
        self.prefix.clear();
    }

    fn badges(&self) -> Vec<Badge> {
        match self.mode {
            Mode::Hints => self.hints.clone(),
            Mode::Grid => grid(self.region(), !self.history.is_empty(), b"ASDFGHJKL"),
            Mode::RecursiveGrid => grid(self.region(), true, b"RTYFGHVBN"),
            Mode::Bisect => vec![],
        }
    }

    pub fn view(&self) -> View {
        if let Some(q) = &self.query {
            let badges: Vec<_> = self.results().cloned().collect();
            let cursor = badges.get(q.selected).map(|b| b.rect);
            let position = if cursor.is_some() { q.selected + 1 } else { 0 };
            return View {
                status: format!(
                    "HINTS   /{}    {position}/{}    Tab: next   Enter: select   Esc: clear",
                    q.pattern,
                    badges.len()
                ),
                badges,
                cursor,
                ..View::default()
            };
        }
        let mut badges = self.badges();
        badges.retain(|b| b.label.starts_with(&self.prefix));
        for badge in &mut badges {
            badge.typed = self.prefix.len();
        }
        let status = match self.mode {
            Mode::Hints => format!("HINTS   {} targets   /: search   F5: refresh", badges.len()),
            Mode::Grid if self.history.is_empty() => "GRID   Row + column".to_owned(),
            Mode::Grid => "GRID   A S D / F G H / J K L   Enter: center".to_owned(),
            Mode::RecursiveGrid => {
                "ZOOM   R T Y / F G H / V B N   Enter: select   Space: reset".to_owned()
            }
            Mode::Bisect => "BISECT   H J K L / Y U B N   Enter: select   Space: reset".to_owned(),
        };
        View {
            badges,
            status: format!("{status}    Tab: mode   Esc: cancel"),
            region: (self.mode != Mode::Hints).then(|| self.region()),
            ..View::default()
        }
    }

    pub fn on_key(&mut self, key: Key) -> Outcome {
        if self.query.is_some() {
            return self.search_key(key);
        }
        match key {
            Key::Symbol('/') if self.is_hints() => self.start_search(String::new()),
            Key::Escape => return Outcome::Cancel,
            Key::Tab => {
                self.mode = match self.mode {
                    Mode::Hints => Mode::Grid,
                    Mode::Grid => Mode::Bisect,
                    Mode::Bisect => Mode::RecursiveGrid,
                    Mode::RecursiveGrid if !self.hints.is_empty() => Mode::Hints,
                    Mode::RecursiveGrid => Mode::Grid,
                };
                self.history.clear();
                self.prefix.clear();
            }
            Key::Backspace => {
                if self.prefix.pop().is_none()
                    && let Some((_, previous)) = self.history.pop()
                {
                    self.prefix = previous;
                }
            }
            Key::Space => {
                self.prefix.clear();
                self.history.clear();
            }
            Key::Enter
                if matches!(self.mode, Mode::Bisect | Mode::RecursiveGrid)
                    || !self.history.is_empty() =>
            {
                return Outcome::Select(self.region().center());
            }
            Key::Letter(c) if self.mode == Mode::Bisect => {
                let next = self.region().cut(c.to_ascii_lowercase());
                if next != self.region() {
                    self.history.push((next, String::new()));
                }
            }
            Key::Letter(c) => {
                let mut next = self.prefix.clone();
                next.push(c.to_ascii_uppercase());
                let badges = self.badges();
                if let Some(badge) = badges.iter().find(|b| b.label == next) {
                    if self.mode == Mode::RecursiveGrid && self.region() == badge.rect {
                        return Outcome::Continue;
                    }
                    if self.mode == Mode::RecursiveGrid
                        || (self.mode == Mode::Grid && self.history.is_empty())
                    {
                        self.history
                            .push((badge.rect, std::mem::take(&mut self.prefix)));
                    } else {
                        return Outcome::Select(badge.rect.center());
                    }
                } else if badges.iter().any(|b| b.label.starts_with(&next)) {
                    self.prefix = next;
                }
            }
            _ => {}
        }
        Outcome::Continue
    }
}

#[cfg(test)]
mod tests;
