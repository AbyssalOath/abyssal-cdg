//! Singers from other software, and copies of our own: reading OpenKJ's
//! regular singers (its JSON export, and the XML older versions wrote), a
//! spreadsheet (CSV), or a backup of ours; and writing a backup, a CSV and
//! a file OpenKJ reads.
//!
//! What's read becomes `people::Person`s, merged into the singers we know
//! (`People::bring_in`), so their names come up when typed and their songs
//! can be sung again in their key, found in the library by artist and
//! title (or the same file, on the same computer).

use super::keyshift::Adjust;
use super::people::{Person, PersonSong};
use super::recap::Recap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The biggest file read, in bytes.
const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// What a file brings in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Incoming {
    /// Where it's from: "OpenKJ", "a spreadsheet", "an Abyssal backup".
    pub from: &'static str,
    pub people: Vec<Person>,
    /// Past nights (only a backup of ours has them).
    pub nights: Vec<Recap>,
}

impl Incoming {
    pub fn songs(&self) -> usize {
        self.people.iter().map(|p| p.songs.len()).sum()
    }
}

/// A backup of ours: the singers we know and the nights kept.
#[derive(Serialize, Deserialize)]
struct Backup {
    /// The format's version (1).
    abyssal_backup: u32,
    /// When it was made, in seconds since 1970.
    #[serde(default)]
    made: u64,
    #[serde(default)]
    people: Vec<Person>,
    #[serde(default)]
    nights: Vec<Recap>,
}

/// Reads a file of singers, whichever of the kinds above it is.
pub fn read(path: &Path) -> Result<Incoming, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("Couldn't read that file: {e}"))?;
    if size.len() > MAX_BYTES {
        return Err("That file is too big to be a list of singers.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read that file: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    let mut inc = parse(text)?;
    if inc.people.is_empty() && inc.nights.is_empty() {
        return Err("No singers found in that file.".into());
    }
    for p in &mut inc.people {
        p.songs.sort_by_key(|s| s.last);
    }
    Ok(inc)
}

/// Reads singers from text (tests).
#[cfg(test)]
pub fn read_str(text: &str) -> Incoming {
    parse(text).expect("readable")
}

fn parse(text: &str) -> Result<Incoming, String> {
    let start = text.trim_start();
    if start.starts_with('[') {
        return openkj_json(start).map(|people| Incoming {
            from: "OpenKJ",
            people,
            nights: Vec::new(),
        });
    }
    if start.starts_with('{') {
        let b: Backup = serde_json::from_str(start)
            .map_err(|_| "That isn't a backup from Abyssal, nor a list of singers it knows.")?;
        return Ok(Incoming {
            from: "an Abyssal backup",
            people: b.people,
            nights: b.nights,
        });
    }
    if start.starts_with('<') {
        return Ok(Incoming {
            from: "OpenKJ",
            people: openkj_xml(start),
            nights: Vec::new(),
        });
    }
    Ok(Incoming {
        from: "a spreadsheet",
        people: csv(text),
        nights: Vec::new(),
    })
}

// ---- OpenKJ ---------------------------------------------------------------------------

/// OpenKJ's export (Regular singers, Export): an array of singers, each
/// with their songs.
#[derive(Serialize, Deserialize)]
struct KjSinger {
    name: String,
    #[serde(default)]
    songs: Vec<KjSong>,
}

#[derive(Serialize, Deserialize)]
struct KjSong {
    #[serde(default)]
    filepath: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    title: String,
    /// The disc ID ("SC8123-05").
    #[serde(default)]
    songid: String,
    #[serde(default)]
    keychange: i64,
    #[serde(default)]
    plays: i64,
    /// Qt's way: "Sat Dec 21 21:34:00 2026".
    #[serde(default)]
    lastplay: String,
}

fn openkj_json(text: &str) -> Result<Vec<Person>, String> {
    let singers: Vec<KjSinger> = serde_json::from_str(text)
        .map_err(|e| format!("That doesn't read as OpenKJ's list of singers: {e}"))?;
    Ok(singers
        .into_iter()
        .map(|s| {
            let songs = s.songs.into_iter().map(|k| {
                let id = (!k.filepath.is_empty()).then(|| PathBuf::from(&k.filepath));
                song(
                    id,
                    &k.artist,
                    &k.title,
                    k.keychange,
                    100,
                    k.plays,
                    qt_time(&k.lastplay),
                )
            });
            person(&s.name, "OpenKJ", songs)
        })
        .filter(|p| !p.name.is_empty())
        .collect())
}

/// OpenKJ's export from before it wrote JSON:
/// `<singer name="..."><song artist="..." title="..." discid="..." key="2"/></singer>`.
fn openkj_xml(text: &str) -> Vec<Person> {
    let mut people: Vec<Person> = Vec::new();
    for (name, attrs) in tags(text) {
        match name.as_str() {
            "singer" => {
                let n = attr(&attrs, "name");
                people.push(person(&n, "OpenKJ", std::iter::empty()));
            }
            "song" => {
                let Some(p) = people.last_mut() else { continue };
                let key = attr(&attrs, "key").trim().parse().unwrap_or(0);
                let s = song(
                    None,
                    &attr(&attrs, "artist"),
                    &attr(&attrs, "title"),
                    key,
                    100,
                    0,
                    0,
                );
                if !s.title.is_empty() {
                    p.songs.push(s);
                }
            }
            _ => {}
        }
    }
    people.retain(|p| !p.name.is_empty());
    people
}

/// The opening tags in some XML: their names and attributes (unescaped).
fn tags(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['/', '?', '!']) {
            continue;
        }
        let tag = tag.trim_end_matches('/');
        let name_end = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let name = tag[..name_end].to_lowercase();
        let mut attrs = Vec::new();
        let mut a = &tag[name_end..];
        while let Some(eq) = a.find('=') {
            let key = a[..eq].trim().to_lowercase();
            let after = a[eq + 1..].trim_start();
            let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                break;
            };
            let Some(close) = after[1..].find(q) else {
                break;
            };
            attrs.push((key, unescape(&after[1..1 + close])));
            a = &after[close + 2..];
        }
        out.push((name, attrs));
    }
    out
}

