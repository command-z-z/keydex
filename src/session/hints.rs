//! Stable hint labels and a searchable index of all visible controls.
use super::{Badge, Point, Rect, Target, alphabet_keys, labels};
use crate::search::{Index, Needle};
use anyhow::Result;
use std::{collections::HashMap, ops::Range};

struct Location {
    rect: Rect,
    names: Vec<(Index, String)>,
    glyphs: Vec<Rect>,
}

pub(super) struct Hints {
    sites: Vec<Location>,
    by_rect: HashMap<Rect, usize>,
    codes: Vec<String>,
}

struct Hit {
    span: Option<Range<usize>>,
    site: usize,
    name: usize,
    slot: usize,
}

pub(super) struct Query {
    pub pattern: String,
    pub selected: usize,
    chosen: Option<usize>,
    hits: Vec<Hit>,
}

impl Location {
    fn span(&self, name: usize, pattern: &str) -> Option<Range<usize>> {
        if self.glyphs.is_empty() {
            return None;
        }
        self.names.get(name)?.0.ranges(pattern).into_iter().next()
    }

    fn bounds(&self, span: Option<Range<usize>>) -> Rect {
        let Some(cells) = span.and_then(|s| self.glyphs.get(s)) else {
            return self.rect;
        };
        cells
            .iter()
            .copied()
            .reduce(|a, b| {
                let x = a.x.min(b.x);
                let y = a.y.min(b.y);
                Rect {
                    x,
                    y,
                    w: (a.x + a.w as i32).max(b.x + b.w as i32).abs_diff(x),
                    h: (a.y + a.h as i32).max(b.y + b.h as i32).abs_diff(y),
                }
            })
            .unwrap_or(self.rect)
    }
}

impl Hit {
    fn rect(&self, hints: &Hints) -> Rect {
        hints.sites[self.site].bounds(self.span.clone())
    }
}

impl Hints {
    pub fn new(screen: Rect, rects: Vec<Rect>, alphabet: &str, reverse: bool) -> Result<Self> {
        let mut targets: Vec<_> = rects.into_iter().filter_map(|r| r.clip(screen)).collect();
        targets.sort_unstable_by_key(|r| (r.y, r.x, r.w, r.h));
        let mut sites: Vec<Location> = Vec::new();
        let mut by_rect = HashMap::new();
        let mut cells: HashMap<(i32, i32), usize> = HashMap::new();
        for rect in targets {
            let c = rect.center();
            // At most one accepted center fits in a 3 × 3 cell. Looking at
            // its neighbors preserves the two-pixel rule without a quadratic
            // scan of a dense table or document.
            let (x, y) = (c.x / 3, c.y / 3);
            let found = (y - 1..=y + 1)
                .flat_map(|row| (x - 1..=x + 1).map(move |col| (col, row)))
                .filter_map(|cell| cells.get(&cell).copied())
                .filter(|&i| {
                    let p = sites[i].rect.center();
                    p.x.abs_diff(c.x) <= 2 && p.y.abs_diff(c.y) <= 2
                })
                .min();
            let site = found.unwrap_or_else(|| {
                let i = sites.len();
                sites.push(Location {
                    rect,
                    names: vec![],
                    glyphs: Vec::new(),
                });
                cells.insert((x, y), i);
                i
            });
            by_rect.insert(rect, site);
        }
        let limit = 512.min(alphabet_keys(alphabet)?.len().pow(3));
        let count = sites.len().min(limit);
        let codes = if crate::config::style().alternate_hands {
            super::alternating::codes(alphabet, count, reverse)?
        } else {
            labels(alphabet, count, reverse)?
        };
        Ok(Self {
            sites,
            by_rect,
            codes,
        })
    }

    pub fn describe(&mut self, screen: Rect, targets: Vec<Target>) {
        for t in targets {
            if let Some(r) = t.rect.clip(screen)
                && let Some(&i) = self.by_rect.get(&r)
            {
                let names = &mut self.sites[i].names;
                names.push((Index::new(t.text), t.role));
                // Prefer the first usable name over an anonymous parent.
                if names[0].0.text.is_empty() {
                    let last = names.len() - 1;
                    if !names[last].0.text.is_empty() {
                        names.swap(0, last);
                    }
                }
            }
        }
    }

