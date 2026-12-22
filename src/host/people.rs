//! Singers remembered between nights: who has sung here, how often, and
//! which songs in which key.
//!
//! Singers get a new ID every night, so people are told apart by name
//! (capitals don't matter). Tonight's songs are worked out from the show
//! (`rotation.rs`) and only written to `host-people.json` when "New night"
//! clears it. The first time, the file is filled from the recaps kept so
//! far (`recap.rs`).

use super::keyshift::Adjust;
use super::recap::{self, Recap, RecapSong};
use super::rotation::{SingerId, SongRef};
use super::worker::{LibraryIndex, Song};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const PEOPLE_FILENAME: &str = "host-people.json";
/// The ones not seen for longest go first.
const MAX_PEOPLE: usize = 1000;
const MAX_SONGS: usize = 200;
/// How many names are suggested at a time.
const MAX_SUGGESTED: usize = 5;

/// Someone who has sung here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// As it was last written.
    pub name: String,
    #[serde(default)]
    pub nights: u32,
    /// When they last sang, in seconds since 1970.
    #[serde(default)]
    pub last: u64,
    #[serde(default)]
    pub songs: Vec<PersonSong>,
    /// Brought in from other software or a spreadsheet ("OpenKJ"), until
    /// they sing here. Added in 0.5.7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// A song they've sung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonSong {
    /// The library's id for it (not known from recaps before 0.5.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<PathBuf>,
    pub number: u32,
    pub artist: String,
    pub title: String,
    #[serde(default)]
    pub times: u32,
    #[serde(default)]
    pub last: u64,
    /// The key and tempo they last sang it in.
    #[serde(default, skip_serializing_if = "Adjust::is_none")]
    pub adjust: Adjust,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct PeopleFile {
    /// The host doesn't want singers remembered.
    #[serde(default)]
    off: bool,
    #[serde(default)]
    people: Vec<Person>,
    /// This many songs at the start of the show's history don't count
    /// (everyone was forgotten, or remembering was off).
    #[serde(default)]
    skip: usize,
    /// The same for one singer who was forgotten during the night. By ID:
    /// the name is what was to be forgotten.
    #[serde(default)]
    forgotten: Vec<(SingerId, usize)>,
}

impl PeopleFile {
    /// Counts the show's own nights in.
    fn add_show(&self, people: &mut Vec<Person>, show: &[Recap]) {
        add(people, show, |i, id| {
            i < self.skip || self.forgotten.iter().any(|&(f, n)| f == id && i < n)
        });
    }
}