fn attr(attrs: &[(String, String)], key: &str) -> String {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|&e| e < 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Qt's date and time ("Sat Dec 21 21:34:00 2026"), or an ISO one, in
/// this computer's time, as seconds since 1970 (0: none or unreadable).
fn qt_time(s: &str) -> u64 {
    use chrono::{NaiveDateTime, TimeZone};
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let formats = [
        "%a %b %d %H:%M:%S %Y",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ];
    formats
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(&s, f).ok())
        .and_then(|t| chrono::Local.from_local_datetime(&t).earliest())
        .map_or(0, |t| t.timestamp().max(0) as u64)
}

fn qt_text(at: u64) -> String {
    super::recap::local(at)
        .filter(|_| at > 0)
        .map(|t| t.format("%a %b %-d %H:%M:%S %Y").to_string())
        .unwrap_or_default()
}

// ---- spreadsheets -----------------------------------------------------------------------

/// A spreadsheet's rows: singer, artist, title, and maybe key and tempo.
/// With a first row naming the columns ("Singer", "Artist", "Title",
/// "Key"...) they can be in any order; without, they're taken in that one.
fn csv(text: &str) -> Vec<Person> {
    let first = text.lines().next().unwrap_or("");
    let sep = [',', ';', '\t']
        .into_iter()
        .max_by_key(|c| first.matches(*c).count())
        .unwrap_or(',');
    let rows = csv_rows(text, sep);
    let Some(head) = rows.first() else {
        return Vec::new();
    };
    let find = |names: &[&str]| {
        head.iter().position(|h| {
            let h = h.trim().to_lowercase();
            names.iter().any(|n| h == *n)
        })
    };
    let named = (
        find(&["singer", "name", "singer name", "regular", "regular singer"]),
        find(&["artist", "band"]),
        find(&["title", "song", "song title"]),
    );
    let (cols, body) = match named {
        (Some(n), Some(a), Some(t)) => {
            let key = find(&["key", "keychange", "key change", "keychg", "pitch"]);
            let tempo = find(&["tempo", "speed"]);
            let times = find(&["times", "plays", "times sung"]);
            ((n, a, t, key, tempo, times), &rows[1..])
        }
        _ => ((0, 1, 2, Some(3), Some(4), None), &rows[..]),
    };
    let (n, a, t, key, tempo, times) = cols;
    let cell = |row: &[String], i: Option<usize>| -> String {
        i.and_then(|i| row.get(i))
            .map(|c| c.trim().to_string())
            .unwrap_or_default()
    };
    let mut people: Vec<Person> = Vec::new();
    for row in body {
        let name = cell(row, Some(n));
        let title = cell(row, Some(t));
        if name.is_empty() || title.is_empty() {
            continue;
        }
        let k = cell(row, key).trim_start_matches('+').parse().unwrap_or(0);
        let tp = cell(row, tempo)
            .trim_end_matches('%')
            .parse()
            .unwrap_or(100);
        let times = cell(row, times).parse().unwrap_or(1);
        let s = song(None, &cell(row, Some(a)), &title, k, tp, times, 0);
        let p = match people
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(&name))
        {
            Some(i) => &mut people[i],
            None => {
                people.push(person(&name, "a spreadsheet", std::iter::empty()));
                people.last_mut().expect("just added")
            }
        };
        match p.songs.iter_mut().find(|x| same_song(x, &s)) {
            Some(x) => x.times += s.times,
            None => p.songs.push(s),
        }
    }
    people
}