    pub fn set_ocr_glyphs(&mut self, glyphs: Vec<(Rect, Vec<Rect>)>, filter: Option<&str>) {
        for (rect, cells) in glyphs {
            if let Some(&i) = self.by_rect.get(&rect) {
                let site = &mut self.sites[i];
                site.glyphs = cells;
                if let Some(filter) = filter {
                    site.rect = site.bounds(site.span(0, filter));
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    pub fn can_search(&self) -> bool {
        self.sites.iter().any(|s| {
            s.names
                .first()
                .is_some_and(|(name, _)| !name.text.is_empty())
        })
    }

    pub fn description(&self, label: &str, query: Option<&Query>) -> (&str, &str) {
        let Some(slot) = self.codes.iter().position(|code| code == label) else {
            return ("", "");
        };
        let (site, name) = query
            .and_then(|q| q.hits.iter().find(|hit| hit.slot == slot))
            .map_or((slot, 0), |hit| (hit.site, hit.name));
        self.sites[site]
            .names
            .get(name)
            .map_or(("", ""), |(index, role)| {
                (index.text.as_str(), role.as_str())
            })
    }

    fn matches(&self, pattern: &str) -> Vec<Hit> {
        let needle = Needle::new(pattern);
        let limit = self.codes.len();
        if needle.is_empty() {
            return (0..limit)
                .map(|site| Hit {
                    site,
                    name: 0,
                    span: None,
                    slot: site,
                })
                .collect();
        }
        let mut sorted = self
            .sites
            .iter()
            .enumerate()
            .filter_map(|(site, point)| {
                let (rank, name) = point
                    .names
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (index, _))| index.rank(&needle).map(|rank| (rank, i)))
                    .min()?;
                Some((rank, site, name))
            })
            .collect::<Vec<_>>();
        // Break rank ties in screen order, even when just a subset fits.
        if sorted.len() > limit {
            sorted.select_nth_unstable(limit);
            sorted.truncate(limit);
        }
        sorted.sort_unstable();
        // A normal hint keeps its original code. A result beyond the normal
        // display limit can borrow a code from a hidden hint until Esc.
        let mut used = vec![false; limit];
        for &(_, site, _) in &sorted {
            if site < limit {
                used[site] = true;
            }
        }
        let mut free = (0..limit).filter(|&i| !used[i]);
        sorted
            .into_iter()
            .map(|(_, site, name)| {
                let slot = if site < limit {
                    site
                } else {
                    free.next().expect("one code per visible result")
                };
                Hit {
                    site,
                    name,
                    slot,
                    span: self.sites[site].span(name, pattern),
                }
            })
            .collect()
    }

    pub fn search(&self, pattern: String) -> Query {
        let hits = self.matches(&pattern);
        Query {
            pattern,
            selected: 0,
            chosen: None,
            hits,
        }
    }

    pub fn nearest(&self, p: Point, query: Option<&Query>) -> Option<Point> {
        let distance = |center: &Point| {
            let x = u64::from(center.x.abs_diff(p.x));
            let y = u64::from(center.y.abs_diff(p.y));
            x * x + y * y
        };
        if let Some(query) = query {
            query
                .hits
                .iter()
                .map(|hit| hit.rect(self).center())
                .min_by_key(distance)
        } else {
            self.sites[..self.codes.len()]
                .iter()
                .map(|site| site.rect.center())
                .min_by_key(distance)
        }
    }

    pub fn rects(&mut self) -> impl Iterator<Item = &mut Rect> {
        self.sites
            .iter_mut()
            .flat_map(|p| std::iter::once(&mut p.rect).chain(p.glyphs.iter_mut()))
    }

    pub fn badges(&self, query: Option<&Query>) -> Vec<Badge> {
        let badge = |rect: Rect, slot: usize| Badge {
            rect,
            label: self.codes[slot].clone(),
            typed: 0,
        };
        match query {
            Some(q) => q
                .hits
                .iter()
                .map(|hit| badge(hit.rect(self), hit.slot))
                .collect(),
            None => (0..self.codes.len())
                .map(|site| badge(self.sites[site].rect, site))
                .collect(),
        }
    }
}

impl Query {
    pub fn cycle(&mut self, backward: bool) {
        let count = self.hits.len();
        if count != 0 {
            let delta = if backward { count - 1 } else { 1 };
            self.selected = (self.selected + delta) % count;
            self.chosen = Some(self.hits[self.selected].site);
        }
    }

    pub fn selected_rect(&self, hints: &Hints) -> Option<Rect> {
        self.hits.get(self.selected).map(|hit| hit.rect(hints))
    }

    pub fn update(&mut self, hints: &Hints) {
        self.hits = hints.matches(&self.pattern);
        // Typing alone follows the best result. Once the user has cycled to
        // a particular control, keep that location while it still matches.
        if let Some(site) = self.chosen
            && let Some(position) = self.hits.iter().position(|hit| hit.site == site)
        {
            self.selected = position;
        } else {
            self.selected = 0;
            self.chosen = None;
        }
    }
}
