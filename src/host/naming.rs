//! Filename -> artist / title / disc ID, for the host library.
//!
//! Real karaoke libraries are messy, so this works in layers:
//! 1. strip noise: `[Karaoke]`, `(Instrumental)`, `[MP3+G]`, leading track
//!    numbers like `03 - ` or `03. `
//! 2. pull out a disc ID prefix (`SC8125-03 - Artist - Title`)
//! 3. split on the separator (` - `, then ` – `, ` _ `, `_-_`)
//! 4. decide the order - [`NameOrder::ArtistTitle`],
//!    [`NameOrder::TitleArtist`], or [`NameOrder::Auto`], which looks at the
//!    whole folder ([`decide_order`]): a side matching the folder's name is
//!    the artist, otherwise the side that repeats more is the artist
//!    (artists repeat across a folder, titles mostly don't)
//!
//! Pure functions only - no file system access - so it can be tested with a
//! big table of real-world-style names.

use serde::{Deserialize, Serialize};

/// How a library folder names its songs. Saved per library root.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NameOrder {
    /// `Artist - Title` - by far the most common.
    #[default]
    ArtistTitle,
    /// `Title - Artist`.
    TitleArtist,
    /// Decide per folder from the folder name and which side repeats.
    Auto,
}

impl NameOrder {
    pub fn label(self) -> &'static str {
        match self {
            NameOrder::ArtistTitle => "Artist - Title",
            NameOrder::TitleArtist => "Title - Artist",
            NameOrder::Auto => "Auto (guess per folder)",
        }
    }
}

/// A filename split into its parts, before the order is decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitName {
    /// Disc ID prefix like `SC8125-03`, if there was one.
    pub disc_id: Option<String>,
    /// The parts between separators, noise removed. Never empty.
    pub parts: Vec<String>,
}

/// The final artist/title for a song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedName {
    pub artist: String,
    pub title: String,
    pub disc_id: Option<String>,
}

/// Bracketed tags that describe the *track type*, not the song - removed
/// wherever they appear. Compared case-insensitively against the text
/// inside `[...]` or `(...)`.
const NOISE_TAGS: &[&str] = &[
    "karaoke",
    "karaoke version",
    "karaoke track",
    "instrumental",
    "instrumental version",
    "with lyrics",
    "lyrics",
    "mp3+g",
    "mp3g",
    "cdg",
    "cd+g",
    "vocal guide",
    "with backing vocals",
    "no lead vocal",
    "minus one",
    "hd",
];

/// Splits a filename stem (no extension) into disc ID + parts.
pub fn split(stem: &str) -> SplitName {
    let cleaned = strip_noise(&stem.replace('_', " ").replace("  ", " "));
    let mut text = cleaned.trim().to_string();
    // Underscores were turned into spaces above, so "_-_" is now " - ".

    let mut disc_id = None;
    if let Some((id, rest)) = take_disc_id(&text) {
        disc_id = Some(id);
        text = rest;
    } else {
        text = strip_track_number(&text);
    }

    let mut parts: Vec<String> = split_on_separator(&text)
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        parts.push(stem.trim().to_string());
    }
    SplitName { disc_id, parts }
}

