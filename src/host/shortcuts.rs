//! Keyboard shortcuts for running the show. They work on the Host screen
//! (when nothing is being typed) and on the singer screen's own window;
//! `night.rs` acts on them.

use egui::{Event, Key};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    PlayPause,
    NextSinger,
    Back,
    Ahead,
    KeyDown,
    KeyUp,
    /// A sound board pad, by its place on the board (0 for F1).
    Pad(usize),
}

/// How far ← and → jump, in seconds.
pub const JUMP_SECS: f64 = 10.0;

/// Makes the singer screen fullscreen (or not), as shown to the host. On a
/// Mac, F11 is taken (macOS shows the desktop, or it's a volume key), so
/// it's the Mac's own shortcut there.
pub const FULLSCREEN_KEY: &str = if cfg!(target_os = "macos") {
    "Ctrl+Cmd+F"
} else {
    "F11"
};

/// The list, for the top bar.
pub fn help() -> String {
    format!(
        "Space: pause or resume\n\
         N: start the next singer (during a song, press it twice)\n\
         Left / right arrow: back or ahead 10 seconds\n\
         − / +: key down or up\n\
         F1 to F8: the sound board's first eight pads\n\
         {FULLSCREEN_KEY} on the singer screen: fullscreen on or off (Esc: off)\n\n\
         They wait while you're typing in a box: click outside it first."
    )
}

/// The fullscreen key is in these events: F11, and Ctrl+Cmd+F on a Mac.
pub fn fullscreen_pressed(events: &[Event], mac: bool) -> bool {
    events.iter().any(|e| match e {
        Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers: m,
            ..
        } => *key == Key::F11 || (mac && *key == Key::F && m.ctrl && m.mac_cmd),
        _ => false,
    })
}

/// Shortcuts stay off this long after a letter that isn't one.
const TYPING: Duration = Duration::from_secs(1);

/// Reads one window's shortcuts from its key presses.
#[derive(Default)]
pub struct Shortcuts {
    typed: Option<Instant>,
    plus_down: bool,
}

