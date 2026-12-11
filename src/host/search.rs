//! Library search: a normalized search key per song, and query matching.
//!
//! Normalization makes typing forgiving: case, accents (`Beyoncé` =
//! `beyonce`), `&` = `and`, `feat.`/`ft.`/`featuring`, punctuation, and
//! Cyrillic/Greek letters that look like Latin ones (some files use them on
//! purpose - "suiсidе" with a Cyrillic `с` and `е` - so typing "suicide"
//! must still find it).

use unicode_normalization::UnicodeNormalization;

/// Cyrillic and Greek letters that look like Latin letters, folded to the
/// Latin letter when building search keys (after lowercasing).
const LOOKALIKES: &[(char, char)] = &[
    // Cyrillic
    ('а', 'a'),
    ('в', 'b'),
    ('с', 'c'),
    ('е', 'e'),
    ('ё', 'e'),
    ('һ', 'h'),
    ('і', 'i'),
    ('ї', 'i'),
    ('ј', 'j'),
    ('к', 'k'),
    ('м', 'm'),
    ('н', 'h'),
    ('о', 'o'),
    ('р', 'p'),
    ('ѕ', 's'),
    ('т', 't'),
    ('у', 'y'),
    ('х', 'x'),
    ('ԁ', 'd'),
    ('ԛ', 'q'),
    ('ԝ', 'w'),
    // Greek
    ('α', 'a'),
    ('β', 'b'),
    ('ε', 'e'),
    ('ι', 'i'),
    ('κ', 'k'),
    ('ν', 'v'),
    ('ο', 'o'),
    ('ρ', 'p'),
    ('τ', 't'),
    ('υ', 'u'),
    ('χ', 'x'),
];

/// Normalizes text for searching: lowercase, accents removed, look-alike
/// letters folded, `&` -> `and`, `ft`/`feat`/`featuring` -> `feat`,
/// everything else that isn't a letter or digit becomes a space, and runs of
/// spaces collapse. Apostrophes are dropped rather than spaced
/// (`don't` -> `dont`).
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.nfkd() {
        if unicode_normalization::char::is_combining_mark(c) {
            continue;
        }
        for c in c.to_lowercase() {
            let c = LOOKALIKES
                .iter()
                .find(|(from, _)| *from == c)
                .map(|(_, to)| *to)
                .unwrap_or(c);
            match c {
                '&' => out.push_str(" and "),
                '\'' | '’' | '`' => {}
                c if c.is_alphanumeric() => out.push(c),
                _ => out.push(' '),
            }
        }
    }
    out.split_whitespace()
        .map(|w| match w {
            "ft" | "featuring" => "feat",
            w => w,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Builds the search key for a song: artist, title and disc ID. The song
/// number isn't in it - [`Query::score`] matches numbers exactly instead, so
/// typing "4" doesn't match every song numbered 14, 40, 41...
pub fn song_key(artist: &str, title: &str, disc_id: Option<&str>) -> String {
    let mut key = normalize(artist);
    key.push(' ');
    key.push_str(&normalize(title));
    if let Some(d) = disc_id {
        key.push(' ');
        key.push_str(&normalize(d));
        // Also without the separator, so "sc812503" finds "SC8125-03".
        key.push(' ');
        key.push_str(&normalize(d).replace(' ', ""));
    }
    key
}

/// A parsed search query.
#[derive(Clone, Debug, Default)]
pub struct Query {
    words: Vec<String>,
    /// The query was just a song number (`123` or `#123`): match it exactly.
    number: Option<u32>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let t = text.trim();
        let number = t.strip_prefix('#').unwrap_or(t).parse::<u32>().ok();
        Query {
            words: normalize(t)
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(String::from)
                .collect(),
            number,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.number.is_none()
    }

    /// How well `key` matches, or `None` for no match. Lower is better:
    /// 0 = the song number itself, 1 = every word starts a word in the key,
    /// 2 = every word appears somewhere.
    pub fn score(&self, key: &str, number: u32) -> Option<u8> {
        if self.number == Some(number) {
            return Some(0);
        }
        if self.words.is_empty() {
            return None;
        }
        let mut all_prefix = true;
        for w in &self.words {
            if !key.contains(w.as_str()) {
                return None;
            }
            let starts_a_word = key.split(' ').any(|kw| kw.starts_with(w.as_str()));
            all_prefix &= starts_a_word;
        }
        Some(if all_prefix { 1 } else { 2 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_folds_case_accents_and_symbols() {
        assert_eq!(normalize("Beyoncé"), "beyonce");
        assert_eq!(normalize("Simon & Garfunkel"), "simon and garfunkel");
        assert_eq!(normalize("Zombies, March!"), "zombies march");
        assert_eq!(normalize("Don't Stop Me Now"), "dont stop me now");
        assert_eq!(normalize("Don’t"), "dont");
        assert_eq!(normalize("Mötley Crüe"), "motley crue");
        assert_eq!(normalize("Artist ft. Other"), "artist feat other");
        assert_eq!(normalize("Artist featuring Other"), "artist feat other");
        assert_eq!(normalize("  lots   of   space "), "lots of space");
    }

    #[test]
    fn normalize_folds_cyrillic_lookalikes() {
        // "suiсidе" with Cyrillic с (U+0441) and е (U+0435).
        let tricky = "sui\u{0441}id\u{0435}";
        assert_ne!(tricky, "suicide");
        assert_eq!(normalize(tricky), "suicide");
        let q = Query::new("suicide");
        assert!(q.score(&song_key("moonvampire", tricky, None), 7).is_some());
    }

    #[test]
    fn query_matching_and_ranking() {
        let key = song_key("Queen", "Bohemian Rhapsody", None);
        assert_eq!(Query::new("queen bohem").score(&key, 42), Some(1));
        assert_eq!(Query::new("rhap").score(&key, 42), Some(1));
        assert_eq!(Query::new("hemian").score(&key, 42), Some(2));
        assert_eq!(Query::new("queen abba").score(&key, 42), None);
        assert_eq!(Query::new("42").score(&key, 42), Some(0));
        assert_eq!(Query::new("#42").score(&key, 42), Some(0));
        // A number that isn't this song's can still match text ("1999").
        let k2 = song_key("Prince", "1999", None);
        assert_eq!(Query::new("1999").score(&k2, 5), Some(1));
        assert!(Query::new("   ").is_empty());
        // A bare digit doesn't match songs just because of their number.
        assert_eq!(Query::new("4").score(&key, 42), None);
    }

    #[test]
    fn disc_ids_match_with_or_without_separator() {
        let key = song_key("Queen", "Bohemian Rhapsody", Some("SC8125-03"));
        assert!(Query::new("SC8125-03").score(&key, 1).is_some());
        assert!(Query::new("sc812503").score(&key, 1).is_some());
        assert!(Query::new("sc8125").score(&key, 1).is_some());
    }
}
