//! Search works without an input method, including mixed Han and Latin names.
use pinyin::ToPinyin;

#[derive(Clone, Debug, Default)]
pub struct Index {
    pub text: String,
    spelling: String,
    initials: String,
}

impl Index {
    pub fn new(text: String) -> Self {
        let mut spelling = String::new();
        let mut initials = String::new();
        let mut start = true;
        let mut lower = false;
        for c in text.chars() {
            if let Some(py) = c.to_pinyin() {
                spelling.push_str(py.plain());
                initials.push_str(&py.plain()[..1]);
                start = true;
            } else if c.is_alphanumeric() {
                spelling.extend(c.to_lowercase());
                if start || (c.is_uppercase() && lower) {
                    initials.extend(c.to_lowercase());
                }
                start = false;
            } else {
                start = true;
            }
            lower = c.is_lowercase();
        }
        Self {
            text,
            spelling,
            initials,
        }
    }
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() || self.text.to_lowercase().contains(&q) {
            return true;
        }
        let compact: String = q.chars().filter(|c| !c.is_whitespace()).collect();
        self.spelling.contains(&compact) || self.initials.contains(&compact)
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