impl Shortcuts {
    /// The shortcuts pressed in these events. Holding a key down counts
    /// once, and Ctrl, Alt or Cmd with a key is something else (Ctrl and +
    /// zooms).
    ///
    /// Someone typing a name without having clicked in a box (a box lets
    /// go of the keyboard after Enter) isn't pressing shortcuts: "Jenny"
    /// mustn't skip the singer, nor "Toto Africa" pause them.
    pub fn pressed(&mut self, events: &[Event], now: Instant) -> Vec<Shortcut> {
        let mut out = Vec::new();
        for e in events {
            match e {
                Event::Text(t)
                    if t.chars()
                        .any(|c| c.is_alphanumeric() && !c.eq_ignore_ascii_case(&'n')) =>
                {
                    self.typed = Some(now);
                }
                Event::WindowFocused(false) => self.plus_down = false,
                Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers: m,
                    ..
                } => {
                    let fresh = if matches!(key, Key::Plus | Key::Equals) {
                        // One key on many keyboards, + with Shift. Let go
                        // of Shift first and egui sees = released, not +,
                        // and calls every + after that a repeat.
                        let was_down = std::mem::replace(&mut self.plus_down, *pressed);
                        *pressed && !was_down
                    } else {
                        *pressed && !*repeat
                    };
                    if fresh && !(m.ctrl || m.alt || m.command || m.mac_cmd) && !self.typing(now) {
                        out.extend(shortcut(*key));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Something was typed a moment ago.
    pub fn typing(&self, now: Instant) -> bool {
        self.typed
            .is_some_and(|at| now.saturating_duration_since(at) < TYPING)
    }

    /// The keys went to a text box: start again after it.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

fn shortcut(key: Key) -> Option<Shortcut> {
    match key {
        Key::Space => Some(Shortcut::PlayPause),
        Key::N => Some(Shortcut::NextSinger),
        Key::ArrowLeft => Some(Shortcut::Back),
        Key::ArrowRight => Some(Shortcut::Ahead),
        Key::Minus => Some(Shortcut::KeyDown),
        Key::Plus | Key::Equals => Some(Shortcut::KeyUp),
        Key::F1 => Some(Shortcut::Pad(0)),
        Key::F2 => Some(Shortcut::Pad(1)),
        Key::F3 => Some(Shortcut::Pad(2)),
        Key::F4 => Some(Shortcut::Pad(3)),
        Key::F5 => Some(Shortcut::Pad(4)),
        Key::F6 => Some(Shortcut::Pad(5)),
        Key::F7 => Some(Shortcut::Pad(6)),
        Key::F8 => Some(Shortcut::Pad(7)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    fn key(key: Key, pressed: bool, repeat: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }

    #[test]
    fn typing_a_name_isnt_a_shortcut() {
        let mut g = Shortcuts::default();
        let start = Instant::now();
        let mut typed = |word: &str, at: f32| -> Vec<Shortcut> {
            let mut got = Vec::new();
            for (i, c) in word.chars().enumerate() {
                let k = Key::from_name(&c.to_uppercase().to_string()).unwrap_or(Key::Space);
                let events = [
                    key(k, true, false, Modifiers::NONE),
                    Event::Text(c.to_string()),
                ];
                let now = start + Duration::from_secs_f32(at + i as f32 * 0.1);
                got.extend(g.pressed(&events, now));
            }
            got
        };
        assert_eq!(typed("jenny b", 0.0), []);
        // Only its first letter can't be told apart.
        assert_eq!(typed("nina", 10.0), [Shortcut::NextSinger]);
        // Real presses, once the typing is over.
        assert_eq!(typed("nn", 20.0), [Shortcut::NextSinger; 2]);
    }

    #[test]
    fn the_fullscreen_key_is_the_macs_own_on_a_mac() {
        let ctrl_cmd = Modifiers {
            ctrl: true,
            mac_cmd: true,
            command: true,
            ..Modifiers::NONE
        };
        let f = |m, repeat| [key(Key::F, true, repeat, m)];
        assert!(fullscreen_pressed(&f(ctrl_cmd, false), true));
        assert!(!fullscreen_pressed(&f(ctrl_cmd, true), true), "held");
        assert!(!fullscreen_pressed(&f(Modifiers::NONE, false), true));
        assert!(!fullscreen_pressed(&f(Modifiers::MAC_CMD, false), true));
        // Ctrl+F elsewhere (egui calls Ctrl "command" there).
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        assert!(!fullscreen_pressed(&f(ctrl, false), false));
        for mac in [true, false] {
            let f11 = [key(Key::F11, true, false, Modifiers::NONE)];
            assert!(fullscreen_pressed(&f11, mac));
        }
        // It isn't one of the show's shortcuts too.
        let mut s = Shortcuts::default();
        assert_eq!(s.pressed(&f(ctrl_cmd, false), Instant::now()), []);
    }

    #[test]
    fn f1_to_f8_are_the_sound_boards_pads_and_not_while_typing() {
        let none = Modifiers::NONE;
        let mut s = Shortcuts::default();
        let now = Instant::now();
        let keys = [Key::F1, Key::F8, Key::F9, Key::F11];
        let events: Vec<Event> = keys.iter().map(|&k| key(k, true, false, none)).collect();
        assert_eq!(
            s.pressed(&events, now),
            [Shortcut::Pad(0), Shortcut::Pad(7)]
        );
        let typing = [Event::Text("Jo".into()), key(Key::F2, true, false, none)];
        assert_eq!(s.pressed(&typing, now), []);
    }

    #[test]
    fn only_fresh_plain_presses_count() {
        let none = Modifiers::NONE;
        let events = [
            key(Key::Space, true, false, none),
            key(Key::Space, true, true, none),
            key(Key::Space, false, false, none),
            key(Key::N, true, false, Modifiers::CTRL),
            key(Key::Plus, true, false, Modifiers::COMMAND),
            key(Key::Plus, false, false, Modifiers::COMMAND),
            key(Key::A, true, false, none),
            key(Key::Plus, true, false, Modifiers::SHIFT),
            // Shift let go first: egui thinks + is still down.
            key(Key::Equals, false, false, none),
            key(Key::Plus, true, true, Modifiers::SHIFT),
            // Held.
            key(Key::Plus, true, true, Modifiers::SHIFT),
            key(Key::Plus, false, false, Modifiers::SHIFT),
        ];
        assert_eq!(
            Shortcuts::default().pressed(&events, Instant::now()),
            [Shortcut::PlayPause, Shortcut::KeyUp, Shortcut::KeyUp]
        );
    }
}