/// A CSV's rows and cells (quoted cells may have the separator, quotes
/// doubled, and new lines in them).
fn csv_rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                if row.iter().any(|c| !c.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                }
                row.clear();
            }
            c => cell.push(c),
        }
    }
    row.push(cell);
    if row.iter().any(|c| !c.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

// ---- the people and songs read ----------------------------------------------------------

fn person(name: &str, from: &str, songs: impl Iterator<Item = PersonSong>) -> Person {
    let songs: Vec<PersonSong> = songs.filter(|s| !s.title.is_empty()).collect();
    Person {
        name: name.split_whitespace().collect::<Vec<_>>().join(" "),
        nights: 0,
        last: songs.iter().map(|s| s.last).max().unwrap_or(0),
        songs,
        from: Some(from.to_string()),
    }
}

fn song(
    id: Option<PathBuf>,
    artist: &str,
    title: &str,
    key: i64,
    tempo: i64,
    times: i64,
    last: u64,
) -> PersonSong {
    let adjust = Adjust {
        key: key.clamp(-128, 127) as i8,
        tempo: tempo.clamp(0, 255) as u8,
    }
    .clamped();
    PersonSong {
        id,
        number: 0,
        artist: artist.trim().to_string(),
        title: title.trim().to_string(),
        times: times.clamp(0, u32::MAX as i64) as u32,
        last,
        adjust,
    }
}

pub fn same_song(a: &PersonSong, b: &PersonSong) -> bool {
    a.title.to_lowercase() == b.title.to_lowercase()
        && a.artist.to_lowercase() == b.artist.to_lowercase()
}

// ---- writing ------------------------------------------------------------------------------

/// A backup of the singers we know and the nights kept, to bring back on
/// this computer or another one.
pub fn backup(people: &[Person], nights: &[Recap], now: u64) -> String {
    let b = Backup {
        abyssal_backup: 1,
        made: now,
        people: people.to_vec(),
        nights: nights.to_vec(),
    };
    serde_json::to_string_pretty(&b).expect("plain data")
}

/// A spreadsheet: a row for each song each singer has sung.
pub fn to_csv(people: &[Person]) -> String {
    let mut out = String::from("Singer,Artist,Title,Key,Tempo,Times,Last sung\r\n");
    for p in people {
        for s in p.songs.iter().rev() {
            let day = super::recap::local(s.last)
                .filter(|_| s.last > 0)
                .map(|t| t.format("%Y-%m-%d").to_string())
                .unwrap_or_default();
            let key = match s.adjust.key {
                k if k > 0 => format!("+{k}"),
                k => k.to_string(),
            };
            let cells = [
                csv_cell(&p.name),
                csv_cell(&s.artist),
                csv_cell(&s.title),
                key,
                s.adjust.tempo.to_string(),
                s.times.to_string(),
                day,
            ];
            out.push_str(&cells.join(","));
            out.push_str("\r\n");
        }
    }
    out
}

/// A file OpenKJ brings in (its Regular singers, Import).
pub fn to_openkj(people: &[Person]) -> String {
    let singers: Vec<KjSinger> = people
        .iter()
        .map(|p| KjSinger {
            name: p.name.clone(),
            songs: p
                .songs
                .iter()
                .map(|s| KjSong {
                    filepath: s
                        .id
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                    artist: s.artist.clone(),
                    title: s.title.clone(),
                    songid: String::new(),
                    keychange: s.adjust.key as i64,
                    plays: s.times as i64,
                    lastplay: qt_text(s.last),
                })
                .collect(),
        })
        .collect();
    serde_json::to_string_pretty(&singers).expect("plain data")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    fn read_text(name: &str, text: &str) -> Result<Incoming, String> {
        let d = TempDir::new("bring-in");
        let f = d.0.join(name);
        std::fs::write(&f, text).unwrap();
        read(&f)
    }

    #[test]
    fn openkj_singers_come_in_with_their_keys_plays_and_last_time() {
        let json = r#"[
          {"name": "Zoë  Smith", "songs": [
            {"filepath": "/k/Toto - Africa.cdg", "artist": "Toto", "title": "Africa",
             "songid": "SC1-01", "keychange": -2, "plays": 3, "lastplay": "Sat Dec 19 21:34:00 2026"},
            {"filepath": "", "artist": "ABBA", "title": "Waterloo", "songid": "",
             "keychange": 9, "plays": 0, "lastplay": ""}
          ]},
          {"name": "", "songs": []},
          {"name": "Bo"}
        ]"#;
        let inc = read_text("KhRegularSingersExport.json", json).unwrap();
        assert_eq!(inc.from, "OpenKJ");
        assert_eq!(inc.people.len(), 2, "the one with no name left out");
        let z = &inc.people[0];
        assert_eq!(z.name, "Zoë Smith");
        assert_eq!(z.from.as_deref(), Some("OpenKJ"));
        // Oldest first, as ours are.
        let africa = &z.songs[1];
        assert_eq!(
            (africa.artist.as_str(), africa.title.as_str()),
            ("Toto", "Africa")
        );
        assert_eq!(africa.adjust.key, -2);
        assert_eq!(africa.times, 3);
        assert_eq!(
            africa.id.as_deref(),
            Some(Path::new("/k/Toto - Africa.cdg"))
        );
        let day = crate::host::recap::local(africa.last).unwrap();
        assert_eq!(day.format("%Y-%m-%d %H:%M").to_string(), "2026-12-19 21:34");
        assert_eq!(z.last, africa.last);
        // A key further than ours goes: as far as ours does.
        assert_eq!(z.songs[0].adjust.key, crate::host::keyshift::MAX_KEY);
        assert!(z.songs[0].id.is_none());
        assert!(read_text("x.json", "[{\"oops\": 1}]").is_err());
        assert!(read_text("x.json", "[]").is_err(), "no singers");
    }

    #[test]
    fn older_openkj_xml_comes_in_too() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<regulars>
 <singer name="Ann &amp; Bo">
  <song discid="SC1-01" artist="Guns N' Roses" title="Sweet Child O&apos; Mine" key="1"/>
  <song discid="x" artist='Queen' title="Don&#39;t Stop Me Now" key="-1" />
 </singer>
 <singer name="Cy"></singer>
</regulars>"#;
        let inc = read_text("regulars.xml", xml).unwrap();
        assert_eq!(inc.people.len(), 2);
        let ab = &inc.people[0];
        assert_eq!(ab.name, "Ann & Bo");
        let titles: Vec<&str> = ab.songs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Sweet Child O' Mine", "Don't Stop Me Now"]);
        assert_eq!(ab.songs[1].adjust.key, -1);
        assert!(inc.people[1].songs.is_empty());
    }

    #[test]
    fn spreadsheets_come_in_with_or_without_a_heading_row() {
        let named = "Title;Singer;Artist;Key\n\"Africa\";Ann;Toto;+2\nWaterloo;ann;ABBA;\n\"Song, with \"\"quotes\"\"\";Bo;X;-1\nAfrica;Ann;toto;2\n;Cy;Z;0\n";
        let inc = read_text("singers.csv", named).unwrap();
        assert_eq!(inc.from, "a spreadsheet");
        assert_eq!(inc.people.len(), 2, "Cy has no title");
        let ann = &inc.people[0];
        assert_eq!(ann.songs.len(), 2, "Africa twice is one song, sung twice");
        let africa = ann.songs.iter().find(|s| s.title == "Africa").unwrap();
        assert_eq!((africa.times, africa.adjust.key), (2, 2));
        assert_eq!(inc.people[1].songs[0].title, "Song, with \"quotes\"");
        // No heading: singer, artist, title, key.
        let plain = "Ann,Toto,Africa,-3\r\nBo,ABBA,Waterloo\r\n";
        let inc = read_text("s.csv", plain).unwrap();
        assert_eq!(inc.people.len(), 2);
        assert_eq!(inc.people[0].songs[0].adjust.key, -3);
        assert!(read_text("s.csv", "just some words\n").is_err());
    }

    /// What we write reads back: our backup whole, a CSV and an OpenKJ
    /// file with every singer's songs and keys.
    #[test]
    fn what_is_written_reads_back() {
        let mut ann = person(
            "Ann, \"A\"",
            "x",
            [
                song(
                    Some("/k/a.cdg".into()),
                    "Toto",
                    "Africa",
                    2,
                    90,
                    3,
                    1_766_000_000,
                ),
                song(None, "ABBA", "Waterloo", 0, 100, 1, 1_766_100_000),
            ]
            .into_iter(),
        );
        ann.from = None;
        ann.nights = 4;
        let people = vec![ann];
        let night = Recap {
            start: 1_766_000_000,
            end: 1_766_010_000,
            songs: Vec::new(),
        };
        let b = read_text("b.json", &backup(&people, std::slice::from_ref(&night), 5)).unwrap();
        assert_eq!(b.from, "an Abyssal backup");
        assert_eq!(b.people, people);
        assert_eq!(b.nights, [night]);
        let c = read_text("c.csv", &to_csv(&people)).unwrap();
        let k = read_text("k.json", &to_openkj(&people)).unwrap();
        for inc in [&c, &k] {
            let p = &inc.people[0];
            assert_eq!(p.name, "Ann, \"A\"");
            let titles: Vec<&str> = p.songs.iter().map(|s| s.title.as_str()).collect();
            assert_eq!(titles.len(), 2);
            let africa = p.songs.iter().find(|s| s.title == "Africa").unwrap();
            assert_eq!((africa.adjust.key, africa.times), (2, 3));
        }
        assert_eq!(
            c.people[0]
                .songs
                .iter()
                .find(|s| s.title == "Africa")
                .unwrap()
                .adjust
                .tempo,
            90
        );
        let africa = k.people[0]
            .songs
            .iter()
            .find(|s| s.title == "Africa")
            .unwrap();
        assert_eq!(africa.last, 1_766_000_000);
        assert_eq!(africa.id.as_deref(), Some(Path::new("/k/a.cdg")));
    }
}