#[derive(Debug, Default)]
pub struct People {
    file: PeopleFile,
    dirty: bool,
    /// Goes up with every change.
    changes: u64,
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Adds what was sung on `nights` (oldest first). `skip`: don't count this
/// song (its place among all of them) for this singer.
fn add(people: &mut Vec<Person>, nights: &[Recap], skip: impl Fn(usize, SingerId) -> bool) {
    let mut i = 0;
    for night in nights {
        for s in &night.songs {
            for w in &s.who {
                if s.sung() && !skip(i, w.id) {
                    add_song(people, &w.name, s, s.at.max(night.start));
                }
            }
            i += 1;
        }
    }
}

fn add_song(people: &mut Vec<Person>, name: &str, s: &RecapSong, at: u64) {
    let p = match people.iter().position(|p| same_name(&p.name, name)) {
        Some(i) => &mut people[i],
        None => {
            people.push(Person::default());
            people.last_mut().expect("just added")
        }
    };
    p.name = name.to_string();
    p.from = None;
    if p.nights == 0 || at >= p.last.saturating_add(recap::GAP) {
        p.nights += 1;
    }
    p.last = p.last.max(at);
    let known = p
        .songs
        .iter()
        .position(|x| same_name(&x.title, &s.title) && same_name(&x.artist, &s.artist));
    let times = known.map_or(0, |i| p.songs.remove(i).times);
    // The latest at the end.
    p.songs.push(PersonSong {
        id: s.id.clone(),
        number: s.number,
        artist: s.artist.clone(),
        title: s.title.clone(),
        times: times + 1,
        last: at,
        adjust: s.adjust,
    });
    if p.songs.len() > MAX_SONGS {
        p.songs.remove(0);
    }
}

impl People {
    /// `sung`: how many songs the saved show's history has.
    pub fn load(dir: Option<&Path>, sung: usize) -> People {
        let Some(dir) = dir else {
            return People::default();
        };
        match std::fs::read_to_string(dir.join(PEOPLE_FILENAME)) {
            Ok(t) => {
                let mut file: PeopleFile = serde_json::from_str(&t).unwrap_or_default();
                // The show was lost, or came back from its backup.
                file.skip = file.skip.min(sung);
                for f in &mut file.forgotten {
                    f.1 = f.1.min(sung);
                }
                People {
                    file,
                    ..Default::default()
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut nights: Vec<Recap> = recap::kept(dir).into_iter().map(|(_, r)| r).collect();
                nights.reverse();
                let mut file = PeopleFile::default();
                add(&mut file.people, &nights, |_, _| false);
                People {
                    file,
                    dirty: true,
                    changes: 0,
                }
            }
            Err(_) => People::default(),
        }
    }

    fn changed(&mut self) {
        self.dirty = true;
        self.changes += 1;
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    pub fn is_on(&self) -> bool {
        !self.file.off
    }

    /// Starts or stops remembering. Who's known by then stays known.
    pub fn set_on(&mut self, on: bool, show: &[Recap]) {
        if on == self.is_on() {
            return;
        }
        if !on {
            self.take_in(show);
        }
        self.file.off = !on;
        self.file.skip = show.iter().map(|n| n.songs.len()).sum();
        self.file.forgotten.clear();
        self.changed();
    }

    fn take_in(&mut self, show: &[Recap]) {
        if self.is_on() {
            let mut people = std::mem::take(&mut self.file.people);
            self.file.add_show(&mut people, show);
            people.sort_by_key(|p| std::cmp::Reverse(p.last));
            people.truncate(MAX_PEOPLE);
            self.file.people = people;
        }
    }

    /// The show's history is about to be cleared: remembers who sang.
    pub fn new_night(&mut self, show: &[Recap]) {
        self.take_in(show);
        self.file.skip = 0;
        self.file.forgotten.clear();
        self.changed();
    }

    /// Someone is called something else from now on, unless that's already
    /// someone's name.
    pub fn rename(&mut self, from: &str, to: &str) {
        if self.file.people.iter().any(|p| same_name(&p.name, to)) {
            return;
        }
        let mut people = self.file.people.iter_mut();
        if let Some(p) = people.find(|p| same_name(&p.name, from)) {
            p.name = to.to_string();
            self.changed();
        }
    }

    /// Adds singers from elsewhere (`bring_in.rs`): new ones as they are,
    /// and the songs of someone already known added to theirs (a song they
    /// both have keeps the higher count and the later date, and the key
    /// known here). Returns how many were new and how many known.
    pub fn bring_in(&mut self, incoming: Vec<Person>) -> (usize, usize) {
        let (mut new, mut known) = (0, 0);
        for inc in incoming {
            match self
                .file
                .people
                .iter_mut()
                .find(|p| same_name(&p.name, &inc.name))
            {
                Some(p) => {
                    known += 1;
                    for s in inc.songs {
                        match p
                            .songs
                            .iter_mut()
                            .find(|x| super::bring_in::same_song(x, &s))
                        {
                            Some(x) => {
                                x.times = x.times.max(s.times);
                                x.last = x.last.max(s.last);
                                if x.adjust.is_none() {
                                    x.adjust = s.adjust;
                                }
                                if x.id.is_none() {
                                    x.id = s.id;
                                }
                            }
                            None => p.songs.push(s),
                        }
                    }
                    p.songs.sort_by_key(|s| s.last);
                    let extra = p.songs.len().saturating_sub(MAX_SONGS);
                    p.songs.drain(..extra);
                    p.last = p.last.max(inc.last);
                }
                None => {
                    new += 1;
                    let mut p = inc;
                    let extra = p.songs.len().saturating_sub(MAX_SONGS);
                    p.songs.drain(..extra);
                    self.file.people.push(p);
                }
            }
        }
        self.file.people.sort_by_key(|p| std::cmp::Reverse(p.last));
        self.file.people.truncate(MAX_PEOPLE);
        self.changed();
        (new, known)
    }

    /// Everyone known, the show's songs included, the latest here first.
    pub fn list(&self, show: &[Recap]) -> Vec<Person> {
        let mut people = self.file.people.clone();
        if self.is_on() {
            self.file.add_show(&mut people, show);
        }
        people.sort_by_key(|p| std::cmp::Reverse(p.last));
        people
    }

    /// Forgets one person, with what they've sung tonight so far.
    pub fn forget(&mut self, name: &str, show: &[Recap]) {
        self.file.people.retain(|p| !same_name(&p.name, name));
        let songs = || show.iter().flat_map(|n| &n.songs);
        let ids: HashSet<SingerId> = songs()
            .flat_map(|s| &s.who)
            .filter(|w| same_name(&w.name, name))
            .map(|w| w.id)
            .collect();
        let sung = songs().count();
        self.file.forgotten.retain(|(id, _)| !ids.contains(id));
        self.file.forgotten.extend(ids.iter().map(|&id| (id, sung)));
        self.changed();
    }

    pub fn forget_all(&mut self, show: &[Recap]) {
        self.file.people.clear();
        self.file.skip = show.iter().map(|n| n.songs.len()).sum();
        self.file.forgotten.clear();
        self.changed();
    }

    /// Writes the file if something changed. It's tried once a change: the
    /// host is told, and the next change tries again.
    pub fn save(&mut self, dir: Option<&Path>) -> std::io::Result<()> {
        if !std::mem::take(&mut self.dirty) {
            return Ok(());
        }
        let Some(dir) = dir else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{PEOPLE_FILENAME}.tmp"));
        let json = serde_json::to_vec_pretty(&self.file).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, dir.join(PEOPLE_FILENAME))
    }
}

/// A song someone sang before, as it's offered again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Again {
    /// "Title - Artist".
    pub label: String,
    pub times: u32,
    pub adjust: Adjust,
    /// The song in the library now, if it's still there.
    pub song: Option<SongRef>,
    /// Its number on guests' phones, which list one copy of each song.
    pub listed: u32,
}

/// The library's songs by file, and by artist and title. Made once for each
/// library: it goes through every song.
#[derive(Default)]
pub struct Finder {
    by_id: HashMap<PathBuf, usize>,
    by_name: HashMap<(String, String), Vec<usize>>,
}

fn song_name(artist: &str, title: &str) -> (String, String) {
    (artist.to_lowercase(), title.to_lowercase())
}

impl Finder {
    pub fn new(index: &LibraryIndex) -> Finder {
        let mut f = Finder::default();
        for (i, s) in index.songs.iter().enumerate() {
            f.by_id.insert(s.id.clone(), i);
            let same = f.by_name.entry(song_name(&s.artist, &s.title));
            same.or_default().push(i);
        }
        f
    }
}

/// Someone's songs, the latest first, found in the library `finder` was made
/// for: the same file, or else the same artist and title (it was moved, or
/// it's from a recap that doesn't say which file).
pub fn again(p: &Person, finder: &Finder, index: &LibraryIndex) -> Vec<Again> {
    let song = |i: &usize| index.songs.get(*i);
    p.songs
        .iter()
        .rev()
        .map(|s| {
            let same_file = s.id.as_deref().and_then(|id| finder.by_id.get(id));
            let found = same_file.and_then(song).or_else(|| {
                let same = finder.by_name.get(&song_name(&s.artist, &s.title))?;
                let same: Vec<&Song> = same.iter().filter_map(song).collect();
                // Of several copies: the one they sang, or the main one.
                same.iter()
                    .find(|x| x.number == s.number)
                    .or_else(|| same.iter().find(|x| x.copy_of.is_none()))
                    .or(same.first())
                    .copied()
            });
            Again {
                label: format!("{} - {}", s.title, s.artist),
                times: s.times,
                adjust: s.adjust,
                song: found.map(super::night::song_ref),
                listed: found.map_or(0, |x| x.copy_of.unwrap_or(x.number)),
            }
        })
        .collect()
}

/// Deletes the file (part of "remove Host data").
pub fn remove(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(PEOPLE_FILENAME));
    let _ = std::fs::remove_file(dir.join(format!("{PEOPLE_FILENAME}.tmp")));
}

