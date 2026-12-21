//! Popular here: how often each song in the library has been sung, over
//! all the nights kept (`recap.rs`) and tonight.
//!
//! It's only counting, so nothing new is saved, and forgetting a singer
//! doesn't change it. Deleting a night's recap does.

use super::recap::Recap;
use super::worker::LibraryIndex;
use std::collections::HashMap;

/// How often one song was sung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Count {
    pub times: u32,
    /// On how many nights.
    pub nights: u32,
    /// How many of the times were tonight.
    pub tonight: u32,
}

impl Count {
    pub fn text(&self) -> String {
        let times = |n: u32| match n {
            1 => "once".to_string(),
            2 => "twice".to_string(),
            n => format!("{n} times"),
        };
        let mut text = format!("Sung {} here", times(self.times));
        if self.nights > 1 {
            text.push_str(&format!(", on {} nights", self.nights));
        }
        if self.tonight == self.times {
            text.push_str(", tonight");
        } else if self.tonight > 0 {
            text.push_str(&format!(", {} of them tonight", self.tonight));
        }
        text
    }
}

/// The library's songs, counted.
#[derive(Debug, Default)]
pub struct Sung {
    /// Another number every time it's worked out.
    pub version: u64,
    /// One for each song of the library, in its order (empty: not known).
    counts: Vec<Count>,
    /// How many songs were ever sung.
    pub songs: usize,
}

impl Sung {
    /// The numbers of the `n` songs sung most, for guests' phones.
    pub fn top(&self, n: usize, index: &LibraryIndex) -> Vec<u32> {
        let mut sung: Vec<(Count, u32)> = self
            .counts
            .iter()
            .zip(&index.songs)
            .filter(|(c, s)| c.times > 0 && s.listed() && s.files.playable())
            .map(|(c, s)| (*c, s.number))
            .collect();
        sung.sort_by_key(|&(c, number)| (std::cmp::Reverse(c), number));
        sung.truncate(n);
        sung.into_iter().map(|(_, number)| number).collect()
    }

    pub fn get(&self, song: usize) -> Count {
        self.counts.get(song).copied().unwrap_or_default()
    }
}

/// Counts what was sung on the nights that are over and in the show, whose
/// last night is tonight if `on`. Of several copies of a song, the one
/// guests see gets them all.
pub fn count(past: &[Recap], show: &[Recap], on: bool, index: &LibraryIndex) -> Sung {
    let name = |artist: &str, title: &str| (artist.to_lowercase(), title.to_lowercase());
    let mut by_name = HashMap::new();
    let mut by_number = HashMap::new();
    for (i, s) in index.songs.iter().enumerate() {
        by_number.insert(s.number, i);
        let n = name(&s.artist, &s.title);
        if s.copy_of.is_none() {
            by_name.insert(n, i);
        } else {
            by_name.entry(n).or_insert(i);
        }
    }
    let mut counts = vec![Count::default(); index.songs.len()];
    // The last night each song was counted for.
    let mut last = vec![usize::MAX; index.songs.len()];
    let tonight = (past.len() + show.len()).checked_sub(1).filter(|_| on);
    for (n, night) in past.iter().chain(show).enumerate() {
        for s in night.songs.iter().filter(|s| s.sung()) {
            // By name, so it's right even if the numbers were lost and
            // given out again. By number if its name was fixed since.
            let found = by_name
                .get(&name(&s.artist, &s.title))
                .or_else(|| by_number.get(&s.number));
            let Some(&i) = found else { continue };
            let main = index.songs[i].copy_of;
            let i = main.and_then(|m| by_number.get(&m)).map_or(i, |&m| m);
            counts[i].times += 1;
            counts[i].tonight += u32::from(tonight == Some(n));
            if last[i] != n {
                last[i] = n;
                counts[i].nights += 1;
            }
        }
    }
    Sung {
        version: 0,
        songs: counts.iter().filter(|c| c.times > 0).count(),
        counts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::night::tests::index_with;
    use crate::host::recap::RecapSong;
    use std::path::Path;

    fn night(songs: &[(&str, u32)]) -> Recap {
        Recap {
            songs: songs
                .iter()
                .map(|&(title, number)| RecapSong {
                    at: 0,
                    secs: 0,
                    who: Vec::new(),
                    artist: "Toto".into(),
                    title: title.into(),
                    number,
                    completed: title != "Skipped",
                    cheers: [0; 5],
                    waited: None,
                    id: None,
                    adjust: Default::default(),
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn counts_over_all_nights() {
        let index = index_with(&[
            ("Toto", "Africa", Path::new("/copy")),
            ("Toto", "Africa", Path::new("/main")),
            ("Toto", "Fixed name", Path::new("/c")),
            ("Toto", "Skipped", Path::new("/d")),
        ]);
        let mut index = LibraryIndex {
            songs: index.songs.clone(),
            skipped: Vec::new(),
            generation: 1,
        };
        index.songs[0].copy_of = Some(2);
        let past = [
            night(&[("africa", 9), ("AFRICA", 1), ("Skipped", 4), ("Gone", 99)]),
            night(&[("Old name", 3)]),
        ];
        let show = [night(&[("Africa", 2), ("Skipped", 4)])];
        let c = |times, nights, tonight| Count {
            times,
            nights,
            tonight,
        };
        let got = count(&past, &show, true, &index);
        let none = Count::default();
        assert_eq!(got.counts, [none, c(3, 2, 1), c(1, 1, 0), none]);
        assert_eq!(got.songs, 2);
        assert_eq!(got.top(9, &index), [2, 3]);
        assert_eq!(got.top(1, &index), [2]);
        // The show's last night is long over.
        assert_eq!(count(&past, &show, false, &index).get(1), c(3, 2, 0));
        assert_eq!(count(&[], &[], true, &index).songs, 0);
        assert_eq!(Sung::default().get(7), none);
    }

    #[test]
    fn says_how_often() {
        let text = |times, nights, tonight| {
            let c = Count {
                times,
                nights,
                tonight,
            };
            c.text()
        };
        assert_eq!(text(1, 1, 0), "Sung once here");
        assert_eq!(text(2, 1, 2), "Sung twice here, tonight");
        assert_eq!(
            text(5, 3, 1),
            "Sung 5 times here, on 3 nights, 1 of them tonight"
        );
    }
}
