//! The host's own note of tips: what came in, which night, at which venue.
//! Kept on this computer only (`host-tips.json`); no money goes through the
//! app. The tip link guests see is in the phone settings (`PhonePrefs`).

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const TIPS_FILENAME: &str = "host-tips.json";

/// The most entries kept (the oldest go first).
const MAX_TIPS: usize = 20_000;

/// The longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 60;

/// The biggest amount taken, in cents: more is a typo.
const MAX_CENTS: i64 = 100_000_000;

/// A night's tips are counted from this hour: a tip at 1 am is the
/// evening before's.
const NIGHT_STARTS_HOUR: i64 = 6;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tip {
    /// When it was noted, in seconds since 1970.
    pub at: u64,
    pub venue: String,
    /// In cents (or the smallest unit of the money used).
    pub cents: i64,
    /// "Tip jar", "Venmo"...
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TipLog {
    /// Shown before amounts: "$", "€", "£"...
    #[serde(default = "dollar")]
    pub currency: String,
    #[serde(default)]
    pub tips: Vec<Tip>,
}

fn dollar() -> String {
    "$".into()
}

impl Default for TipLog {
    fn default() -> Self {
        TipLog {
            currency: dollar(),
            tips: Vec::new(),
        }
    }
}

/// "12.50" (or "12,50") as cents. `None` if it isn't an amount.
pub fn parse_amount(s: &str) -> Option<i64> {
    let s: String = s
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '$' | '€' | '£' | '¥' | '₩'))
        .collect();
    // "1,234.50" and "1.234,50": the last separator with 1 or 2 digits
    // after it is the decimal one.
    let last = s.rfind(['.', ',']);
    let (whole, frac) = match last {
        Some(i) if s.len() - i - 1 <= 2 => (&s[..i], &s[i + 1..]),
        _ => (s.as_str(), ""),
    };
    let whole: String = whole.chars().filter(|c| *c != '.' && *c != ',').collect();
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole
        .chars()
        .chain(frac.chars())
        .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let frac: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse().ok()?,
    };
    let cents = whole.checked_mul(100)?.checked_add(frac)?;
    (cents > 0 && cents <= MAX_CENTS).then_some(cents)
}

/// "$12.50".
pub fn money(currency: &str, cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let c = cents.abs();
    format!("{sign}{currency}{}.{:02}", c / 100, c % 100)
}

/// Which night a time belongs to: its date, counting from 6 am.
pub fn night_of(at: u64) -> String {
    super::recap::local(at.saturating_sub(NIGHT_STARTS_HOUR as u64 * 3600))
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// A night's tips at a venue, and their total.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Night {
    pub night: String,
    pub venue: String,
    pub cents: i64,
    /// Indexes into `TipLog::tips`, oldest first.
    pub tips: Vec<usize>,
}