/// A name to suggest, and what to say about them ("here tonight").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub hint: String,
}

/// The known names `typed` could be the start of: that very name, then
/// names starting with it, then ones with a later word that does. Each name
/// once, in the order given.
pub fn suggest(typed: &str, known: &[Known]) -> Vec<Known> {
    let typed = super::protocol::clean_name(typed).to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut found: Vec<(u8, &Known)> = known
        .iter()
        .filter_map(|k| {
            let name = k.name.to_lowercase();
            let rank = if name == typed {
                0
            } else if name.starts_with(&typed) {
                1
            } else if name.contains(&format!(" {typed}")) {
                2
            } else {
                return None;
            };
            seen.insert(name).then_some((rank, k))
        })
        .collect();
    found.sort_by_key(|f| f.0);
    found.truncate(MAX_SUGGESTED);
    found.into_iter().map(|(_, k)| k.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use crate::host::recap::tests::NINE_PM;
    use crate::host::rotation::Who;

    const DAY: u64 = 86400;

    /// Singers from elsewhere: new ones added, and a known one's songs
    /// added to theirs, keeping the key and count known here.
    #[test]
    fn singers_brought_in_join_those_known() {
        let song = |title: &str, key: i8, times: u32, last: u64| PersonSong {
            id: None,
            number: 0,
            artist: "X".into(),
            title: title.into(),
            times,
            last,
            adjust: Adjust { key, tempo: 100 },
        };
        let mut p = People::default();
        p.file.people.push(Person {
            name: "Ann".into(),
            nights: 3,
            last: NINE_PM,
            songs: vec![song("One", 2, 5, NINE_PM)],
            from: None,
        });
        let incoming = vec![
            Person {
                name: "ann".into(),
                last: NINE_PM + DAY,
                songs: vec![
                    song("one", -1, 2, NINE_PM - DAY),
                    song("Two", 1, 1, NINE_PM + DAY),
                ],
                from: Some("OpenKJ".into()),
                ..Default::default()
            },
            Person {
                name: "Bo".into(),
                songs: vec![song("Three", 0, 1, 0)],
                from: Some("OpenKJ".into()),
                ..Default::default()
            },
        ];
        let before = p.changes();
        assert_eq!(p.bring_in(incoming), (1, 1));
        assert!(p.changes() > before && p.dirty);
        let list = p.list(&[]);
        let ann = list.iter().find(|x| x.name == "Ann").unwrap();
        assert_eq!((ann.nights, ann.from.as_deref()), (3, None), "still ours");
        assert_eq!(ann.last, NINE_PM + DAY);
        let titles: Vec<&str> = ann.songs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["One", "Two"], "the latest last");
        assert_eq!((ann.songs[0].adjust.key, ann.songs[0].times), (2, 5));
        let bo = list.iter().find(|x| x.name == "Bo").unwrap();
        assert_eq!((bo.nights, bo.from.as_deref()), (0, Some("OpenKJ")));
        // Once they sing here, they're ours.
        let mut people = list.clone();
        let night = crate::host::recap::Recap {
            start: NINE_PM + 2 * DAY,
            end: NINE_PM + 2 * DAY + 3600,
            songs: vec![crate::host::recap::RecapSong {
                at: NINE_PM + 2 * DAY,
                secs: 200,
                who: vec![Who {
                    id: 1,
                    name: "Bo".into(),
                }],
                artist: "X".into(),
                title: "Three".into(),
                number: 1,
                completed: true,
                cheers: [0; 5],
                waited: None,
                id: None,
                adjust: Adjust::default(),
            }],
        };
        add(&mut people, &[night], |_, _| false);
        let bo = people.iter().find(|x| x.name == "Bo").unwrap();
        assert_eq!((bo.nights, bo.from.as_deref()), (1, None));
    }

    fn sang(who: &[(SingerId, &str)], title: &str, at: u64) -> RecapSong {
        RecapSong {
            at,
            secs: 200,
            who: who
                .iter()
                .map(|&(id, name)| Who {
                    id,
                    name: name.into(),
                })
                .collect(),
            artist: "Artist".into(),
            title: title.into(),
            number: 1,
            completed: true,
            cheers: [0; 5],
            waited: None,
            id: None,
            adjust: Adjust::default(),
        }
    }

    fn night(songs: Vec<RecapSong>) -> Recap {
        Recap {
            start: songs[0].at,
            end: songs[songs.len() - 1].at + 200,
            songs,
        }
    }

    fn names(people: &[Person]) -> Vec<&str> {
        people.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn people_are_the_same_by_name_from_night_to_night() {
        let mut p = People::default();
        let mut first = sang(&[(1, "Ann"), (2, "Bo")], "Islands", NINE_PM);
        first.adjust = Adjust { key: 2, tempo: 100 };
        let mut false_start = sang(&[(3, "Cy")], "Oops", NINE_PM + 400);
        (false_start.completed, false_start.secs) = (false, 5);
        p.new_night(&[night(vec![
            first,
            sang(&[(1, "Ann")], "Africa", NINE_PM + 300),
            false_start,
        ])]);
        let week = NINE_PM + 7 * DAY;
        let mut again = sang(&[(9, "ann")], "islands", week);
        again.adjust = Adjust { key: 3, tempo: 90 };
        let tonight = [night(vec![again])];
        let all = p.list(&tonight);
        assert_eq!(names(&all), ["ann", "Bo"], "a false start isn't singing");
        assert_eq!((all[0].nights, all[0].last), (2, week));
        let songs: Vec<_> = all[0]
            .songs
            .iter()
            .map(|s| (s.title.as_str(), s.times, s.adjust.key))
            .collect();
        assert_eq!(songs, [("Africa", 1, 0), ("islands", 2, 3)]);
        // Under another name, but not over somebody else's.
        p.rename("Ann", "bo");
        assert_eq!(names(&p.list(&[])), ["Ann", "Bo"]);
        // Only looked at: tonight isn't counted twice when it ends.
        p.new_night(&tonight);
        assert_eq!(p.list(&[]), all);
        p.rename("ANN", "Annie");
        assert_eq!(p.list(&[])[0].name, "Annie");
    }

    #[test]
    fn someone_forgotten_stays_forgotten_that_night() {
        let mut p = People::default();
        p.new_night(&[night(vec![sang(&[(1, "Ann"), (2, "Bo")], "A", NINE_PM)])]);
        let t = NINE_PM + DAY;
        let mut tonight = vec![
            sang(&[(3, "Ann")], "B", t),
            sang(&[(4, "Bo")], "C", t + 300),
        ];
        p.forget("ANN", &[night(tonight.clone())]);
        assert_eq!(names(&p.list(&[night(tonight.clone())])), ["Bo"]);
        // Singing again after that is new.
        tonight.push(sang(&[(3, "Ann")], "D", t + 600));
        let show = [night(tonight)];
        let all = p.list(&show);
        assert_eq!(names(&all), ["Ann", "Bo"]);
        assert_eq!((all[0].nights, all[0].songs.len()), (1, 1));
        p.forget_all(&show);
        assert!(p.list(&show).is_empty());
        p.new_night(&show);
        assert!(p.list(&[]).is_empty());
    }

    #[test]
    fn nobody_new_is_remembered_while_its_off() {
        let mut p = People::default();
        let one = vec![sang(&[(1, "Ann")], "A", NINE_PM)];
        p.set_on(false, &[night(one.clone())]);
        let mut two = one;
        two.push(sang(&[(2, "Bo")], "B", NINE_PM + 300));
        assert_eq!(names(&p.list(&[night(two.clone())])), ["Ann"]);
        p.set_on(true, &[night(two.clone())]);
        two.push(sang(&[(1, "Ann")], "C", NINE_PM + 600));
        p.new_night(&[night(two)]);
        let all = p.list(&[]);
        assert_eq!(names(&all), ["Ann"]);
        assert_eq!((all[0].nights, all[0].songs.len()), (1, 2), "one night");
    }

    #[test]
    fn starts_from_the_recaps_kept_and_is_saved() {
        let d = TempDir::new("people");
        for (i, name) in ["Ann", "ANN", "Bo"].into_iter().enumerate() {
            let at = NINE_PM + i as u64 * DAY;
            recap::keep(
                &d.0,
                &night(vec![sang(&[(i as u32 + 1, name)], "A", at)]),
                0,
            )
            .unwrap();
        }
        let mut p = People::load(Some(&d.0), 0);
        let all = p.list(&[]);
        assert_eq!(names(&all), ["Bo", "ANN"]);
        assert_eq!((all[1].nights, all[1].songs[0].times), (2, 2));
        // Forgotten people don't come back from the recaps.
        p.forget("Ann", &[]);
        p.save(Some(&d.0)).unwrap();
        let mut back = People::load(Some(&d.0), 0);
        assert_eq!(names(&back.list(&[])), ["Bo"]);
        back.forget_all(&[]);
        back.save(Some(&d.0)).unwrap();
        assert!(People::load(Some(&d.0), 0).list(&[]).is_empty());
        // A lost show: its next songs count.
        let t = NINE_PM + 9 * DAY;
        let show = [night(vec![sang(&[(7, "Cy")], "A", t)])];
        back.forget_all(&show);
        back.save(Some(&d.0)).unwrap();
        assert!(People::load(Some(&d.0), 1).list(&show).is_empty());
        assert_eq!(names(&People::load(Some(&d.0), 0).list(&show)), ["Cy"]);
        remove(&d.0);
        assert!(!d.0.join(PEOPLE_FILENAME).exists());
    }

    #[test]
    fn finds_the_songs_again_in_the_library() {
        let index = crate::host::night::tests::index_with(&[
            ("Other", "Song", Path::new("/a")),
            ("artist", "MOVED", Path::new("/new")),
            ("Artist", "Moved", Path::new("/copy")),
            ("Fixed", "Name", Path::new("/same")),
        ]);
        let song = |id: Option<&str>, number, title: &str| PersonSong {
            id: id.map(PathBuf::from),
            number,
            artist: "Artist".into(),
            title: title.into(),
            times: 1,
            last: 0,
            adjust: Adjust::default(),
        };
        let p = Person {
            songs: vec![
                song(Some("/gone"), 9, "Gone"),
                song(Some("/same"), 9, "Old name"),
                song(Some("/old"), 9, "Moved"),
                song(None, 3, "Moved"),
            ],
            ..Default::default()
        };
        let found: Vec<Option<u32>> = again(&p, &Finder::new(&index), &index)
            .into_iter()
            .map(|a| a.song.map(|s| s.number))
            .collect();
        assert_eq!(found, [Some(3), Some(2), Some(4), None]);
    }

    #[test]
    fn suggests_names_that_start_like_that() {
        let known: Vec<Known> = ["Mary Ann", "Annie", "Joanna", "ann", "ANNIE", "Bo"]
            .iter()
            .map(|n| Known {
                name: n.to_string(),
                hint: String::new(),
            })
            .collect();
        let got =
            |t: &str| -> Vec<String> { suggest(t, &known).into_iter().map(|k| k.name).collect() };
        assert_eq!(got(" An"), ["Annie", "ann", "Mary Ann"]);
        assert_eq!(got("ANN"), ["ann", "Annie", "Mary Ann"]);
        assert!(got("  ").is_empty() && got("x").is_empty());
    }
}
