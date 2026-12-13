//! Sort keys computed in Rust (SQLite's NOCASE is ASCII-only): Unicode NFKC, lower case,
//! accents kept for display but folded for sorting, leading "The / A / An" and punctuation moved.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

pub fn fold(s: &str) -> String {
    s.nfkd().filter(|c| !is_combining_mark(*c)).collect::<String>().nfkc().collect::<String>().to_lowercase()
}

pub fn sort_key(s: &str) -> String {
    let f = fold(s.trim());
    let f = f.trim_start_matches(|c: char| !c.is_alphanumeric());
    let collapsed: String = f.split_whitespace().collect::<Vec<_>>().join(" ");
    for art in ["the ", "a ", "an "] {
        if let Some(rest) = collapsed.strip_prefix(art) {
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    collapsed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sort_keys() {
        assert_eq!(sort_key("The Beatles"), "beatles");
        assert_eq!(sort_key("  Björk "), "bjork");
        assert_eq!(sort_key("\"Heroes\""), "heroes\"");
        assert_eq!(sort_key("A"), "a");
        assert_eq!(sort_key("Ｃａｆé"), "cafe");
        assert!(sort_key("Abba") < sort_key("The Cure"));
    }
}