impl TipLog {
    pub fn load(dir: Option<&Path>) -> TipLog {
        dir.and_then(|d| std::fs::read_to_string(d.join(TIPS_FILENAME)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{TIPS_FILENAME}.tmp"));
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, dir.join(TIPS_FILENAME))
    }

    pub fn add(&mut self, at: u64, venue: &str, cents: i64, note: &str) {
        let note: String = note.trim().chars().take(MAX_NOTE_CHARS).collect();
        self.tips.push(Tip {
            at,
            venue: venue.to_string(),
            cents: cents.clamp(1, MAX_CENTS),
            note,
        });
        if self.tips.len() > MAX_TIPS {
            self.tips.remove(0);
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.tips.len() {
            self.tips.remove(i);
        }
    }

    /// The nights, by venue, the latest first.
    pub fn nights(&self) -> Vec<Night> {
        let mut out: Vec<Night> = Vec::new();
        let mut order: Vec<usize> = (0..self.tips.len()).collect();
        order.sort_by_key(|&i| self.tips[i].at);
        for i in order {
            let t = &self.tips[i];
            let night = night_of(t.at);
            match out
                .iter_mut()
                .find(|n| n.night == night && n.venue == t.venue)
            {
                Some(n) => {
                    n.cents += t.cents;
                    n.tips.push(i);
                }
                None => out.push(Night {
                    night,
                    venue: t.venue.clone(),
                    cents: t.cents,
                    tips: vec![i],
                }),
            }
        }
        out.sort_by(|a, b| b.night.cmp(&a.night).then(a.venue.cmp(&b.venue)));
        out
    }

    /// Each venue's total and nights, the most first.
    pub fn by_venue(&self) -> Vec<(String, i64, usize)> {
        let mut out: Vec<(String, i64, usize)> = Vec::new();
        for n in self.nights() {
            match out.iter_mut().find(|v| v.0 == n.venue) {
                Some(v) => {
                    v.1 += n.cents;
                    v.2 += 1;
                }
                None => out.push((n.venue, n.cents, 1)),
            }
        }
        out.sort_by_key(|v| std::cmp::Reverse(v.1));
        out
    }

    /// A spreadsheet of every tip.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("Night,Time,Venue,Amount,Note\r\n");
        let cell = |s: &str| {
            if s.contains([',', '"', '\n']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        };
        let mut tips: Vec<&Tip> = self.tips.iter().collect();
        tips.sort_by_key(|t| t.at);
        for t in tips {
            let time = super::recap::local(t.at)
                .map(|x| x.format("%H:%M").to_string())
                .unwrap_or_default();
            let amount = format!("{}.{:02}", t.cents / 100, t.cents % 100);
            let row = [night_of(t.at), time, cell(&t.venue), amount, cell(&t.note)];
            out.push_str(&row.join(","));
            out.push_str("\r\n");
        }
        out
    }
}

/// Deletes the file (part of "remove Host data").
pub fn remove(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(TIPS_FILENAME));
    let _ = std::fs::remove_file(dir.join(format!("{TIPS_FILENAME}.tmp")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use crate::host::recap::tests::NINE_PM;

    #[test]
    fn amounts_read_as_people_write_them() {
        assert_eq!(parse_amount("12"), Some(1200));
        assert_eq!(parse_amount("12.5"), Some(1250));
        assert_eq!(parse_amount(" $12.50 "), Some(1250));
        assert_eq!(parse_amount("12,50"), Some(1250));
        assert_eq!(parse_amount("1,234.56"), Some(123_456));
        assert_eq!(parse_amount("1.234,56"), Some(123_456));
        assert_eq!(parse_amount("1,000"), Some(100_000));
        assert_eq!(parse_amount(".75"), Some(75));
        for bad in ["", "abc", "0", "-5", "12.3.4x", "99999999999"] {
            assert_eq!(parse_amount(bad), None, "{bad}");
        }
        assert_eq!(money("$", 1250), "$12.50");
        assert_eq!(money("€", 5), "€0.05");
    }

    /// Tips by night (one after midnight counts to the evening before) and
    /// venue, kept and read back, and the oldest go past the limit.
    #[test]
    fn tips_add_up_by_night_and_venue() {
        let dir = TempDir::new("tips");
        let mut log = TipLog::load(Some(&dir.0));
        assert_eq!(log, TipLog::default());
        log.add(NINE_PM, "Pub", 1000, "jar");
        log.add(NINE_PM + 4 * 3600, "Pub", 550, "  Venmo  ");
        log.add(NINE_PM + 86_400, "Club", 2000, &"x".repeat(100));
        log.add(NINE_PM + 86_400, "Pub", 300, "");
        let nights = log.nights();
        assert_eq!(nights.len(), 3);
        assert_eq!(
            (
                nights[2].venue.as_str(),
                nights[2].cents,
                nights[2].tips.len()
            ),
            ("Pub", 1550, 2)
        );
        assert_eq!(nights[0].night, night_of(NINE_PM + 86_400));
        assert_eq!(log.tips[1].note, "Venmo");
        assert_eq!(log.tips[2].note.chars().count(), MAX_NOTE_CHARS);
        assert_eq!(
            log.by_venue(),
            [("Club".to_string(), 2000, 1), ("Pub".to_string(), 1850, 2)]
        );
        log.save(&dir.0).unwrap();
        assert_eq!(TipLog::load(Some(&dir.0)), log);
        let csv = log.to_csv();
        assert!(
            csv.lines().nth(2).unwrap().ends_with(",Pub,5.50,Venmo"),
            "{csv}"
        );
        log.remove(0);
        log.remove(99);
        assert_eq!(log.tips.len(), 3);
        remove(&dir.0);
        assert_eq!(TipLog::load(Some(&dir.0)), TipLog::default());
    }
}