/// Removes `[Karaoke]`-style tags and trailing dangling separators.
fn strip_noise(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' || c == '(' {
            let close = if c == '[' { ']' } else { ')' };
            if let Some(len) = chars[i + 1..].iter().position(|&x| x == close) {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                let inner_l = inner.trim().to_lowercase();
                if NOISE_TAGS.iter().any(|t| inner_l == *t)
                    || inner_l.ends_with(" karaoke")
                    || inner_l.starts_with("karaoke ")
                {
                    i += len + 2;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    let mut out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // A tag at the end can leave "Artist - Title -" behind.
    while out.ends_with(" -") || out.ends_with('-') {
        out.pop();
        out = out.trim_end().to_string();
    }
    out
}

/// `SC8125-03 - Artist - Title` -> (`SC8125-03`, `Artist - Title`). A disc
/// ID is 2-5 capital letters, digits, a `-`/space separator, digits, then a
/// separator - the common karaoke disc naming (SC, SF, ZM, DK, PHM, SGB...).
fn take_disc_id(s: &str) -> Option<(String, String)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_uppercase() {
        i += 1;
    }
    if !(2..=5).contains(&i) {
        return None;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    // Optional "-03" / " 03" track part.
    if i + 1 < b.len() && (b[i] == b'-' || b[i] == b' ') && b[i + 1].is_ascii_digit() {
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        i = j;
    }
    let id = s[..i].to_string();
    let rest = s[i..].trim_start();
    let rest = rest
        .strip_prefix('-')
        .or_else(|| rest.strip_prefix('–'))
        .or_else(|| rest.strip_prefix('.'))
        .unwrap_or(rest);
    let rest = rest.trim();
    // Only a disc ID if something meaningful follows.
    if rest.is_empty()
        || !split_on_separator(rest)
            .iter()
            .any(|p| !p.trim().is_empty())
    {
        return None;
    }
    if !s[i..].trim_start().starts_with(['-', '–', '.']) {
        return None;
    }
    Some((id, rest.to_string()))
}

/// `03 - Artist - Title` / `03. Artist - Title` -> `Artist - Title`. Only
/// strips 1-3 digits followed by `.` or ` - `, so titles that start with a
/// number ("99 Red Balloons", "1999") survive.
fn strip_track_number(s: &str) -> String {
    let digits = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if !(1..=3).contains(&digits) {
        return s.to_string();
    }
    let rest = &s[digits..];
    for sep in [". ", " - ", " – ", "- "] {
        if let Some(r) = rest.strip_prefix(sep) {
            // Must leave a full "a - b" behind, or the number was the title.
            if split_on_separator(r).len() >= 2 {
                return r.trim().to_string();
            }
        }
    }
    s.to_string()
}

/// Splits on " - " (or an en/em dash with spaces). A hyphen *without*
/// spaces stays part of the word ("Jay-Z", "Re-Animator").
fn split_on_separator(s: &str) -> Vec<String> {
    let normalized = s.replace(" – ", " - ").replace(" — ", " - ");
    normalized.split(" - ").map(|p| p.to_string()).collect()
}

/// Turns a split name into artist/title for a known order. `folder_artist`
/// is used when the filename only has one part (a title alone, inside an
/// artist's folder).
pub fn resolve(split: &SplitName, order: NameOrder, folder_artist: Option<&str>) -> ParsedName {
    let parts = &split.parts;
    let (artist, title) = match parts.len() {
        0 => (String::new(), String::new()),
        1 => (folder_artist.unwrap_or("").to_string(), parts[0].clone()),
        _ => match order {
            NameOrder::TitleArtist => {
                let artist = parts[parts.len() - 1].clone();
                let title = parts[..parts.len() - 1].join(" - ");
                (artist, title)
            }
            // Auto is decided before calling this; treat leftovers as the
            // common order.
            NameOrder::ArtistTitle | NameOrder::Auto => {
                // More than two parts: titles contain " - " more often than
                // artists do, so the first part is the artist.
                (parts[0].clone(), parts[1..].join(" - "))
            }
        },
    };
    ParsedName {
        artist,
        title,
        disc_id: split.disc_id.clone(),
    }
}

/// Decides the order for one folder when its root is set to
/// [`NameOrder::Auto`]. `names` are the folder's split filenames.
///
/// 1. Folder hint: if most two-part names have one side equal to the
///    folder's name, that side is the artist (the "one folder per artist"
///    layout).
/// 2. Frequency: otherwise the side with fewer distinct values (the one that
///    repeats) is the artist - needs at least one repeat to count.
/// 3. No evidence: `fallback`.
pub fn decide_order(folder_name: &str, names: &[SplitName], fallback: NameOrder) -> NameOrder {
    let fallback = if fallback == NameOrder::Auto {
        NameOrder::ArtistTitle
    } else {
        fallback
    };
    let pairs: Vec<(&str, &str)> = names
        .iter()
        .filter(|n| n.parts.len() == 2)
        .map(|n| (n.parts[0].as_str(), n.parts[1].as_str()))
        .collect();
    if pairs.is_empty() {
        return fallback;
    }

    let folder = loose(folder_name);
    if !folder.is_empty() {
        let first = pairs.iter().filter(|(a, _)| loose(a) == folder).count();
        let second = pairs.iter().filter(|(_, b)| loose(b) == folder).count();
        if first > second && first * 2 >= pairs.len() {
            return NameOrder::ArtistTitle;
        }
        if second > first && second * 2 >= pairs.len() {
            return NameOrder::TitleArtist;
        }
    }

    let distinct = |side: &dyn Fn(&(&str, &str)) -> String| {
        let mut v: Vec<String> = pairs.iter().map(side).collect();
        v.sort();
        v.dedup();
        v.len()
    };
    let firsts = distinct(&|p| loose(p.0));
    let seconds = distinct(&|p| loose(p.1));
    if firsts < seconds && firsts < pairs.len() {
        NameOrder::ArtistTitle
    } else if seconds < firsts && seconds < pairs.len() {
        NameOrder::TitleArtist
    } else {
        fallback
    }
}

/// Loose comparison key: lowercase, no leading "The ", letters/digits only.
fn loose(s: &str) -> String {
    let l = s.trim().to_lowercase();
    let l = l.strip_prefix("the ").unwrap_or(&l);
    l.chars().filter(|c| c.is_alphanumeric()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(stem: &str, order: NameOrder) -> (String, String, Option<String>) {
        let p = resolve(&split(stem), order, Some("Folder Artist"));
        (p.artist, p.title, p.disc_id)
    }

    /// The big table: real-world-style names -> (artist, title, disc id).
    #[test]
    fn real_world_names_artist_title() {
        use NameOrder::ArtistTitle as AT;
        let cases: &[(&str, &str, &str, Option<&str>)] = &[
            (
                "Queen - Bohemian Rhapsody",
                "Queen",
                "Bohemian Rhapsody",
                None,
            ),
            ("3 Dog Night - One", "3 Dog Night", "One", None),
            (
                "Jim E. Brown - I'm Eating Crisps in Bed",
                "Jim E. Brown",
                "I'm Eating Crisps in Bed",
                None,
            ),
            ("GWAR - Zombies, March!", "GWAR", "Zombies, March!", None),
            (
                "Escape The Fate - This War Is Ours [The Guillotine II]",
                "Escape The Fate",
                "This War Is Ours [The Guillotine II]",
                None,
            ),
            (
                "SC8125-03 - Queen - Bohemian Rhapsody",
                "Queen",
                "Bohemian Rhapsody",
                Some("SC8125-03"),
            ),
            (
                "SF123-04 - Abba - Waterloo",
                "Abba",
                "Waterloo",
                Some("SF123-04"),
            ),
            (
                "PHM1204-07 - Toto - Africa",
                "Toto",
                "Africa",
                Some("PHM1204-07"),
            ),
            ("ZM1234 - Prince - Kiss", "Prince", "Kiss", Some("ZM1234")),
            ("03 - Toto - Africa", "Toto", "Africa", None),
            ("03. Toto - Africa", "Toto", "Africa", None),
            ("Nena - 99 Red Balloons", "Nena", "99 Red Balloons", None),
            ("Prince - 1999", "Prince", "1999", None),
            ("Toto - Africa [Karaoke]", "Toto", "Africa", None),
            ("Toto - Africa (Karaoke Version)", "Toto", "Africa", None),
            ("Toto - Africa (Instrumental)", "Toto", "Africa", None),
            ("Toto - Africa [MP3+G]", "Toto", "Africa", None),
            ("Toto_-_Africa", "Toto", "Africa", None),
            ("Toto – Africa", "Toto", "Africa", None),
            ("Jay-Z - 99 Problems", "Jay-Z", "99 Problems", None),
            // More than two parts: the first is the artist.
            (
                "Bob Dylan - Like a Rolling Stone - Live",
                "Bob Dylan",
                "Like a Rolling Stone - Live",
                None,
            ),
            ("The Beatles - Hey Jude", "The Beatles", "Hey Jude", None),
            // Cyrillic look-alikes are kept as-is here; search folds them.
            ("moonvampire - suiсidе", "moonvampire", "suiсidе", None),
        ];
        for (stem, artist, title, disc) in cases {
            let got = parse(stem, AT);
            assert_eq!(
                got,
                (
                    artist.to_string(),
                    title.to_string(),
                    disc.map(|d| d.to_string())
                ),
                "{stem}"
            );
        }
    }

    #[test]
    fn title_artist_order() {
        use NameOrder::TitleArtist as TA;
        assert_eq!(
            parse("Bohemian Rhapsody - Queen", TA),
            ("Queen".into(), "Bohemian Rhapsody".into(), None)
        );
        // Extra parts belong to the title; the artist is last.
        assert_eq!(
            parse("Like a Rolling Stone - Live - Bob Dylan", TA),
            (
                "Bob Dylan".into(),
                "Like a Rolling Stone - Live".into(),
                None
            )
        );
        assert_eq!(
            parse("SC8125-03 - Bohemian Rhapsody - Queen", TA),
            (
                "Queen".into(),
                "Bohemian Rhapsody".into(),
                Some("SC8125-03".into())
            )
        );
    }

    #[test]
    fn single_part_names_use_the_folder_as_artist() {
        assert_eq!(
            parse("Napoleon", NameOrder::ArtistTitle),
            ("Folder Artist".into(), "Napoleon".into(), None)
        );
        let p = resolve(&split("Napoleon"), NameOrder::ArtistTitle, None);
        assert_eq!((p.artist.as_str(), p.title.as_str()), ("", "Napoleon"));
    }

    #[test]
    fn names_that_look_like_ids_or_numbers_but_are_not() {
        use NameOrder::ArtistTitle as AT;
        // "U2" is 1 capital + digit: not a disc ID.
        assert_eq!(parse("U2 - One", AT), ("U2".into(), "One".into(), None));
        // All-caps artist with digits but no separator after: not an ID.
        assert_eq!(parse("AC DC - Thunderstruck", AT).0, "AC DC");
        assert_eq!(parse("ABBA - SOS", AT), ("ABBA".into(), "SOS".into(), None));
        // A 4-digit leading number is a title/artist, not a track number.
        assert_eq!(
            parse("1975 - Chocolate", AT),
            ("1975".into(), "Chocolate".into(), None)
        );
        // "Blink-182" keeps its hyphen.
        assert_eq!(parse("Blink-182 - All the Small Things", AT).0, "Blink-182");
    }

    #[test]
    fn noise_only_in_brackets_is_removed() {
        use NameOrder::ArtistTitle as AT;
        // A real bracketed part of the title stays.
        assert_eq!(
            parse("Prince - Purple Rain (Live)", AT).1,
            "Purple Rain (Live)"
        );
        assert_eq!(parse("Toto - Africa (Lyrics) [HD]", AT).1, "Africa");
    }

    fn splits(names: &[&str]) -> Vec<SplitName> {
        names.iter().map(|n| split(n)).collect()
    }

    #[test]
    fn auto_uses_the_folder_name() {
        let names = splits(&[
            "Queen - One Vision",
            "Queen - Radio Ga Ga",
            "Queen - Innuendo",
        ]);
        assert_eq!(
            decide_order("Queen", &names, NameOrder::Auto),
            NameOrder::ArtistTitle
        );
        let names = splits(&["One Vision - Queen", "Radio Ga Ga - Queen"]);
        assert_eq!(
            decide_order("Queen", &names, NameOrder::Auto),
            NameOrder::TitleArtist
        );
        // "The" and punctuation don't matter.
        let names = splits(&["Beatles - Help", "Hey Jude - The Beatles"]);
        assert_eq!(
            decide_order("The Beatles", &names, NameOrder::Auto),
            NameOrder::ArtistTitle
        );
    }

    #[test]
    fn auto_falls_back_to_which_side_repeats() {
        // Mixed folder, artist first: the left side repeats.
        let names = splits(&[
            "Toto - Africa",
            "Toto - Rosanna",
            "Abba - Waterloo",
            "Abba - SOS",
        ]);
        assert_eq!(
            decide_order("Misc", &names, NameOrder::Auto),
            NameOrder::ArtistTitle
        );
        // Title first: the right side repeats.
        let names = splits(&[
            "Africa - Toto",
            "Rosanna - Toto",
            "Waterloo - Abba",
            "SOS - Abba",
        ]);
        assert_eq!(
            decide_order("Misc", &names, NameOrder::Auto),
            NameOrder::TitleArtist
        );
    }

    #[test]
    fn auto_without_evidence_uses_the_fallback() {
        let names = splits(&["Toto - Africa", "Abba - Waterloo"]);
        assert_eq!(
            decide_order("Misc", &names, NameOrder::TitleArtist),
            NameOrder::TitleArtist
        );
        assert_eq!(
            decide_order("Misc", &names, NameOrder::Auto),
            NameOrder::ArtistTitle
        );
        assert_eq!(
            decide_order("Misc", &[], NameOrder::Auto),
            NameOrder::ArtistTitle
        );
    }
}
