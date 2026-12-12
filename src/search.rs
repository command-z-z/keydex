//! Search works without an input method, including mixed Han and Latin names.
use pinyin::ToPinyin;
use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub struct Index {
    pub text: String,
    folded: String,
    spelling: String,
    initials: String,
}

/// Normalize once per keystroke, independent of the number of controls.
pub struct Needle {
    folded: String,
    compact: String,
}

impl Needle {
    pub fn new(query: &str) -> Self {
        let folded = query.trim().to_lowercase();
        let compact = folded.chars().filter(|c| !c.is_whitespace()).collect();
        Self { folded, compact }
    }

    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub enum Rank {
    Exact,
    Spelling,
    Prefix,
    Word,
    Initials,
    Substring,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Field {
    Folded,
    Spelling,
    Initials,
}

// Both the fast hint index and the optional Vim cursor map must expand each
// character in exactly the same way, including Unicode lowercase expansions.
fn encode(text: &str, mut push: impl FnMut(Field, usize, &str)) {
    let mut start = true;
    let mut lower = false;
    for (i, c) in text.chars().enumerate() {
        let py = c.to_pinyin();
        let initial = start || (c.is_uppercase() && lower);
        for folded in c.to_lowercase() {
            let mut buffer = [0; 4];
            let value = folded.encode_utf8(&mut buffer);
            push(Field::Folded, i, value);
            if py.is_none() && c.is_alphanumeric() {
                push(Field::Spelling, i, value);
                if initial {
                    push(Field::Initials, i, value);
                }
            }
        }
        if let Some(py) = py {
            push(Field::Spelling, i, py.plain());
            push(Field::Initials, i, &py.plain()[..1]);
        }
        start = py.is_some() || !c.is_alphanumeric();
        lower = c.is_lowercase();
    }
}

impl Index {
    pub fn new(text: String) -> Self {
        let mut index = Self::default();
        encode(&text, |field, _, s| {
            match field {
                Field::Folded => &mut index.folded,
                Field::Spelling => &mut index.spelling,
                Field::Initials => &mut index.initials,
            }
            .push_str(s);
        });
        index.text = text;
        index
    }

    pub fn matches(&self, query: &str) -> bool {
        self.rank(&Needle::new(query)).is_some()
    }

    pub fn rank(&self, needle: &Needle) -> Option<Rank> {
        let q = &needle.folded;
        let compact = &needle.compact;
        let name = self.folded.trim();
        if name == q {
            return Some(Rank::Exact);
        }
        if self.spelling == *compact {
            return Some(Rank::Spelling);
        }
        if name.starts_with(q) || self.spelling.starts_with(compact) {
            return Some(Rank::Prefix);
        }
        let mut substring = false;
        for (at, _) in name.match_indices(q) {
            if name[..at].ends_with(|c: char| !c.is_alphanumeric()) {
                return Some(Rank::Word);
            }
            substring = true;
        }
        if self.initials.contains(compact) {
            return Some(Rank::Initials);
        }
        (substring || self.spelling.contains(compact)).then_some(Rank::Substring)
    }

    /// Non-overlapping matches in original zero-based character offsets. Keep
    /// the byte-to-character map out of the hint index until Vim requests it.
    pub fn ranges(&self, query: &str) -> Vec<Range<usize>> {
        let needle = Needle::new(query);
        if needle.is_empty() {
            return vec![];
        }
        let mut ranges = vec![];
        for (field, source, q) in [
            (Field::Folded, &self.folded, &needle.folded),
            (Field::Spelling, &self.spelling, &needle.compact),
            (Field::Initials, &self.initials, &needle.compact),
        ] {
            if !source.contains(q) {
                continue;
            }
            let mut offsets = Vec::with_capacity(source.len());
            encode(&self.text, |kind, i, s| {
                if field == kind {
                    offsets.extend(std::iter::repeat_n(i, s.len()));
                }
            });
            for (at, _) in source.match_indices(q) {
                let range = offsets[at]..offsets[at + q.len() - 1] + 1;
                if ranges.last() != Some(&range) {
                    ranges.push(range);
                }
            }
            break;
        }
        ranges
    }
}

pub fn matches(text: &str, query: &str) -> bool {
    Index::new(text.to_owned()).matches(query)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chinese_and_initials() {
        for query in ["设置", "shezhi", "SZ", "she zhi", "设置中心", "szzx"] {
            assert!(matches("设置中心", query), "{query}");
        }
        assert!(!matches("设置中心", "szxw"));
        assert!(matches("Save As", "sa"));
        assert!(matches("openRecentFile", "orf"));
        assert!(matches("Open menu", "OPEN m"));
        assert!(matches("打开 PDF", "dkp"));
    }
}

#[test]
fn romanized_ranges_are_original_character_offsets() {
    let index = Index::new("系统设置系统设置".into());
    assert_eq!(index.ranges("sz"), vec![2..4, 6..8]);
    assert_eq!(index.ranges("she zhi"), vec![2..4, 6..8]);
    assert_eq!(index.ranges("设置"), vec![2..4, 6..8]);
    assert_eq!(
        Index::new("🎵打开 PDF".into()).ranges("dkp").first(),
        Some(&(1..5))
    );
    assert_eq!(
        Index::new("ABC📖ABC".into()).ranges("abc"),
        vec![0..3, 4..7]
    );
    assert!(index.ranges(" ").is_empty());
    assert!(index.ranges("不存在").is_empty());
}
