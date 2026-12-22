# Learn the Code

A guided tour of how Abyssal CDG Creator's source code actually works -
and a way to learn Rust from a real, working app rather than toy
examples. It's for anyone who wants to read the code, fix something, add
a feature, or just understand how a program like this is built, whether
you've been programming for years or are just starting out.

Everything here is checked against the real source rather than guessed,
and every function or struct it names is one you can find and open in
your editor.

### Where to start

**New to programming or to Rust?** Welcome - this codebase is a good place
to learn, because every piece of it does something you can see and use
in the app. A suggested path:

1. Read the [Big Picture](#big-picture) below for what the app does and
   how its parts fit together. No code knowledge needed.
2. Skim [Programming and Rust terms](#programming-and-rust-terms) in the
   Glossary. Each term has a plain explanation and a real example from
   this code. Come back to it whenever a word stops you.
3. Get the code running yourself: [docs/BUILDING.md](BUILDING.md) shows
   how to install Rust and build the app. Then run `cargo test` - seeing
   400+ tests pass is a good first win, and every one of them is a small
   example of how a piece of code is meant to behave.
4. Work through [Start Here: Your First Rust File](#start-here-your-first-rust-file),
   which reads one small file line by line, then has you break it on
   purpose to see how the compiler and tests catch mistakes.
5. Read [Rust Concepts Used Here](#rust-concepts-used-here) to connect
   the language features to where they show up in this app.
6. Do the step-by-step [Practice Exercises](#practice-exercises)
   (1-5): small, real changes, each with the exact commands to run,
   what you should see, and a worked answer to compare with.

Alongside this guide, keep
[*The Rust Programming Language*](https://doc.rust-lang.org/book/) (the
free official Rust book) open. This guide shows you *where* things are
used in a real app; the Book explains the language itself, step by step.
Don't worry about understanding everything at once - the audio
processing and machine learning chapters are hard for experienced
programmers too, and you can use the app's features long before you
understand how they work inside.

**Already comfortable with Rust?** Start with the [Project Map](#project-map),
then go straight to whichever chapter or [Deep Dive](#deep-dives) matches
what you want to work on. The [How-To Recipes](#how-to-recipes) cover the
most common kinds of change.

### How this guide fits with the other docs

[ARCHITECTURE.md](../ARCHITECTURE.md) is the short reference (the module
map and data flow) and [FEATURES.md](../FEATURES.md) explains every
feature from a user's point of view. This guide is the longer
walkthrough of *how* the code makes those features work, file by file.
It's also built into the app: open the **📖 Codex** button in the top
bar and choose "Learn the Code". Both places show the same file, so they
can never disagree.

This guide is a living document, updated alongside the code it
describes. See [CONTRIBUTING.md](../CONTRIBUTING.md) for when/how to
update it.

## Table of Contents

1. [Big Picture](#big-picture)
2. [Project Map](#project-map)
3. [Glossary](#glossary)
4. [Start Here: Your First Rust File](#start-here-your-first-rust-file)
5. [App Core: `main.rs`](#app-core-mainrs)
6. [Data Model: `lyrics.rs`, `formats.rs`, `timeline.rs`, `project.rs`, `recent.rs`, `onboarding.rs`](#data-model-lyricsrs-formatsrs-timeliners-projectrs-recentrs-onboardingrs)
7. [Audio, DSP & ML](#audio-dsp--ml)
8. [Rendering & Output](#rendering--output)
9. [Host Mode: `src/host/`](#host-mode-srchost)
10. [Host Mode: Phone Requests](#host-mode-phone-requests)
11. [How the Modules Talk](#how-the-modules-talk)
12. [Deep Dives](#deep-dives)
13. [Rust Concepts Used Here](#rust-concepts-used-here)
14. [How-To Recipes](#how-to-recipes)
15. [Build, Test, CI & Release](#build-test-ci--release)
16. [Suggested Reading Order](#suggested-reading-order)
17. [Practice Exercises](#practice-exercises)
18. [Ideas for Future Improvements](#ideas-for-future-improvements)

## Big Picture

Abyssal CDG Creator turns a song and its lyrics into karaoke files. It
can export any combination of these at once, from one export dialog:

- a `.cdg` graphics file - the old format that real karaoke machines and
  MP3+G jukebox software read;
- an `.mp4` karaoke video;
- lyric and subtitle files (`.lrc`, UltraStar `.txt`, `.ass`, `.srt`);
- the instrumental, with the vocals removed.

The file formats aren't the hard part. The hard part is knowing *when*
each word is sung. Almost everything in the app exists to answer that
question accurately. The answer is stored once, in one data model, and
every export format reads it the same way.

**The pipeline, in plain language:**

1. **Load audio.** You pick a file. `audio.rs` decodes it, plays it, and
   keeps track of the playback position.
2. **Get the lyrics in.** Paste plain text, or import a file that
   already has timing: LRC, UltraStar or KOK (`formats.rs` works out
   which by itself), or an existing `.cdg` (`cdg_import.rs`).
3. **Time it.** There are three ways to set when each line starts and
   ends: tap along while the song plays, drag bubbles on the
   fine-tuning timeline, or type a time. All three write to the same
   fields, so you can mix them freely.
4. **(Optional) Auto-align the words.** Without this, each word's
   timing is an estimate based on its length. `align.rs` instead runs a
   speech-recognition model on each already-timed line's audio, to find
   where each word really falls. First it removes the music
   (`vocals.rs` and `mdx.rs`), so the model hears only the voice.
5. **Resolve.** `lyrics::resolve_timing` turns your edited list of lines
   into a clean `Vec<TimedLine>`: sorted by start time, with each
   line's end set to the next line's start.
6. **Render, from the same data.** `export.rs` and `cdg.rs` write the
   `.cdg`: a stream of small 24-byte instructions for a fixed 300×216
   screen. `video.rs` draws video frames at any resolution and sends
   them to a bundled copy of `ffmpeg`, which encodes the `.mp4`.
   `formats.rs` writes the same timing out as lyric files. The live
   preview in the app reads the same timing too, so what you see while
   editing is what gets exported.

```
   Audio file                         Pasted / imported lyrics
       |                                        |
       v                                        v
  AudioPlayer                          Vec<LyricLine>
  (audio.rs)                       (lyrics.rs / formats.rs)
       |                                        |
       |      tap-to-time / timeline drag / typed timecode
       |                                        |
       |                     (optional) auto-align:
       |                     isolate vocals (vocals.rs + mdx.rs + stft.rs)
       |                       -> forced alignment (align.rs + ctc.rs)
       |                                        |
       |                                        v
       |                     lyrics::resolve_timing -> Vec<TimedLine>
       |                                        |
       +---------------------+------------------+------------------+
                              |                  |                  |
                              v                  v                  v
                       export.rs + cdg.rs     video.rs           formats.rs
                       (.cdg packet stream)   (frames -> ffmpeg)  (.lrc / UltraStar .txt)
                              |                  |                  |
                              v                  v                  v
                          .cdg file          .mp4 file          lyrics file
```

The fine-tuning timeline (drawn by `main.rs`, with its math in
`timeline.rs`) both reads and writes this data. To place a bubble, it
reads the resolved timing. When you drag one, it writes into the same
`LyricLine` fields that tapping and typed times use. That's why all
three ways of timing stay interchangeable. Later chapters cover each box
in this diagram in depth.

**The app's second job: Host mode.** The same app can also *run a
karaoke night* with files you already have: a searchable song library,
the singer rotation, a singer screen for the TV, background music, a
printable songbook, and song requests from guests' phones. It's off
until you turn it on, and it lives in its own folder, `src/host/`, with
two chapters of its own ([Host Mode](#host-mode-srchost) and
[Phone Requests](#host-mode-phone-requests)). It reuses only three
editor modules: `audio.rs`, `cdg_decode.rs` and `ffmpeg_path.rs`.

## Project Map

What every top-level file and folder is for - a map to come back to
whenever you're not sure where something lives.

```
abyssal-cdg/
├── src/                  The editor's 29 Rust files, plus host/ - see the
│   │                     per-module chapters below
│   └── host/             Host mode's 32 modules (its own two chapters)
├── relay/                The relay (Cloudflare Worker) and the phone page
│                         for Host mode's phone requests - relay/README.md
├── tests/fixtures/       Small audio/video files some tests decode
├── assets/
│   ├── fonts/            Bundled fonts: DejaVu Sans (video text), font8x8
│   │                     (.cdg's bitmap font comes from the font8x8 crate,
│   │                     not a file here), Creepster/Nosifer (selectable
│   │                     lyric fonts), Noto Sans CJK (the app's windows)
│   ├── icons/            App icon source images (.ico/.png)
│   ├── align_vocab/      Per-language vocab.json for forced alignment -
│   │                     see the Audio/DSP/ML chapter
│   ├── macos/            entitlements.plist and Info.plist for the macOS
│   │                     app bundle - see the `ffmpeg_path.rs` gotchas
│   └── screenshots/      README/marketing screenshots
├── scripts/
│   └── build-ffmpeg.sh   Builds this project's own LGPL-only ffmpeg
│                         (+ openh264, LAME, dav1d, SVT-AV1) from source -
│                         run by the release workflow, not by `cargo build`
├── .github/workflows/
│   ├── ci.yml            Runs on every push/PR: fmt, clippy, test, build,
│   │                     cargo audit
│   └── release.yml       Builds and signs installers for all 4 platforms,
│                         fetches ffmpeg/openh264/ONNX Runtime/ML models
├── docs/
│   ├── BUILDING.md       Building from source and running the tests
│   ├── INSTALLING.md     Installing a release, first-launch warnings
│   └── LEARN_THE_CODE.md This file
├── build.rs              Windows-only: embeds the app icon + version info
│                         into the compiled .exe's own PE resources
├── Cargo.toml            Dependencies, and `cargo packager` config (what
│                         gets bundled into each platform's installer)
├── Cargo.lock            Pinned dependency versions
├── README.md             Quick overview, install instructions, building
├── ARCHITECTURE.md       Concise module map, data flow, threading model
├── FEATURES.md           The full user-facing feature walkthrough
├── HOST_MODE.md          The user guide to Host mode
├── CONTRIBUTING.md       How to contribute, testing expectations, style
├── CHANGELOG.md          Notable changes by version
├── SECURITY.md           Threat model, how to report a vulnerability
├── BUILD_TROUBLESHOOTING.md  Common build failures and fixes
├── THIRD_PARTY_LICENSES.md  Every bundled/downloaded binary, model, and
│                         crate's license
├── DISCLAIMER.md         Legal disclaimer shown on first launch
└── LICENSE               This project's own license (AGPL-3.0)
```

`src/` itself, one line each (each file has its own chapter later):

| File | What it's for |
|---|---|
| `main.rs` | The app's window and everything in it. Holds all the app's state while it runs, connects every button and shortcut to the code that does the work, and draws the live preview, timeline and timing table. Also undo/redo, drag-and-drop and crash recovery |
| `lyrics.rs` | The core data: `LyricLine` (a line as you edited it) and `TimedLine` (the same line with its final timing worked out). Also when each word lights up, when the countdown shows, and reading and writing times like `01:23.45` |
| `formats.rs` | Reads lyric files (LRC, UltraStar, KOK) and works out which format a file is; writes LRC, UltraStar, and `.ass`/`.srt` subtitles |
| `timeline.rs` | The fine-tuning timeline's math: converting between seconds and pixels, and what a drag does. No GUI code, so it's tested directly |
| `project.rs` | Saving and opening `.abyzl` project files, and the crash-recovery autosave |
| `recent.rs` | The list of recently opened files (the Recent menu) |
| `onboarding.rs` | Remembers that you've accepted the first-run disclaimer |
| `prefs.rs` | Settings that belong to your computer rather than a song, such as tap latency, the Tips toggle, the last export folder and UI size |
| `ui_fonts.rs` | The fonts of the app's own windows, with one for Chinese, Japanese and Korean |
| `font_fallback.rs` | Puts that Chinese, Japanese and Korean font behind the lyric font, for the video and the smooth `.cdg` text |
| `update.rs` | The optional notice that a new version is out: one question to GitHub a day, if you said yes |
| `whisper.rs` | Runs the Whisper speech model: turns 30 s of sound into its picture of pitches over time, then writes out the words one token at a time, with each phrase's times |
| `write_out.rs` | 📝 Write out the words: takes the music out, asks Whisper what's sung, and starts each line where the voice comes in |
| `hands_off.rs` | 📂 Whole folder: does every song in a folder on a background thread (music out, lyrics found, words timed, exported) and lists the ones to check |
| `lyrics_find.rs` | 🔎 Find the lyrics: asks LRCLIB for a song's words (with line times when it has them), only when you press Search, on a background thread |
| `audio.rs` | Loading and playing audio, and the playback clock that taps are measured against |
| `waveform.rs` | The sound wave drawn behind the timeline, and finding where sounds start (for drag snapping) |
| `ffmpeg_path.rs` | Finds the bundled `ffmpeg` program (used to encode video and audio) and the `openh264` library it needs |
| `checks.rs` | The export dialog's checklist: things that would look wrong in the output, with one-click fixes where possible |
| `cdg_import.rs` | Import timing from .cdg: reads line and word timing out of an existing `.cdg` by watching its highlight wipe, then matches it to your lyrics by word count |
| `cdg_decode.rs` | Plays a `.cdg` back as pixels, for the preview's ".cdg (exact)" mode - exactly what a karaoke machine will show |
| `zipfile.rs` | Writes the MP3+G `.zip` (a `.cdg` and `.mp3` together) without a zip library |
| `cdg.rs` | The lowest level of the `.cdg` format: writes its 24-byte instructions (*packets*). Knows nothing about lyrics |
| `font.rs` | The `.cdg`'s built-in pixel font: turns each character into a 6×12 tile |
| `cdg_text.rs` | The `.cdg`'s optional smooth font: draws a line in a real font straight into 6×12 tiles |
| `export.rs` | Builds the `.cdg`: where each line and word goes on screen, the color wipe, the countdown dots |
| `video.rs` | Builds the `.mp4`: draws each frame (smooth text, backgrounds) and sends the frames to `ffmpeg` |
| `vocals.rs` | Vocal removal: splits a song into instrumental and vocals with an AI model run by ONNX Runtime, and keeps the original voice in chosen sections |
| `mdx.rs` | The vocal-removal algorithm itself (MDX-Net): audio to spectrogram, through the model, and back to audio, a chunk at a time |
| `melody.rs` | Hears the sung melody in the separated vocals (the YIN pitch tracker), for the notes of an UltraStar file |
| `stft.rs` | The math that turns audio into a spectrogram and back (the short-time Fourier transform), matching PyTorch exactly |
| `align.rs` | Auto-align: runs a speech-recognition model (wav2vec2) to find when each word is sung |
| `ctc.rs` | The math auto-align uses to match the model's output to your words (CTC alignment). Needs no ML library, so it's tested directly |
| `model_assets.rs` | Finds the AI model files - bundled with the app, or downloaded and checked against a known SHA-256 fingerprint |
| `onnxrt.rs` | Finds and loads ONNX Runtime, the library that runs the AI models |
| `fonts.rs` | Lists and loads the fonts installed on your computer, for the lyric font picker |
| `codex.rs` | The in-app help browser (the 📖 Codex), which shows this guide too |
| `test_support.rs` | Test-only helpers (compiled only for `cargo test`), e.g. `TestAppId`, a throwaway app data folder that's deleted when the test ends |
| `host/` | Host mode: running a karaoke night and phone requests. 32 modules, covered in the two Host Mode chapters |

## Glossary

Words the code and this guide use, each defined once here so later
chapters don't have to stop and explain them. There are two parts:
**programming and Rust terms** first, then **karaoke, audio and ML
terms** specific to what this app does.

### Programming and Rust terms

New to programming, or to Rust? Start here. Each term gets a
plain-language definition and a real example from this app's code -
open the file in your editor and look at it in context. Where it helps,
there's a link to the matching chapter of
[*The Rust Programming Language*](https://doc.rust-lang.org/book/), the
free official Rust book (usually just called "the Book"). You don't need
to memorize any of this. Come back whenever a word in a later chapter
stops you.

#### Tools and project layout

- **Cargo** - Rust's build tool and package manager, the command you'll
  type most. `cargo build` compiles the app, `cargo run` compiles and
  starts it, `cargo test` runs the tests, `cargo fmt` formats the code,
  and `cargo clippy` checks it for common mistakes.
  ([Book: Hello, Cargo!](https://doc.rust-lang.org/book/ch01-03-hello-cargo.html))
- **`Cargo.toml` / `Cargo.lock`** - `Cargo.toml` is the project's
  settings file: its name, its version number, and the libraries it
  uses. `Cargo.lock` records the *exact* version of every library that
  was used, so everyone who builds the project gets the same ones. You
  edit `Cargo.toml` by hand; Cargo writes `Cargo.lock` for you.
- **Crate** - Rust's word for a package of code. This whole app is one
  crate. The libraries it uses - `egui` (the GUI), `serde` (saving
  files), `anyhow` (errors), and others - are crates too, downloaded
  from [crates.io](https://crates.io) and listed in `Cargo.toml`. A crate
  you use is called a **dependency**.
- **Module (`mod`), `use`, `pub`** - a module is one named section of a
  crate; here, each `.rs` file in `src/` is one module. `main.rs` lists
  them (`mod vocals;` tells Rust that `src/vocals.rs` exists). `use`
  brings names from another module into scope so you can write them
  short: `vocals.rs` starts with `use crate::mdx::{MdxModel,
  MdxSeparator};`. Everything is private to its own module unless it's
  marked `pub` (public).
  ([Book: Modules](https://doc.rust-lang.org/book/ch07-02-defining-modules-to-control-scope-and-privacy.html))
- **Compiler, compile time, run time** - the compiler (`rustc`, which
  Cargo runs for you) turns your source code into a program you can run.
  *Compile time* is while that happens; *run time* is while the program
  is actually running. Rust catches a lot of mistakes at compile time -
  wrong types, using a value after giving it away, forgetting a case in
  a `match` - so they never reach a user.
- **Warning, lint, Clippy, rustfmt** - a *warning* is the compiler
  saying "this works, but it looks wrong" (an unused variable, say). A
  *lint* is a rule that produces warnings. **Clippy** is a tool with
  hundreds of extra lints; this project's CI runs it with
  `-D warnings`, which turns every warning into an error, so the code
  stays warning-free. **rustfmt** (`cargo fmt`) formats code the
  standard way, so nobody argues about spacing.
- **Comments and doc comments** - `//` starts an ordinary comment the
  compiler ignores. `///` is a *doc comment*: it documents the item right
  below it, and your editor shows it when you hover that item's name
  anywhere. `//!` documents the whole file. Read the `///` comments
  above functions in this codebase - most explain *why*, not just what.

#### Values and types

- **Variable, `let`, `mut`** - `let` gives a value a name. In Rust a
  variable can't be changed unless you say so with `mut` (mutable). In
  `vocals::mix_keep_ranges`, `let mut out = sep.instrumental.clone();`
  makes a copy of the instrumental that the function then changes.
  ([Book: Variables and Mutability](https://doc.rust-lang.org/book/ch03-01-variables-and-mutability.html))
- **Constant (`const`)** - a fixed value with a name, known at compile
  time and never changed: `const KEEP_FADE: f64 = 0.04;` in `vocals.rs`
  is the 40ms fade at each edge of a kept-vocals section. By
  convention constants are written in `UPPER_SNAKE_CASE`.
- **Type** - what kind of value something is. Every value in Rust has
  exactly one, and the compiler checks you use it correctly. Common
  ones here: `f64` (a decimal number - every time in seconds is one),
  `f32` (a smaller, less precise decimal - audio samples), `usize` (a
  whole number of zero or more, used for counts and positions in a
  list), `bool` (`true`/`false`).
  ([Book: Data Types](https://doc.rust-lang.org/book/ch03-02-data-types.html))
- **`String` vs `&str`** - both are text. A `String` *owns* its text and
  can grow or change; `LyricLine::text` is a `String` because each line
  keeps its own words. A `&str` (a "string slice") only *looks at* text
  that something else owns - cheaper, but read-only.
  `lyrics::effective_singer_label` returns a `&str` because it just
  points at a name that already exists.
  ([Book: Strings](https://doc.rust-lang.org/book/ch08-02-strings.html))
- **`Vec` and slices** - a `Vec<T>` is a growable list of values of type
  `T`: `Vec<LyricLine>` is a song's lines. A *slice*, written `&[T]`, is
  a view of part or all of a list without owning it.
  `lyrics::shift_keep_sections` takes `&mut [KeepSection]` - "let me
  change the items in your list" - because it moves each section but
  never adds or removes one.
  ([Book: Vectors](https://doc.rust-lang.org/book/ch08-01-vectors.html),
  [Slices](https://doc.rust-lang.org/book/ch04-03-slices.html))
- **Struct** - your own type that groups named values (*fields*)
  together. One of the simplest in this app is `lyrics::KeepSection`,
  a kept-vocals section:

  ```rust
  pub struct KeepSection {
      pub start: f64,
      pub end: f64,
  }
  ```

  ([Book: Structs](https://doc.rust-lang.org/book/ch05-01-defining-structs.html))
- **Enum** - a type whose value is exactly *one* of a fixed list of
  choices (*variants*). A variant can carry data of its own.
  `main.rs`'s `TimelineDragTarget` says what's being dragged on the
  timeline: `Line`, `Word(usize)` (which word - the variant carries its
  number), or `KeepSection`.
  ([Book: Enums](https://doc.rust-lang.org/book/ch06-01-defining-an-enum.html))
- **Generics, `<T>`** - a type that works with *any* type you plug in.
  `Vec<T>` is "a list of some type `T`": `Vec<LyricLine>`, `Vec<f32>`,
  and `Vec<KeepSection>` are all the same code, with a different `T`.
  ([Book: Generic Data Types](https://doc.rust-lang.org/book/ch10-01-syntax.html))
- **`Option`** - Rust has no "null". A value that might be missing is
  an `Option<T>`: either `Some(value)` or `None`, and the compiler
  makes you handle both. `LyricLine::start` is an `Option<f64>` -
  `None` means "this line isn't timed yet", which is different from
  `Some(0.0)` (timed, at the very start of the song).
- **`Result`** - the same idea, for things that can fail: either
  `Ok(value)` or `Err(error)`. `ProjectFile::load_from_file` returns a
  `Result`, because the file might be missing or not be a project at
  all. See **Error handling** below for how the code deals with one.
  ([Book: Result](https://doc.rust-lang.org/book/ch09-02-recoverable-errors-with-result.html))

#### Functions and behaviour

- **Function, method, `self`** - a *function* is a named, reusable piece
  of code (`fn name(inputs) -> output`). A *method* is a function that
  belongs to a type and works on one value of it, which it receives as
  `self`: `KaraokeApp::toggle_backing_line(&mut self, idx: usize)`
  changes the app it's called on. A function that belongs to no type is
  often called a **free function** - `vocals::encode_via_ffmpeg` is one.
  ([Book: Functions](https://doc.rust-lang.org/book/ch03-03-how-functions-work.html),
  [Methods](https://doc.rust-lang.org/book/ch05-03-method-syntax.html))
- **`impl` block, associated function** - `impl SomeType { ... }` holds
  that type's functions. One without a `self` input is an *associated
  function*, called with `::` - usually a constructor named `new`, like
  `vocals::KeepRanges::new(...)`. Functions with `self` are called with
  a dot on a value: `ranges.is_empty()`.
- **Trait** - a named set of abilities a type can promise to have, like
  an interface in other languages. The standard library's `Default`
  trait means "this type has a sensible starting value";
  `TimingSettings` implements it by hand so its default is this app's
  long-standing timing constants. The whole GUI hangs off one trait:
  `KaraokeApp` implements `eframe::App`, whose `ui` method the GUI
  library calls every frame.
  ([Book: Traits](https://doc.rust-lang.org/book/ch10-02-traits.html))
- **Attribute, `#[derive(...)]`** - `#[...]` above an item is an
  *attribute*: an instruction to the compiler or a tool about that item.
  `#[derive(...)]` asks the compiler to write trait implementations for
  you. `KeepSection` has `#[derive(Clone, Copy, Debug, PartialEq,
  serde::Serialize, serde::Deserialize)]` - it can be copied, printed
  for debugging, compared with `==`, and saved to / loaded from a
  project file, all without writing that code by hand. Others you'll
  see: `#[test]`, `#[serde(default)]`, `#[allow(dead_code)]`.
- **Macro (the `!`)** - a name ending in `!` is a *macro*: code that
  writes more code at compile time. The common ones: `format!` (build a
  `String` from a template, like `format!("Line {} starts", n)`),
  `vec!` (make a `Vec`), `assert_eq!` (check two values are equal, in
  tests), and `include_str!` (paste a file's text into the program -
  it's how this very guide ends up inside the app).
  ([Book: Macros](https://doc.rust-lang.org/book/ch20-05-macros.html))
- **`match`, pattern** - `match` picks what to do based on which shape a
  value has. Each arm is a *pattern* plus the code to run.
  `mark_keep_point` (the K key) uses one on an `Option`:
  `match self.keep_mark_start.take() { None => /* first press: remember
  the start */, Some(start) => /* second press: make the section */ }`.
  The compiler refuses to build if any possible case is missing.
  ([Book: match](https://doc.rust-lang.org/book/ch06-02-match.html))
- **`if let`, `let`-`else`** - shortcuts for a `match` where you only
  care about one case. `if let Some(x) = value { ... }` runs only when
  there's a value. `let Some(x) = value else { return; };` means "get
  the value out, or leave this function now" - see the Rust Concepts
  chapter for a real example.
- **Closure** - a small unnamed function written inline, often handed to
  another function: `|k| k.start < t` takes a section `k` and answers
  "does it start before `t`?". `main.rs` passes exactly that to
  `partition_point` to find where a new kept-vocals section belongs in
  the sorted list. A closure can use variables from around it (`t`
  here).
  ([Book: Closures](https://doc.rust-lang.org/book/ch13-01-closures.html))
- **`impl FnMut(f32)` and friends** - how a function says "give me a
  closure". `MdxSeparator::separate` takes `on_progress: impl
  FnMut(f32)` - any closure that accepts a progress number - and calls it
  as vocal separation runs, without knowing what the caller does with it.
- **Iterator** - something that hands out values one at a time, which
  you can chain steps onto. `lyrics::keep_vocal_sections` is a good
  example: `main.iter().chain(backing)` (go through both tracks),
  `.filter(|l| l.keep_vocals)` (keep only flagged lines),
  `.map(|l| (l.start, l.sing_end))` (turn each into a start/end pair),
  `.collect()` (gather the results into a `Vec`).
  ([Book: Iterators](https://doc.rust-lang.org/book/ch13-02-iterators.html))

#### Ownership and memory - Rust's big idea

Most languages either make you free memory by hand (easy to get wrong)
or use a *garbage collector* that cleans up as the program runs (slower,
less predictable). Rust does neither: every value has exactly one
**owner**, and it's cleaned up automatically the moment its owner goes
away. The rules below are how that works, and they're the part of Rust
that takes the longest to click - that's normal.
([Book: What Is Ownership?](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html))

- **Ownership, move** - assigning or passing a value usually *moves* it:
  the new place owns it, and the old name can't be used any more.
  `shift_selection` builds a shifted copy of the kept-vocals sections in
  `sections`, then `self.keep_sections = sections;` moves it into the
  app. After that line, `sections` is gone - the compiler won't let you
  touch it.
- **Borrowing, references (`&`, `&mut`)** - instead of moving a value,
  you can *lend* it. `&x` is a shared reference: look, don't touch, and
  any number can exist at once. `&mut x` is a mutable reference: you may
  change it, but only one can exist at a time, and no `&` alongside it.
  `vocals::mix_keep_ranges(sep: &Separation, ranges: &KeepRanges)` only
  reads its inputs, so it borrows them; `lyrics::shift_keep_sections`
  takes `&mut [KeepSection]` because it changes them.
  ([Book: References and Borrowing](https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html))
- **Borrow checker** - the part of the compiler that enforces those
  rules. It sometimes shapes code in ways that look odd at first. The
  timing table in `main.rs` is drawn while borrowing `self.lines`, so a
  button press in a row can't change `self.lines` right there. Instead
  it records what to do (`let mut retap_idx: Option<usize> = None;`,
  then `retap_idx = Some(i)` when Tap is clicked) and does it after the
  table is finished. You'll see this "remember now, change later"
  pattern a lot in GUI code.
- **`clone`** - an explicit, full copy. `mix_keep_ranges` starts with
  `sep.instrumental.clone()` because it must not change the original:
  other exports in the same run still need the untouched stem. Cloning
  big data costs time and memory, so in Rust you can see every place
  it happens.
- **Lifetime (`'a`)** - a label that tells the compiler how long a
  reference stays valid, so nothing can point at data that's already
  gone. `lyrics::TimedWord<'a>` holds `text: &'a str` - a word borrowed
  from its line's text - and the `'a` says a `TimedWord` can't outlive
  that line. Most of the time the compiler works lifetimes out itself
  and you never write them.
  ([Book: Lifetimes](https://doc.rust-lang.org/book/ch10-03-lifetime-syntax.html))

#### When things go wrong

- **Error handling with `?`** - put `?` after something that returns a
  `Result` (or `Option`) and it means: "if this worked, give me the
  value; if not, stop and return the error to my caller". In
  `ProjectFile::load_from_file`, `std::fs::read_to_string(path)
  .with_context(|| format!("failed to read {}", path.display()))?`
  reads the file, and if that fails, attaches a readable message and
  hands the error back. `anyhow` is the crate that provides
  `with_context`.
- **Panic, `unwrap`, `expect`** - a *panic* stops the program (or the
  current thread) because something happened that "can't happen".
  `.unwrap()` takes the value out of an `Option`/`Result` and panics if
  there isn't one; `.expect("message")` does the same with a message.
  They're fine in tests and for real impossibilities, but code that
  handles user files or downloads returns errors instead, so one bad
  file can't crash the app.
  ([Book: panic!](https://doc.rust-lang.org/book/ch09-01-unrecoverable-errors-with-panic.html))

#### Testing

- **Unit test, `#[test]`, `#[cfg(test)]`** - a unit test is a small
  function that checks one piece of code does what it should. It's
  marked `#[test]` and usually ends with `assert!`/`assert_eq!`. Tests
  live at the bottom of each file in a `mod tests` block marked
  `#[cfg(test)]` ("only compile this when testing"). Run them all with
  `cargo test`, or only some by name: `cargo test keep_ranges` runs
  every test with "keep_ranges" in its name. A test marked `#[ignore]`
  only runs when asked (`-- --ignored`) - used here for slow tests that
  need real ML models or `ffmpeg`.
  ([Book: Writing Tests](https://doc.rust-lang.org/book/ch11-01-writing-tests.html))

#### Doing several things at once

- **Thread** - a separate line of work that runs at the same time as the
  rest of the program. Slow jobs here - exporting, vocal separation,
  auto-align - run on their own thread (`std::thread::spawn(move ||
  { ... })`) so the window stays responsive. `move` hands the closure
  ownership of what it uses, since the thread may outlive the code that
  started it.
  ([Book: Threads](https://doc.rust-lang.org/book/ch16-01-threads.html))
- **`Arc`, `Mutex`, atomics** - how threads share data safely. `Arc`
  lets several owners share one value. `Mutex` ("mutual exclusion")
  makes sure only one thread uses the value at a time - the export's
  final result is an `Arc<Mutex<Option<...>>>`. An *atomic* like
  `AtomicU32` is a single number threads can update without a lock -
  the export's progress bar is an `Arc<AtomicU32>`. Rust's compiler
  refuses to build code that shares data between threads unsafely.
  ([Book: Shared-State Concurrency](https://doc.rust-lang.org/book/ch16-03-shared-state.html))

#### Design words this guide uses

- **Pure function / pure logic** - code whose output depends only on its
  inputs, and that changes nothing else (no files, screen, or network).
  Easy to test: same input, same answer. Most modules here are pure
  logic; `main.rs` is the exception - most of it draws the window, so
  it's checked by running the app rather than by tests.
  `lyrics::normalize_keep_sections` is a pure function.
- **Side effect** - anything a function does besides returning a value:
  writing a file, playing audio, drawing on screen, changing a variable
  outside itself.
- **State** - the data a program remembers from moment to moment. In
  this app, almost all of it lives in one struct, `KaraokeApp`.
- **Immediate-mode GUI, frame** - `egui`, the GUI library here, redraws
  the whole window whenever something may have changed: on every mouse
  move or key press, and continuously while a song plays or a job is
  running. Each redraw is a *frame*. Every frame, `KaraokeApp::ui` runs from top to bottom and describes the
  window from the current state - "draw a button here; was it
  clicked?". There are no saved widget objects; the code *is* the UI.
  (Audio also uses "frame" for a short slice of sound - context makes
  it clear which.)
- **Invariant** - a rule the code promises always holds. Example:
  `KaraokeApp::keep_sections` is always sorted by start time with no
  overlaps; every edit calls `lyrics::normalize_keep_sections` to keep
  it that way, so the timeline can rely on it.
- **Idempotent** - safe to do more than once; extra calls change
  nothing. `onnxrt::ensure_loaded` loads the ML runtime the first time
  and does nothing after that, so callers can call it every time.
- **Serialization, `serde`** - turning a value into text or bytes to
  save or send (*serialize*), and back again (*deserialize*). `serde`
  is the crate that does it; a `.abyzl` project file is the
  `ProjectFile` struct serialized as JSON. `#[serde(default)]` on a
  field means "if an older file doesn't have this, use the default" -
  how old projects keep opening after new features are added.
- **Snapshot, frame-diffing** - a *snapshot* is a saved copy of some
  state at one moment. Undo here works by *frame-diffing*: each frame
  the app compares a snapshot of the song against the one from the
  frame before, and when they differ, the old one becomes an undo step.
  See "Project files, undo/redo" in the `main.rs` chapter.
- **Fan-out** - how many places one change has to reach. "This fans out
  everywhere" means adding it touches many files.
- **Dead code** - code nothing calls. The compiler warns about it;
  `#[allow(dead_code)]` silences the warning where the code is kept on
  purpose (for example, only used by tests).

### Karaoke, audio and ML terms

- **CD+G (CDG)** - "Compact Disc + Graphics," a legacy format that encodes
  a simple graphics display as data hidden in an audio CD's subchannel.
  This app's `.cdg` export writes this exact byte format: a fixed
  300x216-pixel, 16-color display, played back by real karaoke machines
  and MP3+G/karaoke jukebox software.
- **Tile** - CD+G's smallest drawable unit: a fixed 6-pixel-wide,
  12-pixel-tall block. Every piece of text or graphics in a `.cdg` file is
  built from tiles - see `cdg.rs`/`font.rs`.
- **Palette / CLUT** - CD+G's Color Look-Up Table: 16 color slots (4 bits
  per RGB channel each), loaded in two 8-color halves. Every pixel in a
  tile picks one of the 16 by index, not by its own RGB value.
- **MP3+G** - The convention of pairing a `.cdg` file with an audio file of
  the same base name in the same folder (CD+G itself carries no audio) -
  what karaoke jukebox software expects to find.
- **STFT (Short-Time Fourier Transform)** - Splits an audio signal into
  short overlapping windows and runs a Fourier transform on each one,
  producing a time-by-frequency picture of the sound (a spectrogram).
  `stft.rs` implements this to match PyTorch's exact convention, since the
  ML models here were trained against spectra produced that specific way.
- **MDX(-Net)** - A neural network architecture for music source
  separation (splitting a mix into stems like "vocals" and
  "instrumental"). This app runs a pretrained MDX-Net model natively via
  ONNX Runtime - see `mdx.rs`/`vocals.rs`.
- **Forced alignment** - Given audio *and* the exact text being spoken/sung
  (no guessing what was said), finding *when* in the audio each word
  occurs. This app uses a CTC-based forced-alignment model - see
  `align.rs`/`ctc.rs`.
- **CTC (Connectionist Temporal Classification)** - A way of training and
  decoding speech models that doesn't require frame-by-frame-labeled
  training data; its forced-alignment variant (used here, not CTC's more
  common "decode unknown speech" use) finds the highest-probability way to
  align a *known* target text against per-frame model output.
- **ONNX / ONNX Runtime** - ONNX is an open, portable format for trained
  ML models; ONNX Runtime is the engine that actually runs one. This app
  loads ONNX Runtime as a shared library at runtime (`onnxrt.rs`) and runs
  real pretrained models through it (`mdx.rs`, `align.rs`) - no Python, no
  separate install.
- **Hann window** - A smooth, bell-shaped weighting curve applied to each
  STFT frame before transforming it, which avoids the sharp artifacts a
  hard-edged (unweighted) frame would introduce.
- **Overlap-add / NOLA** - The standard way to reconstruct a continuous
  signal from overlapping windowed frames (the *inverse* STFT): each
  frame's samples are added into their overlapping position, then
  normalized by the overlap-added *squared* window (the NOLA, "nonzero
  overlap-add," formula) rather than divided by a simple count.
- **Vocab / blank token / word-delimiter token** - A CTC model's vocabulary
  maps each character it recognizes to a numeric ID, plus two special IDs:
  a "blank" (meaning "no new character emitted this frame," the mechanism
  that lets CTC align a long audio clip to a much shorter text) and a
  word-delimiter (how the model represents the pause between words in
  continuous speech).
- **Trellis** - The dynamic-programming grid `ctc.rs`'s forced-alignment
  algorithm builds: one axis is time (audio frames), the other is position
  in the target text, and each cell holds the best-probability path to
  that point - the standard structure behind "align this exact text to
  this exact audio."
- **"Sing end" / wipe fraction** - This app's own terms, not DSP jargon:
  `sing_end` is when a line's estimated/actual singing finishes (which can
  be well before its on-screen `end`, if there's a musical break after
  it); "wipe fraction" is how far the karaoke color-wipe has progressed
  across a line's text at a given moment, 0.0 to 1.0.
- **Countdown window** - The `(start, end)` time range during which this
  app's "get ready" countdown dots should be visible, computed by
  `lyrics::countdown_window` whenever a gap between lines is long enough
  to warrant one.
- **Kept vocals / keep section** - A stretch of the song where vocal
  removal leaves the original voice in (a spoken outro, a sample). Either
  a whole lyric line (`LyricLine::keep_vocals`) or a free-form
  `lyrics::KeepSection` saved with the project. Export pads, merges and
  fades them (`vocals::KeepRanges`, `vocals::mix_keep_ranges`).
- **KJ (karaoke jockey)** - The person running a karaoke night: they
  take requests, call singers up and play the songs. Host mode is the
  KJ's tool, and the phone page says "the KJ" to guests.
- **Rotation** - The order singers take turns in. `host/rotation.rs`
  works it out; "round robin" means everyone sings once before anyone
  sings twice.
- **Relay** - A server that passes messages between two parties that
  can't reach each other directly. Host mode's relay (`relay/`) connects
  guests' phones to the host's computer without either needing to accept
  incoming connections.
- **WebSocket** - A connection between a browser (or app) and a server
  that stays open, so either side can send a message at any time, unlike
  a normal web request where only the browser asks.
- **End-to-end encryption** - Encrypting messages so only the two ends
  (here, the host's app and the guests' phones) can read them, not the
  server passing them along. `host/e2e.rs` uses AES-256-GCM, which also
  detects any change to a message (the *tag*).
- **Durable Object** - A Cloudflare feature: a small JavaScript object
  that lives in one place, found by name, so every connection to one
  karaoke room reaches the same object.
- **DNS rebinding** - A trick where a web page makes its own name point
  at another computer's address, so the visitor's browser sends that
  computer requests the page can read. Checking that each request's
  `Host` header is the server's own address stops it; `host/local.rs`
  does.

## Start Here: Your First Rust File

This chapter reads one complete file from this app, top to bottom, and
explains every line. Then you'll break it on purpose to see how Rust and
the tests catch mistakes. By the end you'll have read a real,
working part of the app, and every other file uses the same building
blocks, just more of them.

The file is `src/recent.rs`. Open it in your editor alongside this
chapter. It's 141 lines, and it does one thing you can see in the app:
the **🕘 Recent** menu in the top bar, which lists the projects and
audio files you opened most recently. If a word below is new to you,
look it up in [Programming and Rust terms](#programming-and-rust-terms).

### 1. What the file is for

```rust
//! A small persisted "recently used files" list, so re-opening something
//! you worked on yesterday doesn't mean hunting through a file picker
//! again. ...
```

Lines starting with `//!` describe the whole file. Almost every file in
this app starts this way, so reading the top few lines is always a good
first step. "Persisted" means saved to disk, so the list is still there
the next time you open the app.

### 2. Bringing in tools from elsewhere

```rust
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
```

Each `use` line makes names from another crate or module available here
by their short name.

- `anyhow` gives a simple `Result` type for errors, and `Context` lets
  you attach a readable message to an error.
- `serde` turns Rust values into text (here, JSON) and back.
- `std` is Rust's standard library, built into every Rust program.
  `PathBuf` is a file path you own; `Path` is a borrowed view of one,
  the same owned/borrowed pair as `String` and `&str`.

### 3. Fixed values

```rust
const MAX_ENTRIES: usize = 8;
const RECENT_FILENAME: &str = "recent-files.json";
```

Two constants. The list keeps at most 8 entries, and it's saved in a
file called `recent-files.json`. Giving these names, instead of typing
`8` wherever it's needed, means changing the limit is a one-line edit,
and the tests can use the same name.

### 4. The data

```rust
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct RecentFiles {
    pub projects: Vec<PathBuf>,
    pub audio: Vec<PathBuf>,
}
```

A struct with two lists of file paths: one for projects, one for audio.
The `#[derive(...)]` line asks the compiler to write four abilities for
you:

- `Default` - an empty `RecentFiles` (both lists empty), made with
  `RecentFiles::default()`.
- `Clone` - a full copy can be made with `.clone()`.
- `Serialize` / `Deserialize` - `serde` can save it as JSON and load it
  back. On disk the file looks like
  `{ "projects": ["/home/you/song.abyzl"], "audio": [] }`.

`pub` means `main.rs` can use the struct and read its fields.

### 5. A small helper that might have no answer

```rust
fn recent_path(app_id: &str) -> Option<PathBuf> {
    Some(eframe::storage_dir(app_id)?.join(RECENT_FILENAME))
}
```

This works out where the file lives. `eframe::storage_dir` asks the
operating system for this app's data folder. It returns an `Option`,
because a computer might not have one. The `?` means "if that was
`None`, return `None` from this function right now". Otherwise it gives
the folder, `.join` adds the file name to it, and `Some(...)` wraps the
result back up. The return type `Option<PathBuf>` tells every caller
that it, too, must handle "no answer".

No `pub` here: this is private, used only inside `recent.rs`.

### 6. Loading, and giving up gracefully

```rust
pub fn load(app_id: &str) -> RecentFiles {
    let Some(path) = recent_path(app_id) else {
        return RecentFiles::default();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return RecentFiles::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}
```

Read it as three steps, each with a way out:

1. Find the file's path. `let Some(path) = ... else { ... }` gets the
   path out of the `Option`, or returns an empty list if there isn't
   one.
2. Read the file's text. `std::fs::read_to_string` returns a `Result`,
   because reading can fail (the very first time you run the app, the
   file doesn't exist yet). Same pattern: get the text, or return an
   empty list.
3. Turn the JSON text into a `RecentFiles`. If the file is damaged,
   `unwrap_or_default()` uses an empty list instead.

Notice the last line has no `;` and no `return`. In Rust, the last
expression in a function *is* its return value.

Why never report an error here? The doc comment above `load` explains:
a broken recent-files list isn't worth bothering the user about.
Starting with an empty list is fine. Deciding what deserves an error
message, and what can quietly recover, is a real design choice you'll
see all over this codebase.

### 7. Saving, where errors do matter

```rust
fn save(app_id: &str, recent: &RecentFiles) -> Result<()> {
    let path = recent_path(app_id).context("no data directory available")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(recent).context("failed to serialize recent files")?;
    std::fs::write(&path, json).with_context(|| format!("failed to write {}", path.display()))
}
```

This one returns `Result<()>`: either `Ok(())` ("it worked, and there's
nothing to give back") or an error explaining what went wrong.

- `recent: &RecentFiles` *borrows* the list. `save` only needs to read
  it, so it doesn't take ownership, and the caller keeps it.
- `.context("...")?` turns a missing value or a failure into an error
  with a message, and `?` returns it straight away.
- `if let Some(parent) = path.parent()` makes sure the folder exists
  before writing into it.
- `with_context(|| format!(...))` is like `context`, but the message is
  built by a closure (`|| ...`), so the `format!` work only happens if
  there actually is an error.
- The last line writes the file. Its `Result` is the function's return
  value, again with no `;`.

### 8. The core logic: three lines

```rust
fn push_front(list: &mut Vec<PathBuf>, path: PathBuf) {
    list.retain(|p| p != &path);
    list.insert(0, path);
    list.truncate(MAX_ENTRIES);
}
```

This is what actually makes it a "most recent first" list.

- `list: &mut Vec<PathBuf>` borrows the list *mutably*: this function
  is allowed to change the caller's list.
- `path: PathBuf` (no `&`) takes ownership of the new path, because it's
  going to be stored in the list.
- `retain` keeps only the items the closure says yes to. `|p| p !=
  &path` says "keep every path that isn't this one", which removes an
  older copy of it, so the list never shows the same file twice.
- `insert(0, path)` puts it at the front. This *moves* `path` into the
  list; after this line, `path` can't be used any more.
- `truncate(MAX_ENTRIES)` drops anything past the 8th entry.

Because it doesn't touch files or the screen, this is a *pure* function,
which makes it easy to test (see step 10).

### 9. The public functions `main.rs` calls

```rust
pub fn record_project(app_id: &str, path: &Path) {
    let mut recent = load(app_id);
    push_front(&mut recent.projects, path.to_path_buf());
    let _ = save(app_id, &recent);
}
```

Load the list, move this project to the front, save it. Line by line:

- `let mut recent` - `mut` because the next line changes it.
- `path.to_path_buf()` turns the borrowed `&Path` into an owned
  `PathBuf`, which is what `push_front` needs to store it.
- `let _ = save(...)` - `save` returns a `Result`, and Rust warns if you
  ignore one. `let _ =` says "I'm ignoring this on purpose". The doc
  comment explains why: failing to update the recent list shouldn't
  interrupt saving or opening your actual project.

`record_audio` is the same, for the audio list.

**Where `main.rs` uses this file**: `recent::load(APP_ID)` when the app
starts; `recent::record_project(...)` after a project is opened or
saved; `recent::record_audio(...)` after audio loads; and the
**🕘 Recent** menu (search `main.rs` for `menu_button("🕘 Recent"`)
draws one button per path in `self.recent_files.projects` and
`self.recent_files.audio`. That's the whole feature: one small module
for the logic, a few lines in `main.rs` to show it. Most features in
this app are built the same way.

### 10. The tests

At the bottom, inside `#[cfg(test)] mod tests { ... }`, are four tests.
`use super::*;` brings in everything from the file above, including the
private `push_front`. Here's the first:

```rust
#[test]
fn push_front_dedupes_and_moves_to_front() {
    let mut list = vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
    push_front(&mut list, PathBuf::from("b"));
    assert_eq!(
        list,
        vec![PathBuf::from("b"), PathBuf::from("a"), PathBuf::from("c")]
    );
}
```

Make a list `a, b, c`. Open `b` again. Check the list is now `b, a, c`:
`b` moved to the front and wasn't duplicated. `assert_eq!` fails the
test if the two values differ.

The other tests check the 8-entry limit, and that saving and loading a
real file works. Those two use a made-up app id (`test_app_id`) so they
never touch your real recent-files list, and clean up after
themselves.

Run just this file's tests:

```bash
cargo test recent::
```

You should see four lines ending in `ok`, and
`test result: ok. 4 passed`.

### 11. Try it: break it on purpose

The best way to learn what the compiler and tests do for you is to see
them catch a mistake. Each change below takes one edit. Undo it when
you're done, with your editor's undo or `git checkout src/recent.rs`.

**Let the compiler catch a mistake.** In `record_project`, change
`let mut recent` to `let recent` and run `cargo build`:

```
error[E0596]: cannot borrow `recent.projects` as mutable, as `recent` is not declared as mutable
  --> src/recent.rs:63:16
   |
63 |     push_front(&mut recent.projects, path.to_path_buf());
   |                ^^^^^^^^^^^^^^^^^^^^ cannot borrow as mutable
   |
help: consider changing this to be mutable
   |
62 |     let mut recent = load(app_id);
   |         +++
```

The compiler points at the exact line, explains the problem in plain
words, and shows the fix (`+++` marks what to add). Rust's error
messages are famously helpful, so read them all the way through. For a
longer explanation of any error code, run `rustc --explain E0596`.

**Let a test catch a mistake.** Put `let mut recent` back. Now delete
the `list.retain(|p| p != &path);` line from `push_front` and run
`cargo test recent::`. It still compiles - this is a logic mistake, not
a language one - but one test fails:

```
test recent::tests::push_front_dedupes_and_moves_to_front ... FAILED
...
assertion `left == right` failed
  left: ["b", "a", "b", "c"]
 right: ["b", "a", "c"]
```

`left` is what the code produced; `right` is what the test expected.
Without `retain`, the old `b` was never removed, so it shows up twice.
This is exactly the kind of bug that would otherwise reach users as a
Recent menu listing the same file twice. Put the line back and run the
tests again to see them all pass.

**Change some behaviour.** Change `MAX_ENTRIES` to `3`, run `cargo run`,
and open a few projects or audio files: the Recent menu now stops at
three. Run `cargo test recent::` too - the tests still pass, because
they use `MAX_ENTRIES` rather than the number `8`. That's the payoff
from step 3.

### Where to go next

- Read `onboarding.rs` (about 90 lines). It saves a single "has the user
  accepted the disclaimer?" flag, using the same patterns as
  `recent.rs`, so it should feel familiar already.
- Then `timeline.rs`, the math behind the fine-tuning timeline: pure
  functions and lots of tests, with no files or GUI involved.
- [Rust Concepts Used Here](#rust-concepts-used-here) lists more
  patterns, with where each appears in the codebase.
- When you're ready to make a real change, try
  the step-by-step [Practice Exercises](#practice-exercises) - the
  first one adds a test to `recent.rs`.

## App Core: `main.rs`

**Purpose.** `main.rs` is the app's window: the GUI. It has four jobs:

- It holds all of the app's state while it runs: the song, the lyrics,
  the settings, what's selected.
- It draws the whole window, every frame.
- It connects every button, shortcut and drag to the code in other
  files that does the actual work.
- It contains the three most complex parts of the interface: the live
  preview, the fine-tuning timeline, and the timing table.

Nothing else in the app calls into `main.rs`. It sits at the top: it
uses almost every other module, and the only thing that calls it is
`fn main()` at the very bottom of the file, which starts the app.

At over 12,000 lines it's by far the largest file, and it works
differently from the rest. The other modules are *pure logic*: no GUI
code, and thoroughly unit-tested (see `ARCHITECTURE.md`'s "Testing
strategy"). `main.rs` is mostly GUI code, which is checked by running
the app rather than by `cargo test`. Its tests, at the bottom of the
file, cover:

- small functions moved out of the GUI code so that they *could* be
  tested, such as `apply_row_selection_click`,
  `parse_artist_title_from_filename`, `sanitize_export_base_name`,
  `timeline_cursor_icon` and `line_statuses`;
- `run_export` and `run_batch_export`, run on real project files.

**Tip for reading it:** don't start at the top. Search for something
you can see in the app - a button's label, a keyboard shortcut - and
follow it from there. The
[Suggested Reading Order](#suggested-reading-order) has two features to
start with.

### The `KaraokeApp` struct

One big struct, `KaraokeApp`, holds *all* of the app's state while it
runs. There's no separate "model" object: `main.rs` keeps the data and
the widgets that edit it together. The table groups its fields by what
they're for. (The struct itself isn't in exactly this order, but it's
close.)

| Group | Fields (representative, not exhaustive) | Notes |
|---|---|---|
| Audio & project identity | `audio`, `lyrics_raw`, `lines`, `keep_sections`, `current_project_path`, `title`, `artist` | `lines: Vec<lyrics::LyricLine>` is the actual song data - everything else is either derived from it or metadata about it. `keep_sections` (free-form kept-vocals sections) is always kept sorted and non-overlapping by `lyrics::normalize_keep_sections` |
| Crash recovery / save state | `pending_recovery`, `last_autosave`, `last_saved_snapshot` | `last_saved_snapshot` is compared against a freshly-built `to_project_file()` every time `has_unsaved_changes()` is asked |
| Tapping | `next_untimed`, `tap_phase`, `word_tap_line`, `word_tap_mode` | drives the "Tap next line" button/Space key and the per-word fine-tune panel |
| Timing table UI | `start_edit`, `end_edit`, `selected_lines`, `selection_anchor`, `compact_timing_table` | `start_edit`/`end_edit` hold in-progress typed text separately from the committed value - see "Gotchas" below |
| Colors | `color_bg`, `color_male_unsung`, `color_male_highlight`, ... (one `egui::Color32` pair per `Singer` variant, plus background/preview/title/artist), `color_preset` | `color_preset` is cosmetic only - it remembers which preset button was last clicked, for the dropdown's own display, and doesn't stay "locked in" against manual edits |
| Video/background/font | `video_resolution`, `video_codec`, `show_credit_line`, `background`, `background_fit`, `background_dim`, `background_preview`, `selected_font_family`, `font_list`, `font_bytes`, `font_load_error`, `installed_egui_font` | `background_preview`'s inner `Option<TextureHandle>` being `None` specifically means "tried and failed," distinct from the outer `Option` being `None` ("nothing selected") |
| Export dialog | `export_cdg`, `export_lrc`, `export_ultrastar`, `export_video`, `export_instrumental`, `export_vocals`, `lrc_enhanced_words`, `export_folder`, `export_base_name`, `instrumental_format`, `combined_export` | session-only - reset to defaults by `apply_project_file`, *not* part of `project::ProjectFile` |
| Timeline widget | `timeline_view`, `timeline_drag`, `timeline_snap`, `waveform`, `waveform_job`, `keep_mark_start` | `timeline_view: timeline::View` is the only timeline state that's pure/testable; drag interaction lives here. `keep_mark_start` is where a kept-vocals section being marked with K began (session-only) |
| Auto-align | `align_language`, `align_vocal_model`, `align_job` | |
| Undo/redo | `undo_stack`, `redo_stack`, `undo_last_observed`, `undo_pending_baseline` | see "Undo/redo" below - this is a frame-diffing scheme, not a command pattern |
| Codex/onboarding | `codex_open`, `codex_selected`, `codex_cache`, `show_disclaimer_modal` | |

**Supporting types**, defined just above or around `KaraokeApp`:

- `WordTapMode` / `TapPhase` - which timestamp a click/Space press sets next.
- `PendingUnsavedAction` - `NewProject` or `LoadProject(PathBuf)`, held while `draw_unsaved_action_confirm_prompt` waits for the user to decide.
- `TimelineDragTarget` (`Line`, `Word(usize)`, or `KeepSection` - then `TimelineDrag::line_idx` indexes `keep_sections`, not `lines`) and `TimelineDrag` (which line/word/section, plus a `timeline::DragSession`) - captured once at drag start and resolved fresh from the *original* pointer position every frame (not accumulated deltas - see Gotchas).
- `InstrumentalFormat`, `ColorPreset` - small UI-facing enums with a `label()`/lookup method each, the same shape `lyrics::Singer`/`video::Resolution` use.
- `ExportOutcome`, `CombinedExportHandle`, `UndoSnapshot`, `WaveformJob`, `FontListJob`, `AlignOutcome`/`AlignJobResult`/`AlignJob` - background-job plumbing, see "The background-job pattern" below.

### App lifecycle

- **`KaraokeApp::new()`** - builds every field's starting value, opens the
  default audio output device (`AudioPlayer::new()`), reads the
  crash-recovery autosave (`project::read_autosave`) into
  `pending_recovery`, loads the recent-files list, checks the onboarding
  flag, and kicks off the one-time background font enumeration
  (`start_font_list_job`). Called both by `main()` on real startup *and*
  by `start_new_project()` to reset everything at once (see Gotchas).
- **`ui(&mut self, ui, _frame)`** (the `eframe::App` trait's one
  required method - called `update` before egui 0.37, with a `ctx` instead
  of a root `ui`; it still grabs `ctx` from `ui.ctx()` first thing, and
  only the panels are shown inside `ui`) - runs once per frame. ~1,700 lines, almost entirely
  inline UI layout rather than factored into helper methods (see "Why
  `ui` is so long" below). Its rough shape, top to bottom:
  1. **Early-exit modal states** - if `pending_recovery`/`show_quit_confirm`/
     `pending_unsaved_action` is set, draw *only* that prompt and `return`
     immediately - nothing else in the frame runs until it's resolved.
  2. **Housekeeping** - handle dropped files, fire the periodic autosave
     if due, poll every background job (`poll_combined_export`,
     `poll_waveform_job`, `poll_align_job`, `poll_font_list_job`), load/
     install the custom lyric font if needed.
  3. **Keyboard shortcuts** - Ctrl+S/Ctrl+Shift+S always active; Space/
     arrow keys/Ctrl+Z/Ctrl+Shift+Z/M/F/D/S gated behind `!typing` (no
     text field focused) and (for undo/redo) no timeline drag in progress.
  4. **Top panel** - title, transport controls, seek bar, title/artist
     fields.
  5. `draw_export_dialog`, `draw_codex`, `draw_disclaimer_modal` (each a
     no-op unless its own `show_*`/`*_open` flag is set).
  6. **Bottom panel** - export/auto-align buttons and progress bars.
  7. **Bottom timeline panel** - calls `draw_timeline`.
  8. **Left side panel** ("lyrics_panel") - the paste box and tap-along
     controls.
  9. **Right side panel** ("colors_preview_panel") - live preview
     (`draw_preview`), color grid, background picker, font picker, timing
     settings sliders.
  10. **Central panel** - the per-word fine-tune strip (if a line is
      selected) and the timing table (two side-by-side `egui::Grid`s).
  11. `self.track_undo_history(gesture_active)` - always called last.
- **`on_exit`** - if a recovery prompt was showing unanswered, leave the
  autosave alone; otherwise clear it only if there are no unsaved changes.
- **`main()`** - sets a 1350×800 default window size and hands
  `KaraokeApp::new()` to `eframe::run_native`. `APP_ID` ("Abyssal CDG
  Creator") is the one constant shared between the window title and every
  `eframe::storage_dir`/autosave/recent-files lookup.

### Project files, undo/redo, and the unsaved-changes guard

- **`to_project_file()`** / **`apply_project_file()`** are the *only* two
  places that convert between live `KaraokeApp` state and
  `project::ProjectFile` - "Save Project," "Load Project…," crash
  recovery, and the periodic autosave all funnel through these two, so
  there's exactly one place to fix if a field is ever missing from a
  save/load round trip. `apply_project_file` also resets every bit of
  *session-only* state that doesn't belong to the project itself (timeline
  zoom, in-progress text edits, the export dialog's checkboxes, undo
  history) - see Gotchas for why this matters.
- **`has_unsaved_changes()`** - `true` if there's any content at all
  (lines or loaded audio) *and* a fresh `to_project_file()` doesn't equal
  `last_saved_snapshot`. Drives both the window-close interception and
  whether `on_exit` keeps the crash-recovery autosave around.
- **Undo/redo** (`undo_stack`/`redo_stack`, both `VecDeque<UndoSnapshot>`,
  capped at `UNDO_HISTORY_LIMIT` = 100) is a **frame-diffing** scheme, not
  a command pattern: `track_undo_history(gesture_active)` runs once per
  frame and compares a fresh `undo_snapshot()` (just `lyrics_raw`,
  `lines`, `title`, `artist`, `keep_sections` - deliberately narrower
  than a full `ProjectFile`) against what was observed last frame. The
  moment they differ, it remembers the *previous* value as a pending
  baseline; once `gesture_active` goes false (no timeline drag, no
  widget being dragged - e.g. a `DragValue` - no focused text field, no
  half-tapped line in Words mode),
  that baseline is pushed onto `undo_stack` as one step - so a multi-frame
  drag or a whole typing session collapses into a single undo, and no
  individual tap/drag/nudge call site needs to know undo exists at all.
  `apply_undo_snapshot`/`apply_project_file` both reset
  `undo_last_observed` afterward so the restoration itself is never
  mistaken for a new edit.
- **Save/load/new-project flow**: `request_project_load`/
  `request_new_project` check `has_unsaved_changes()` first - if there's
  something at risk, the action is stashed in `pending_unsaved_action` and
  `draw_unsaved_action_confirm_prompt` takes over the whole frame (see
  lifecycle step 1) instead of running immediately. `save_project` writes
  straight back to `current_project_path` if there is one, else falls
  back to `save_project_as_dialog`. `start_new_project` is
  `project::clear_autosave(APP_ID)` followed by `*self = KaraokeApp::new()`
  - see Gotchas for why clearing the autosave first matters.

### Lyrics in: paste, import, drag-and-drop

- **`parse_lyrics()`** - runs `lyrics::merge_reparsed_lyrics` against the
  paste box's current text, which is what lets editing a typo *not* wipe
  existing timing (see the Data Model chapter for how the merge itself
  works).
- **`load_lyrics_file(path)`** - reads the file, calls
  `formats::detect_format` then the matching importer
  (`import_lrc`/`import_ultrastar`/`import_kok`/`import_plain_text`), and
  rebuilds `lyrics_raw` from the result so the paste box stays consistent
  with whatever just got imported.
- **`handle_dropped_files(ctx)`** - routes each dropped file by extension
  to `load_audio`, `load_lyrics_file`, or `request_project_load` (`.abyzl`)
  - multiple files dropped together are each routed independently.

### Tapping, keyboard shortcuts, and the per-word panel

- **`tap_next()`** - the Space-key/button handler while any line still
  needs timing: sets `next_untimed`'s start or end (alternating via
  `tap_phase`) from the live playback position, validated through
  `lyrics::check_start_change`/`check_end_change` first. Once every line
  has both, Space switches to driving playback instead
  (`toggle_play_pause`) - checked in `ui`, not in `tap_next` itself.
- **Words tap mode** (`prefs.word_tap_mode`) replaces that alternation
  with one held key per timing unit: `word_pass_press` (fresh Space press
  or the big button going down) calls `lyrics::word_tap_down` for
  `word_pass_cursor`, and the release - Space no longer down *in the
  window it was pressed in* (`word_pass_held` remembers the viewport) and
  the button not held - calls `word_pass_release` ->
  `lyrics::word_tap_up` + `advance_word_cursor`. `word_pass_mid_line`
  keeps a half-tapped line as one undo gesture; `redo_word_pass_line`
  (Enter) restarts the line and seeks 2s before it.
- **`fresh_press(events, key)`** - every one-shot shortcut (Space, Enter,
  L, K, M/F/D/S/B, ?, F1, Ctrl+S/E) checks this instead of egui's
  `key_pressed`, which also counts the OS's auto-repeat presses of a
  held key - holding Space used to fire extra taps.
- **`recompute_next_untimed()`** - finds the first line still missing a
  start, called after *any* operation that could change which lines are
  timed (parsing, importing, undo/redo, loading a project).
- **`audition_seek(near_time)`** - rewinds playback
  `AUDITION_REWIND_SECS` (2s) before a just-corrected timestamp, called by
  every "I just set/dragged/nudged a time" path so you can immediately
  hear whether it landed right.
- **`assign_singer_to_current_line(singer)`** - the M/F/D/S shortcut
  handler.
- **`mark_keep_point()`** - the K shortcut and the "Mark start / Mark
  end" button: the first press stores the playback position in
  `keep_mark_start`, the second calls `lyrics::add_keep_section` with
  both (either order; merged into any section it overlaps).
- **`shift_selection(delta)`** - Shift+, / Shift+. and the toolbar's
  ◀ Earlier / Later ▶. With *every* line selected it's a whole-song
  shift, so `keep_sections` move too (`lyrics::shift_keep_sections`,
  checked before anything moves so a refusal changes nothing).
- The per-word fine-tune strip (inline in `ui`'s central panel, not
  its own function) shows one clickable button per word of
  `self.lines[word_tap_line]`, colored green/blue/teal for manual
  start/end/both - clicking calls `tap_word_start`/`tap_word_end`.

### The timing table

Also inline in `ui`'s central panel (there is no `draw_timing_table`
function - see "Why `ui` is so long"), built from **two
side-by-side `egui::Grid`s sharing one vertical `ScrollArea`**:
`lines_grid_sticky` (just the row-selection checkboxes, in their own
fixed-width column) and `lines_grid_rest` (Start/Lyric/End/Singer/
Countdown/Keep vocals/action columns - `.num_columns(10)`, so a new cell
must be nested inside an existing one or the column count bumped -
inside its *own* horizontal `ScrollArea`) - so
the checkbox column stays visible no matter how far right you've scrolled
to reach the later columns, while both grids' rows still scroll
vertically in lockstep. Clicking a checkbox records a
`(line_idx, shift, cmd)` triple for `apply_row_selection_click` (one of
the few pure, unit-tested free functions in this file) to resolve
afterward.

### The fine-tuning timeline widget

`draw_timeline` is hand-rolled immediate-mode drawing (`ui.painter_at`,
manual rects) on top of `timeline.rs`'s pure math - it does *not* use any
egui layout widget for the bubbles themselves. Per frame: compute
`resolved_with_indices()`, draw the time ruler and waveform backdrop,
then one rect per timed line (clipped if off-screen), each wired to
`ui.interact` for click/drag with its own stable `Id` (`("timeline_bubble",
orig_idx)`). A drag start captures a `TimelineDrag` (line/word index +
`timeline::DragSession`); every subsequent frame of that same drag calls
`DragSession::resolve` against the pointer's *current* position relative
to where the drag *started*, never accumulating per-frame deltas (see
Gotchas for why). Releasing the drag writes the resolved value(s) back
into the exact same `LyricLine` fields tapping and the timing table use,
then calls `audition_seek`.

Along the bottom, `draw_keep_section_row` draws the **Kept vocals** row:
one bar per free-form `KeepSection`, using the same `DragSession` math
(body/edge drags, start snapping to onsets) with neighbouring sections as
the bounds. Empty row space is its own `ui.interact` *under* the bars:
a click seeks, a drag inserts a new section and starts a right-edge drag
on it. Because that drag began on the row rather than a bar, section
drags are resolved from the pointer position and ended on
`!primary_down()` in one place, whichever widget they started on, then
`normalize_keep_sections` runs. Flagged lines (`keep_vocals`) get a teal
strip along their own bubble instead, showing the padded kept span.
`draw_keep_section_controls` (above the timeline) holds the Mark button
and the editable section list.

### Colors, background, and fonts

- **`palette()`** / **`video_palette()`** convert the live `egui::Color32`
  fields into `export::Palette` (CDG's 4-bit-per-channel colors, via
  `cdg_from_color32`) and `video::VideoPalette` (full 8-bit, via a local
  closure) respectively - two different color representations for the two
  renderers, both derived from the *same* `egui::Color32` source fields
  every frame, never stored twice.
- **`apply_color_preset(preset)`** - sets all 13 colors at once from
  `ColorPreset::palette()`, and only *also* sets a font if
  `preset.default_font()` returns one (only "Abyssal" does, defaulting to
  "Nosifer") - a one-time action, not a persistent mode; manually tweaking
  one color afterward doesn't un-apply or re-lock anything.
- **`ensure_background_preview`** decodes/extracts a background image's
  or video's poster frame into a cached `egui::TextureHandle`, keyed
  against `(Background, BackgroundFit, Color32)` so it's rebuilt only when
  one of those three actually changes - not every frame.
- **`ensure_font_loaded`** / **`ensure_egui_font_installed`** are a
  two-step pipeline: the first loads raw font bytes from disk/bundled
  fonts (`fonts::load_family_bytes`) into `font_bytes`, cached until
  `selected_font_family` changes; the second registers those bytes with
  egui's own font system (`ctx.set_fonts`) only when the *installed* name
  actually differs from the target - `set_fonts` rebuilds the whole font
  atlas, so this guards against doing that every frame.

### The background-job pattern

Every slow operation (vocal separation + combined export, waveform
decoding, system-font enumeration, auto-align) follows the *same* shape,
first described in `ARCHITECTURE.md`'s "Threading" section and worth
seeing concretely once:

1. A `start_*` method spawns `std::thread::spawn`, moving owned copies of
   everything the thread needs (never a `&self` reference - the thread
   outlives the frame that started it).
2. Progress reports through an `Arc<AtomicU32>` (0..=1000, tenths of a
   percent) the thread stores into and the main thread reads every frame.
3. The final result reports through an `Arc<Mutex<Option<T>>>` - `None`
   while running, `Some` exactly once when done.
4. A `poll_*` method, called every frame from `ui`, locks the mutex,
   `.take()`s the result if present (applying it to `self` and clearing
   the job), and returns `true` while still in progress so the caller
   knows to `ctx.request_repaint()` (otherwise the UI would only update on
   the next *user-driven* repaint, not when a background thread finishes).

`start_combined_export`/`poll_combined_export` (covering any mix of
`.cdg`/`.lrc`/UltraStar/`.mp4`/instrumental/vocals output) and
`start_word_alignment`/`poll_align_job` (vocal isolation, then one
`align::Aligner::align_line` call per already-timed multi-word line) are
the two most involved examples - both report one combined progress value
across multiple internal phases, and both let individual outputs/lines
fail independently without aborting the rest of the run.

The export work itself is a free function, `run_export(inputs, options,
folder, base, progress)`, not a `KaraokeApp` method: `ExportInputs` is
everything about one song (lines, colors as `ExportColors`, video/timing
settings, font bytes, audio path/length) and `ExportOptions` is the export
dialog's checkboxes. `start_combined_export` builds the inputs from the
open project (`export_inputs`); batch export (`run_batch_export`) builds
them straight from each `.abyzl` file (`ExportInputs::from_project`, which
also runs the legacy-backing migration) without loading it into the app,
so the open project is never touched. `ExportColors::from_project` holds
the project-file color fallbacks, shared with `apply_project_file`.

### Non-obvious design decisions, invariants, and gotchas

- **Why `ui` is so long.** Unlike the small, well-factored `draw_*`
  helpers for self-contained *windows* (`draw_export_dialog`,
  `draw_codex`, the three confirmation prompts), the timing table, the
  color grid, the background/font panels, and the per-word strip are all
  written directly inline inside `ui`'s panel closures rather than
  pulled into their own methods - there's no `draw_timing_table` or
  `draw_color_panel`. This isn't an oversight to "fix": each of those
  pieces reads and writes many `self` fields interleaved with the layout
  code, and egui's closure-heavy API makes extracting a sub-piece require
  either passing a long list of `&mut` fields individually or restructuring
  around a sub-struct - a real refactor, not a free one. Worth knowing so
  you don't go looking for a method that doesn't exist.
- **Deferred mutation inside the timing table's loop.** The per-row loop
  can't call `self.tap_word_start(...)` (or similar) *while* also reading
  `self.lines[i]` for that same row - that would need two overlapping
  borrows of `self`. Instead, the loop collects what *would* happen into
  local `Option`s (`retap_idx`, `commit_start`, `selection_click`, ...)
  and applies them in a second pass after the loop ends. This pattern
  (collect intents during layout, apply them afterward) recurs anywhere
  in `main.rs` that needs to mutate `self` from inside a loop over
  `self`'s own data.
- **Timeline drags resolve from the original pointer position, every
  frame** - never by accumulating per-frame deltas. `TimelineDrag`
  captures the pointer position and original start/end *once*, at drag
  start; `DragSession::resolve(current_pointer_x, ...)` is then called
  fresh each frame with that same origin. Accumulating deltas frame-to-
  frame would drift under egui's own pixel rounding over a long drag -
  resolving from a fixed origin can't drift, by construction.
- **`drag_started()`, not `interact_pointer_pos()`, when starting a
  timeline drag.** egui only recognizes a drag once the pointer has moved
  past its own click-vs-drag threshold (6px, egui 0.28 through 0.37) - by the
  time `drag_started()` fires, `interact_pointer_pos()` already reflects
  a position shifted a few pixels from where the drag *actually* began.
  `draw_timeline` captures the position at `drag_started()` time via a
  different path to avoid baking in that offset (see the code's own
  comment at that exact call site for the precise mechanism).
- **Three parallel color representations, one source of truth.**
  `egui::Color32` (live UI state) is the only one actually stored on
  `self`; `cdg::CdgColor` (4-bit, for `.cdg`) and `video::Rgb8` (8-bit,
  for `.mp4`) are derived fresh every time `palette()`/`video_palette()`
  are called, and `project::RgbColor` (a plain 8-bit struct with no
  `egui` dependency, for JSON serialization) is derived only at
  save/load time via `rgb_color_from_color32`/`color32_from_rgb_color`.
  Never written back the other way except through those conversions.
- **`start_new_project` clears the autosave *before* resetting state, not
  after.** `*self = KaraokeApp::new()` itself re-reads whatever's in the
  autosave slot into the fresh `pending_recovery` field - if the clear
  happened second (or not at all), a "New Project" click right after an
  explicit save would immediately show a false "Recover previous
  session?" prompt, because the periodic 30-second autosave (which "Save
  Project" never touches - it writes a completely different file) would
  still be sitting there. This was a real, reported-and-fixed bug in this
  app's own history, not a hypothetical - see `start_new_project`'s own
  doc comment for the full explanation.
- **`resolved_with_indices` duplicates `lyrics::resolve_timing_with_settings`'s
  sort-and-chain logic**, rather than calling it, specifically to also
  track each result's *original* index into `self.lines` (which isn't
  itself sorted by start time) - needed by the timeline and the
  auto-align request builder, neither of which can work with a sorted-only
  `Vec<TimedLine>`. `resolved()` (used by export and the preview, which
  don't need the index mapping) calls the real `lyrics.rs` function
  directly. Two implementations of the same sort/chain math exist for this
  reason - worth knowing if the chaining rule in `lyrics.rs` ever changes,
  since this one would need updating too.
- **Session-only export-dialog state is deliberately *not* part of
  `project::ProjectFile`.** Which outputs are checked, the chosen folder/
  base name, LRC2-vs-LRC1 - none of it round-trips through a save/load.
  `apply_project_file` resets it to fresh defaults on every load
  specifically so a newly opened project never silently inherits the
  *previous* project's export choices (a real bug this project fixed
  once - see `apply_project_file`'s own doc comment).

## Data Model: `lyrics.rs`, `formats.rs`, `timeline.rs`, `project.rs`, `recent.rs`, `onboarding.rs`

Unlike `main.rs`, every file in this chapter is pure logic: no GUI
code, and covered by unit tests that run with `cargo test`, with no
screen or sound card needed (see `ARCHITECTURE.md`'s "Testing
strategy"). They're in dependency order:

- `lyrics.rs` comes first, because everything else here builds on it.
- `formats.rs` (lyric files) and `timeline.rs` (the timeline's math)
  each use it in a different way.
- `project.rs`, `recent.rs`, `prefs.rs` and `onboarding.rs` save things
  to disk and load them back.

### `lyrics.rs` - the data model

**Purpose.** This file decides *what a timed lyric line is* and *when
each word lights up*. Everything else goes through it:

- every output - the `.cdg`, the `.mp4`, the live preview - reads its
  types and functions;
- every way of timing - tapping, the timeline, typed times, auto-align -
  writes through them.

None of them repeat its math. It uses no other module in the app, only
Rust's standard library and `serde`. That's what lets it be the
foundation for everything else.

**Key types:**

| Type | What it holds |
|---|---|
| `Singer` | Which voice sings a line: `Default`, `Male`, `Female`, `Duet`, `Screaming` or `Backing`. Each has its own pair of colors. `Default` starts out with the same colors as `Male`, but they can be changed separately. |
| `CountdownMode` | `Auto`, `Force` or `Suppress`: lets one line always show, or never show, the "get ready" countdown before it. `Auto` leaves it to the usual rule. |
| `TimingSettings` | The timing numbers you can change in the Timing panel: seconds per word, minimum sing duration, and the countdown gap threshold. Its `Default` is the built-in constants (`SECONDS_PER_WORD`, `MIN_SING_DURATION`, `COUNTDOWN_GAP_THRESHOLD`), so a project that never changes them behaves exactly as it did before these settings existed. |
| `LyricLine` | A line as you've edited it - the *raw* form. Its fields: `text`; `start` (`None` until the line is timed); `singer`; `word_overrides` and `word_end_overrides` (one optional time per word, for words timed by hand); `sing_end_override` (an end time set by hand); `starts_new_block` (starts a new verse); `is_backing` (a backing-vocal line - see Gotchas); `countdown_mode`; `custom_singer_name`; and `keep_vocals` (vocal removal keeps this line's real voice). There's also an old `backing_vocal` field, read only from older projects and converted on load by `migrate_legacy_backing_vocals`. |
| `BackingVocal` | **Old format**: how older versions stored a backing ("Echo") vocal inside a line. Kept only so old projects still open; `migrate_legacy_backing_vocals` turns each into its own `is_backing` line. |
| `TimedLine` | The *resolved* form a `LyricLine` becomes for export and the preview. It always has a full time window: `start`, `end` (the next line's start, or the end of the song), and `sing_end` (when the word wipe finishes - never after `end`; any gap between the two is a musical break). |
| `TimedWord` | One word's highlight start (`highlight_at`) and end (`held_until`), worked out by `word_timings`. |
| `KeepSection` | A stretch of the song (`start`/`end`, in seconds) where vocal removal keeps the original voice, not tied to any line. Saved in `ProjectFile::keep_sections`. |
| `ReparseReport` | Counts what changed when the lyrics were re-parsed: lines unchanged, reworded (with the same or a different word count), added and removed. See `merge_reparsed_lyrics`. |

**Key functions**, grouped by what they do:

- **Reading pasted text**: `parse_pasted_lyrics(raw) -> Vec<LyricLine>`
  makes one line per line of text. Blank lines and section headings
  like `[Verse 1]` don't become lines; instead, the line after one is
  marked `starts_new_block`, so the verse break isn't lost. The
  **Parse lyrics** button actually calls `merge_reparsed_lyrics(old,
  raw) -> (Vec<LyricLine>, ReparseReport)`, which keeps existing timing
  - see Gotchas for why.
- **Resolving timing**: `resolve_timing_with_settings(lines,
  total_duration, settings) -> Vec<TimedLine>` sorts the lines by
  `start` and sets each line's `end` to the next line's `start`. The
  last line ends at the end of the audio (or 4 seconds after it starts,
  if the length isn't known). It also works out each line's `sing_end`.
  Lines with no `start` yet are simply left out - that's not an error,
  they just aren't timed.
- **Word timing**: `word_timings(line) -> Vec<TimedWord>` spreads the
  words across `[start, sing_end)` in proportion to how many characters
  each has, except words given a time by hand (`word_overrides`/
  `word_end_overrides`) - see Gotchas for the details.
  `current_line_wipe_fraction(line, t) -> f32` turns that into a single
  number from 0.0 to 1.0: how far the color wipe has got at time `t`.
- **Countdown and fades**: `countdown_window` and
  `countdown_window_between` decide whether and when the "get ready"
  dots show. `hide_upcoming_lines` decides whether lines that haven't
  started yet should be hidden during a long break. `sung_line_fade_alpha`,
  `reveal_fade_alpha`, `slot_fade_alpha` and `rolling_preview_lines` are
  fade and roll-in effects used only by the video and the live preview -
  the `.cdg`'s fixed 16 colors can't do a smooth fade.
- **Checking a change before making it**: `check_start_change` and
  `check_end_change` return `Result<(), String>` and change nothing, so
  tapping, dragging or typing a time can refuse a bad change before
  applying it. A main line is checked against the nearest *main* lines
  on either side (backing lines are skipped); a backing line only checks
  that its own start is before its end.
- **Times as text**: `format_timecode` and `parse_timecode` convert
  between seconds and `MM:SS.CC` text, and back again without losing
  anything. `parse_timecode` returns `None` (not `0.0`) for text that
  isn't a time.
- **Blocks** (verses on screen): `group_into_blocks(timed_lines) ->
  Vec<Vec<usize>>` splits the lines wherever `starts_new_block` is set,
  with at most `MAX_BLOCK_LINES` (5) lines per block. `video.rs` and the
  live preview both use it, so they always group lines the same way.
- **Kept vocals**: `keep_vocal_sections(main, backing, free)` collects
  every flagged line's `[start, sing_end)` and every free-form
  `KeepSection` as plain `(f64, f64)` pairs (without padding -
  `vocals.rs` adds that). `normalize_keep_sections` (sort, merge
  overlaps, drop bad ones), `add_keep_section` and
  `shift_keep_sections` keep the free-form list sorted and
  non-overlapping, which the timeline relies on.

**Callers/callees.** Used by `main.rs` (a lot), `export.rs`, `video.rs`,
`formats.rs`, `project.rs`, `checks.rs` and `cdg_import.rs`. Uses no
other module in this crate.

**Non-obvious design decisions and gotchas:**

- **Word timing is worked out, not stored** - unless a word has been
  timed by hand, by dragging, or by auto-align. That's why tapping needs
  only two presses per line (start and end) instead of one per word:
  `resolve_word_timings` fills in the words in between, weighted by
  length. Until they're fine-tuned, those times are only an estimate.
- **A word's automatic *end* is the next word's start**, not a share of
  the line's length. `resolve_word_timings` works out every word's start
  first, then uses that list for the ends. So the wipe runs on without
  pausing, unless a hand-set end (`word_end_overrides`) deliberately
  leaves a gap.
- **Backing lines sit in the same list as every other line, but on
  their own *track*.** Each is an ordinary `LyricLine` with `is_backing`
  set.
  - Keeping them in one list means re-parsing (`merge_reparsed_lyrics`)
    handles them like any other line, with no links between lines to
    keep in sync.
  - `resolve_timing_indexed` leaves them out of the main track, so the
    main `Vec<TimedLine>` stays in order with no overlaps: each line's
    `end` is the next *main* line's start.
  - `resolve_backing_track` resolves the backing lines separately. Each
    has its own window (`end == sing_end`) and may overlap anything.
  - A backing line can carry a verse break that was meant for the main
    line after it, so `resolve_timing_indexed` passes its
    `starts_new_block` on rather than losing it.
  - Renderers show one backing line at a time in their own lane;
    `backing_display_windows` is the shared schedule for that.
- **Checks only compare against times you've actually set, never
  estimates.** `check_start_change` and `check_end_change` look at a
  neighbouring line's `sing_end_override` (if it has one), not its
  worked-out `sing_end`. The estimate moves as more of the song gets
  timed, so treating it as a hard limit would refuse perfectly good taps
  just because a neighbour hasn't been fine-tuned yet.
- **`merge_reparsed_lyrics` exists because re-parsing used to wipe all
  the timing** - on any edit, even fixing one typo in an already-timed
  song. Now it works in two passes:
  1. It matches unchanged lines first, using a *longest common
     subsequence* (`lcs_matches`): the longest run of lines with exactly
     the same text, in the same order, in both the old and new lyrics.
     Because matches must stay in order on both sides, a repeated line
     (a chorus sung twice) can't have its two copies' timings swapped.
  2. The lines left between those matches are paired by position
     (`merge_edited_line`). A line's start and end always carry over.
     Each word's timing carries over only if the word count *and* that
     word's text are unchanged.
- **`TimedLine::new` and `resolve_timing` (without `_with_settings`)
  are marked `#[allow(dead_code)]`.** The app itself always calls the
  `_with_settings` versions; these simpler ones are used only by tests,
  so a normal build would warn they're unused. They're there on
  purpose - don't delete them.

### `formats.rs` - lyric file import/export

**Purpose.** Reads and writes the three external lyric-file formats this
app understands (LRC, UltraStar, KOK), plus format auto-detection, so a
user can start from a file that already carries real timing instead of
always pasting plain text. Import produces `Vec<LyricLine>` (the same
type manual paste produces); export is the direct inverse, consuming
`&[TimedLine]` the same way `export.rs`/`video.rs` do.

**Key items:**

- `LyricFormat` (`PlainText`/`Lrc`/`UltraStar`/`Kok`) and
  `detect_format(text) -> LyricFormat` - sniffs the first ~4000 characters
  for each format's own distinctive marker (`#TITLE:`/`#BPM:` for
  UltraStar, a `[mm:ss]`-shaped tag for LRC, a `digits,digits;` token for
  KOK), falling back to `PlainText` - not a failure case, a valid format
  in its own right.
- **LRC**: `parse_lrc_time_tag` (handles `[mm:ss.xx]`, bare `mm:ss`, and
  `mm:ss:xx`), `parse_lrc2_inline_tags` (extracts `<mm:ss.xx>` word tags),
  `import_lrc`/`export_lrc` (LRC1 line-level or LRC2 word-level, chosen by
  an `enhanced: bool` flag).
- **UltraStar**: `ultrastar_beat_to_secs`/`secs_to_beat` (UltraStar's beat
  format is 4x the "musical" BPM by long-standing convention - see the
  function's own doc for the exact formula), `import_ultrastar` (returns
  `Result<Vec<LyricLine>, String>` - a genuinely malformed file, missing
  `#BPM:`, is a real error, not silently empty output), `export_ultrastar`
  (writes a fixed notional BPM, `EXPORT_ULTRASTAR_BPM` = 400, chosen purely
  for round-trip precision - see Gotchas).
- **KOK**: `parse_kok_time`, `import_kok` (word-level timestamps only;
  line breaks are a heuristic - see Gotchas).
- `import_plain_text` - a thin wrapper over `lyrics::parse_pasted_lyrics`,
  so "import by detected format" has one consistent entry point even for
  the plain-text case.

**Callers/callees.** Called by `main.rs`'s `load_lyrics_file` (import) and
`start_combined_export` (export). Calls into `lyrics.rs` for `LyricLine`/
`Singer`/`TimedLine`/`word_timings`/`parse_pasted_lyrics`.

**Non-obvious design decisions and gotchas:**

- **Every numeric parser here explicitly rejects non-finite values**
  (`is_finite()` plus a non-negative check) before accepting a parsed
  timestamp/BPM/GAP. This isn't incidental - Rust's `f64::parse` accepts
  the literal strings `"nan"`/`"inf"`/`"infinity"` (case-insensitively) as
  valid floats, and without this guard a crafted file (`[00:nan]`, a KOK
  `nan;word;` token, `#BPM:nan`) would produce a `NaN` that later poisons
  a `sort_by(...).unwrap())` call elsewhere and panics the app the instant
  the file is opened. `parse_lrc_time_tag`, `parse_kok_time`, and the
  UltraStar `#BPM:`/`#GAP:` parsing all guard against this independently
  - see each function's own comment for the exact mechanism, and see
  `lyrics::parse_timecode` for the same pattern applied to manually typed
  timecodes.
- **KOK's line-break convention is a documented guess, not a confirmed
  spec.** No sample this project could verify demonstrated anything beyond
  word-level timing - `import_kok` groups words into lines heuristically
  (a pause over 1.2s, or 10 words, starts a new line). The word-level
  timing itself is reliable either way; only the line *grouping* might
  need manual re-adjustment after import.
- **UltraStar export's BPM (400) is not a tempo claim.** It's chosen for
  beat-resolution precision (37.5ms/beat) on the round trip through this
  app's own second-based timing, nothing about the song's actual musical
  tempo - any fixed BPM round-trips correctly as long as the same value is
  used consistently, since a reader only ever converts beats back to
  seconds via the file's own declared `#BPM:`/`#GAP:`.
- **UltraStar pitch data is parsed, then discarded on import.** Each
  note's pitch field is read (so the file's structure is
  understood/validated) but never stored - a project has no pitches.
  On export, the pitches come from the song itself (`melody.rs`: heard in
  the separated vocals), or a constant placeholder when "With the melody"
  is off.
- **`.kbp` (KaraokeBuilder Studio) is deliberately not implemented** -
  it's a complex, proprietary format this project doesn't have confident
  first-hand grammar knowledge of, and guessing at it risks silently wrong
  timing. See `CONTRIBUTING.md`'s "Adding a new lyric-file format" for
  what's needed to add it (or any other format) for real.

### `timeline.rs` - fine-tuning timeline math

**Purpose.** Pure time↔pixel mapping and drag-resolution math for the
fine-tuning timeline widget, with **zero dependency on egui or any other
module in this crate** - deliberately kept this way so it can be unit-
tested without a running GUI context. `main.rs`'s `draw_timeline` owns the
actual widget: painting, hit-testing, and wiring drag results back into
`LyricLine` fields all live there, not here (see the `main.rs` chapter).

**Key types/functions:**

- `View` (`px_per_sec`, `scroll_secs`) - `time_to_x`/`x_to_time` convert
  between song-seconds and screen-pixels; `zoom_at(factor, area_left,
  anchor_time)` zooms while keeping a specific time fixed under the
  cursor; `pan_by_pixels` scrolls, clamped to never go negative.
  `MIN_PX_PER_SEC`/`MAX_PX_PER_SEC` (4.0/400.0) bound the zoom range.
- `tick_interval_secs(px_per_sec, min_px)` - picks the smallest "nice"
  ruler interval (from a fixed candidate list: 0.1s up to 1800s) whose
  on-screen spacing is still at least `min_px` apart, so labels never
  overlap regardless of zoom.
- `DragMode` (`Body`/`LeftEdge`/`RightEdge`) and `classify_drag(local_x,
  width_px)` - which part of a bubble a drag at a given local x-offset
  should affect; the edge-grab zone (`EDGE_GRAB_PX` = 8.0) shrinks for
  bubbles narrower than `2 * EDGE_GRAB_PX` so both edges stay reachable on
  a tiny bubble instead of one edge's threshold swallowing the whole
  thing.
- `DragBounds` (`min_start`/`max_sing_end`) and `drag_bounds(prev_sing_end,
  next_start)` - the range a drag may move within, derived from the
  *neighboring* lines so a drag can never reorder lines or eat into a
  neighbor's time.
- `apply_body_drag`/`apply_left_edge_drag`/`apply_right_edge_drag` - the
  actual clamped math for each `DragMode`, each guaranteeing at least
  `MIN_DURATION` (0.1s) of duration survives.
- `DragSession` (`mode`, `orig_start`, `orig_end`, `bounds`,
  `drag_start_pointer_x`) + `resolve(pointer_x, px_per_sec) ->
  (Option<f64>, Option<f64>)` - resolves the *current* pointer position
  against the drag's *original* captured state, returning `None` for
  whichever side this drag mode doesn't touch (so the caller only writes
  back fields that actually changed). Works identically whether the
  bubble represents a whole line (`start`/`sing_end`) or a single word
  (`highlight_at`/`held_until`) - the caller decides which.
- `DragSession::resolve_snapped(pointer_x, px_per_sec, snap)` - `resolve`,
  then for body and left-edge drags pulls the start onto `snap(start)`
  (the nearest onset within `TIMELINE_SNAP_PX`, from `waveform.rs`) - but
  only if the drag bounds don't clamp it short of the onset. Right edges
  never snap: onsets mark where sound starts, not where it stops.

**Callers/callees.** Called only by `main.rs`'s `draw_timeline`/
`TimelineDrag`. Calls nothing else in this crate.

**Non-obvious design decisions and gotchas:**

- **`DragSession::resolve` is stable across repeated calls at the same
  pointer position** - calling it twice with no mouse movement between
  gives identical results (there's a dedicated test for exactly this).
  This is what makes resolving from the *original* captured state safe to
  do every single frame of a drag, rather than needing to track "how much
  changed since last frame" and risk accumulating rounding drift.
- **Word-level drag bounds must come from the whole *line's* window, not
  the immediate neighboring word.** A regression test
  (`word_body_drag_has_room_to_move_when_bounded_by_the_whole_line`) locks
  this in: words default to a gapless, continuous wipe, so a neighboring
  *word's* own position touches this word's edge exactly - bounding a
  drag by that would leave zero room to move the word at all. `main.rs`
  bounds a word drag by its *line's* `[start, sing_end]` instead,
  specifically to avoid this.

### `project.rs` - project files and crash recovery

**Purpose.** Two related jobs: serializing the whole session to a
`.abyzl` JSON file (and back) for "Save Project"/"Load Project…", and
managing the crash-recovery autosave slot - a *separate*, fixed-location
file using the exact same on-disk format, written periodically and read
back at startup.

**Key items:**

- `FILE_EXTENSION` ("abyzl"), `CURRENT_VERSION` (1 - bumped only for
  non-additive format changes; a new optional field doesn't need a bump,
  see Gotchas).
- `RgbColor` (plain 8-bit RGB, no `egui` dependency) and `ProjectColors`
  (one `RgbColor` pair per `Singer` variant, plus background/preview/
  title/artist) - the serialized form of every customizable color.
- `ProjectFile` - the complete saved-session struct: `version`,
  `audio_path`, `lyrics_raw`, `lines: Vec<LyricLine>`, `title`, `artist`,
  `colors`, `video_resolution`, `video_codec`, `video_style`, `outro`,
  `lead_in`, `cdg_layout`, `show_credit_line`, `background`,
  `background_fit`, `background_dim`, `lyric_font_family`,
  `timing_settings`, `keep_sections`. `save_to_file`/`load_from_file` are plain
  `serde_json` round trips.
- `ensure_project_extension(path)` - appends `.abyzl` if a path doesn't
  already end in it (case-insensitively) - a safety net since not every
  native file-save dialog reliably appends a custom extension on its own.
- **Autosave**: `AUTOSAVE_FILENAME` ("autosave.abyzl"), `autosave_path`
  (via `eframe::storage_dir(app_id)` - the OS's own per-user app-data
  directory, the same one `eframe`'s window-position persistence already
  uses), `write_autosave`/`read_autosave`/`clear_autosave`. `read_autosave`
  swallows any error (missing file, corrupt JSON) into `None` rather than
  surfacing it - "nothing to recover" is the right read for either case.

**Callers/callees.** Called extensively by `main.rs` (`to_project_file`/
`apply_project_file`, `write_project_to`, `load_project_file`, the
periodic-autosave check in `ui`, `on_exit`). Depends on `lyrics.rs`
(`LyricLine`, `TimingSettings`) and `video.rs` (`Background`,
`BackgroundFit`, `Resolution`, `VideoCodec`).

**Non-obvious design decisions and gotchas:**

- **A dedicated `default_true()` function, not a bare `#[serde(default)]`,
  for `show_credit_line`.** Serde's `#[serde(default)]` on a missing field
  calls `Default::default()`, which for `bool` is `false` - exactly wrong
  for a flag that should default *on* for every project saved before it
  existed. Any future boolean field that should default to `true` needs
  the same treatment, not the bare attribute.
- **`ProjectColors`'s `default_unsung`/`default_highlight` are
  `Option<RgbColor>`, not plain `RgbColor`** - a project saved before
  `Singer::Default` had its own independent color simply omits these
  fields, and `#[serde(default)]` makes them deserialize to `None`. The
  fallback itself (render as `Male`'s colors, matching the old behavior
  exactly) happens at the *caller* level, in `main.rs`'s
  `apply_project_file` - `project.rs` itself doesn't know or care what the
  fallback should be, it just faithfully represents "this field wasn't
  saved."
- **The autosave is a completely separate file from any project the user
  explicitly saved** - writing one never touches the other. This is *why*
  "Save Project" alone can't prevent a stale autosave from lingering (see
  the `main.rs` chapter's note on `start_new_project` for the real bug
  this caused and how it was fixed).

### `recent.rs` - recently opened files

**Purpose.** A small, capped, most-recent-first list of previously opened
project and audio files, so reopening yesterday's work doesn't mean
hunting through a file picker again. Persisted next to the autosave slot,
same `eframe::storage_dir` mechanism.

**Key items:** `MAX_ENTRIES` (8), `RecentFiles { projects, audio }` (two
independent lists), `load`/`save`, `push_front` (removes any prior
occurrence of the same path, inserts at the front, truncates to
`MAX_ENTRIES`), `record_project`/`record_audio` (load → `push_front` →
save, swallowing write errors).

**Callers/callees.** Called by `main.rs` whenever a project or audio file
is opened/saved (`write_project_to`, `load_project_file`, `load_audio`),
and read by `draw_recent_files_menu`. Depends on nothing else in this
crate.

**Gotchas:** errors writing the list back to disk are silently swallowed
- worth doing best-effort, never worth interrupting the user's actual
save/load over a convenience feature failing to persist.

### Timing units and syllables (`lyrics.rs`)

Per-"word" timing (`word_overrides`, `word_end_overrides`, tapping, the
wipe) is indexed by **timing unit**, not whitespace word:
`lyrics::timing_units(text)` splits words further at `SYLLABLE_MARK`
(`|`), returning `(unit, ends_word)`. `normalize_text` is the *displayed*
text (single spaces, marks removed) and `word_char_spans(raw_text)` maps
each unit to its char span inside that displayed text - it takes the raw
text because the marks are gone after normalizing. `TimedWord::ends_word`
tells per-unit exporters (LRC2/ASS/UltraStar) where real spaces go.
`first_unit_of_word` / `spread_word_timing` convert between whole words
(what line splitting and auto-align work in) and units.

Words tap mode works in units too: `WordCursor { line, unit }` is the
next unit to hold a key for. `word_tap_down` sets that unit's start -
unit 0 re-times the whole line from scratch (clears its old end and
per-unit times, trims the previous line's end as `apply_tap_start` does)
- and `word_tap_up` pins the unit's end only if it was held at least
`WORD_TAP_MIN_HOLD` (0.1s; a quick tap leaves the wipe running on into
the next unit), with the last unit always setting the line's end. A press
or release past the *next* line's old start clears that line's timing
(it's evidently stale, and it's the next one tapped). `needs_word_taps` /
`first_word_tap_cursor` / `advance_word_cursor` pick where a pass resumes
and moves on, skipping backing lines.

### `prefs.rs` - per-machine preferences

**Purpose.** A small `preferences.json` in eframe's per-app storage dir,
for settings that belong to the person and their setup rather than a
song: `tap_latency_ms` (the tap latency compensation `main.rs`'s
`compensate_tap` subtracts from every live tap - reaction time and
audio-output delay, e.g. Bluetooth, follow the user from song to song),
`show_tips` (the "💡 Tips" toggle, see `help_text`), `export_folder` (the
last folder chosen in the export dialog), `ui_zoom` (the UI size, see
`sync_ui_style`), `word_tap_mode` (Lines vs Words tap-along) and
`snap_to_onsets` (the timeline's 🧲 Snap, default on). Every field has a serde default, so an older file -
or one from before a field existed - still loads.

**Key items:** `Prefs`, `load(app_id)` (missing/corrupt file -> defaults;
latency clamped to `0..=MAX_TAP_LATENCY_MS`, UI size to
`MIN_UI_ZOOM..=MAX_UI_ZOOM`), `save(app_id, &prefs)`
(best-effort, errors swallowed - same as `onboarding.rs`).

### `onboarding.rs` - first-run disclaimer flag

**Purpose.** The smallest file in this chapter: a single persisted
boolean, "has the legal disclaimer been acknowledged on this machine
already." Kept as its own tiny module rather than folded into
`RecentFiles`, since it isn't a "recently used files" concern at all.

**Key items:** `OnboardingState { disclaimer_acknowledged: bool }`,
`disclaimer_acknowledged(app_id) -> bool`, `acknowledge_disclaimer(app_id)`.

**Callers/callees.** `disclaimer_acknowledged` is read once, in
`KaraokeApp::new()`, to decide whether `show_disclaimer_modal` starts
`true`; `acknowledge_disclaimer` is called from the modal's "I
Understand" button. Depends on nothing else in this crate.

**Gotchas:** a missing *or corrupt* state file is treated identically to
"not yet acknowledged" - showing the disclaimer again is the safe
default on any doubt, never a silent skip.

## Audio, DSP & ML

This chapter covers everything between "a loaded audio file" and "a
clean vocal/instrumental split" or "word-level timing derived from real
speech recognition" - the two features in this app that are genuine
machine learning, not heuristics. Three ideas are worth understanding in
plain language before the code, because the rest of this chapter assumes
them.

**Spectrograms and the STFT.** A raw audio file is just a long list of
numbers (samples) - amplitude over time. That's not a useful shape for
most ML models to work with, because "what frequency is playing right
now" isn't visible in a single sample, only in how a *window* of
consecutive samples wiggles. The **Short-Time Fourier Transform (STFT)**
slides a window across the signal and, for each position, runs a Fourier
transform (a well-known decomposition of a window of sound into its
frequency components) - the result is a 2D grid: time along one axis,
frequency along the other, each cell a complex number encoding "how much
of this frequency, with what phase, was present in this time window."
That grid is a spectrogram, and it's the actual input format the vocal-
separation model was trained on. Going back from a modified spectrogram
to real audio (the **inverse STFT**) means overlapping each window's
reconstructed samples and blending them together (**overlap-add**) -
simple in concept, but exactly matching the reference implementation's
windowing/normalization convention is what `stft.rs` is really about.

**Vocal/instrumental separation (MDX-Net).** The idea: feed a short chunk
of the song's spectrogram into a neural network trained to output *just
the instrumental* (or, for one model here, just the vocals) as its own
spectrogram, then inverse-STFT that back to audio. The *other* stem isn't
a second model run - it's derived by simple subtraction from the
original mix, which is free once you already have one stem. Doing this
for a whole song means chunking it (the model expects a fixed-size input)
and overlap-adding the chunks' outputs back together, the same overlap-
add idea as the inverse STFT, just at the chunk level instead of the
window level.

**Forced alignment (CTC).** Given audio *and* the exact words being sung
(this app already knows the lyric text - there's no transcription
ambiguity to resolve), forced alignment finds *when* each word occurs. A
speech-recognition model trained with **CTC (Connectionist Temporal
Classification)** outputs, for every short time frame, a probability
distribution over "which character (or blank/pause) was spoken right
now." Finding the single best way to walk through those frame-by-frame
probabilities while spelling out the *known* target text in order is a
dynamic-programming problem - a grid (**trellis**) where one axis is
frames and the other is position in the target text, each cell holding
the best score reaching that point, solved forward then read backward
(**backtracked**) to recover exactly which frames each word landed on.

With that grounding, the files below (presented in dependency order, not
the order first listed, the same approach the Data Model chapter took):

### `audio.rs` - playback and the tap-to-time clock

**Purpose.** Audio decoding/playback (via `rodio` + `symphonia`) and a
deliberately decoupled wall-clock position tracker, used both for simply
playing the song and for tap-to-time (pressing a key in sync with
playback to set a lyric line's timestamp).

**Key items:** `probe_duration_secs(path)` - reads a file's total length
without decoding the whole thing. `PlaybackClock` (private) - pure
`base_position`/`running_since: Option<Instant>` bookkeeping with
`play_from`/`pause`/`resume`/`seek`/`stop`, no audio device involved at
all. `AudioPlayer` - the real thing `main.rs` holds: wraps a `rodio`
`OutputStream`/`Sink` plus one `PlaybackClock`, with `load`/`play_from_start`/
`seek`/`pause`/`resume`/`stop`/`position`/`duration`/`is_playing`/
`finished_naturally`.

**Callers/callees.** Held and driven by `main.rs` (`KaraokeApp::audio`).
Calls `rodio`/`symphonia` directly; nothing else in this crate.

**Gotchas:**
- **`PlaybackClock` is split out specifically so play/pause/seek logic is
  unit-testable without real audio hardware** - every test in this file
  exercises the clock directly, not `AudioPlayer`, which needs a working
  output device CI may not have.
- **`seek` deliberately doesn't use `rodio`'s own `Sink::try_seek`** - it
  silently no-ops (returns `Ok(())` without moving anything) when the
  sink's internal sound counter reads zero, which this app hits in
  practice. Instead, `seek` rebuilds the whole decode pipeline from
  scratch and fast-forwards (`Source::skip_duration`) to the target -
  heavier per seek (it decodes-and-discards up to the target), but far
  more reliable across formats, and fast enough in practice that it's
  still effectively instant (decoding runs many times faster than real
  time).

### `waveform.rs` - timeline backdrop and onsets

**Purpose.** Decodes the loaded audio once into coarse min/max amplitude
buckets, cheap enough to redraw every frame even zoomed out over a whole
song - a visual aid so dragging a timeline bubble can be lined up
against an actual vocal onset instead of guessing blind. The same decode
pass also *finds* those onsets, so drags can snap to them.

**Key items:** `Waveform` (`bucket_duration_secs`, `peaks: Vec<(f32,
f32)>`), `build_waveform(path)` (mixes down to mono by averaging each
interleaved frame, buckets at a fixed `BUCKETS_PER_SEC` = 800.0 regardless
of the source's own sample rate/channel count), `peak_in_range(start,
end)` (aggregates every bucket touching a range - a single bucket at high
zoom, potentially thousands collapsed together at low zoom).
`OnsetDetector` - fed each mono sample during that same decode: every
10 ms it FFTs a ~46 ms Hann window (`realfft`), takes log-compressed
magnitudes over 200-4000 Hz (`ONSET_BAND_HZ` - where voices sit, leaving
out most kick drum and hi-hats), and sums how much each bin *rose*
against the loudest nearby bin of the previous frame (a SuperFlux-style
max filter, so a note leaving the window or wobbling in pitch doesn't
count as new sound). `finish()` picks local maxima that stand above the
local mean, normalized by max(98th percentile, a quarter of the max) so a
sparse track's noise floor isn't scaled up into fake onsets.
`onsets_in(from, to)` / `nearest_onset(t, max_dist)` serve the timeline.
It runs on the full mix, so drum hits in the vocal band can still show
up - it's a snapping aid, not a transcription.

**Callers/callees.** `main.rs`'s `start_waveform_job`/`poll_waveform_job`
(on a background thread - decoding a multi-minute file takes a real
fraction of a second). Calls `rodio` directly for decoding.

**Gotchas:** bucketing is done by *frame* count, not raw interleaved
sample count - a stereo (or higher-channel) file would otherwise end up
with buckets `channels` times too short if sample count were used
directly.

### `ffmpeg_path.rs` - locating the bundled `ffmpeg`/`openh264`

**Purpose.** Finds the bundled `ffmpeg` binary (and the `libopenh264`
shared library its H.264 encoder loads) at runtime, the same "bundled
resource, else per-user cache, else download" shape `model_assets.rs`
uses for ML models - generalized here to native binaries instead of
model files.

**Key items:** `resolve_ffmpeg()` (bundled → cache → falls back to a
system `ffmpeg` on `PATH` - the *only* one of this project's bundled
binaries with that system fallback, since a system `ffmpeg` almost
certainly already has its own H.264 encoder), `resolve_openh264()`
(bundled → cache → downloads from Cisco's CDN, verified against a SHA-256
pinned in this same file, decompressed from `.bz2`), `command()` (builds
a `Command` with the right `DYLD_LIBRARY_PATH`/`LD_LIBRARY_PATH`/`PATH`
set so `ffmpeg` can find `libopenh264` wherever it ended up), `check_available()`.

**Callers/callees.** `video.rs` (every ffmpeg invocation) and `vocals.rs`
(`encode_via_ffmpeg`, for non-`.wav` stem output) call `command()`
exclusively - no caller anywhere constructs an `ffmpeg` `Command` any
other way. Calls `model_assets.rs` for the shared bundled/cache
resolution helpers and hash verification.

**Gotchas:**
- **`libopenh264` is deliberately *not* a copy this project compiles
  itself**, even though its own `ffmpeg` build links against openh264's
  headers at build time. Cisco's patent-royalty coverage for H.264 (the
  reason openh264 avoids the usual per-encoder patent licensing cost)
  applies only to *Cisco's own* separately-distributed binary - so the
  actual runtime library is downloaded from Cisco directly, not built
  from the same source `ffmpeg` links against for headers/ABI only.
- **The openh264 download is checked against a SHA-256 hash pinned in
  this file** (`openh264_download_sha256`), verified right after download
  and before the archive is ever decompressed - a real security fix, not
  a defensive-programming reflex: this binary gets
  `dlopen`'d into the process, so an unverified download would mean
  running arbitrary native code from the network.
- **Getting the real ffmpeg binary onto a user's machine at all turned
  out to need two separate, non-obvious fixes**, neither
  visible from reading `ffmpeg_path.rs` alone: on macOS, Apple Silicon's
  hardened-runtime "library validation" rejected loading `libopenh264`
  unless an entitlements file explicitly disabled it (fixed in
  `Cargo.toml`'s packager config, not here); on Windows, the MinGW-built
  `ffmpeg.exe` silently failed to start at all on a machine without
  MSYS2 installed, because it dynamically linked the MinGW toolchain's
  own runtime DLLs by default (fixed with `-static` in the release
  workflow's build flags, not here either). Worth knowing when
  `ffmpeg`-related bugs only reproduce on a real end-user machine, never
  in CI or on a dev box.

### `model_assets.rs` - locating and verifying ML models

**Purpose.** The shared "find a bundled resource, else check the per-user
cache, else download it" resolver for every ONNX model file this app
uses (vocal separation, forced alignment) - plus SHA-256 verification
of anything freshly downloaded, before it's ever trusted.

**Key items:** `bundled_resource_candidates(relative)` (every plausible
on-disk location relative to the running executable, across all 4
platforms' different packaging layouts - NSIS/WiX next to the exe, a
macOS `.app`'s `Resources`, Linux's `.deb`/AppImage `usr/lib/<pkg>`),
`user_cache_subdir(name)` (via the `dirs` crate), `resolve_model(filename,
download_url, expected_sha256)` (the main entry point - downloads only if
not found bundled or cached, then verifies before returning), `verify_sha256`/
`sha256_hex`, `download_to_file` (plain `ureq::get`, streamed to a
`.part` temp file then renamed).

**Callers/callees.** Called by `vocals.rs` (`load_separator_with_model`)
and `align.rs` (`Aligner::load`) for their respective model files, and by
`ffmpeg_path.rs` for its own `verify_sha256`/`download_to_file`/cache-dir
helpers (not `resolve_model` itself, which is model-specific). Calls
`sha2`/`ureq`/`dirs` directly.

**Gotchas:**
- **A file already found bundled or already sitting in the cache is
  never re-hashed.** `resolve_model`'s hash check only runs on a *freshly
  downloaded* file - re-verifying a >1GB alignment model's hash on every
  single app launch would add real, pointless latency for a check that
  only protects against tampering *during* the download itself. A file
  that fails verification is deleted immediately rather than left for a
  later run to trust.
- **This resolver's layout-guessing exists because it already got it
  wrong once in production** - the module's own docs reference a real
  CI-discovered bug (Linux's `.deb`/AppImage layout needing the crate's
  own name as an extra path segment, `usr/lib/<pkg>/`, not just
  `usr/lib/`) that cost real debugging time to track down. The long list
  of candidate paths exists specifically so this doesn't have to be
  guessed right on the first try for every future platform/packaging
  quirk either.

### `onnxrt.rs` - loading the ONNX Runtime library itself

**Purpose.** A separate concern from any *model* file: locates and loads
the ONNX Runtime shared library (via `ort`'s `load-dynamic` feature)
that both ML features need underneath them, once per process.

**Key items:** `ONNXRUNTIME_VERSION` ("1.28.0"), `dylib_filename()`
(platform-specific name), `ensure_loaded()` (the only function anything
outside this file calls - idempotent via a `OnceLock`, safe to call every
time a session is about to be created), `load()`/`commit(path)` (the
actual `ort::init_from` call).

**Callers/callees.** `MdxSeparator::load` and `Aligner::load` both call
`ensure_loaded()` before creating an ONNX Runtime session. Calls
`model_assets.rs` for the same bundled-or-cached resolution pattern,
generalized from a model file to a shared library.

**Gotchas:**
- **Exists specifically because ONNX Runtime publishes no prebuilt
  binary at all for one of this app's four release targets** (macOS
  x86_64, dropped upstream between versions 1.23 and 1.25) - rather than
  having three platforms link a downloaded binary at build time and one
  platform do something different, *every* platform goes through this
  one runtime-loading path uniformly (macOS x86_64's copy is built from
  source by the release workflow instead of downloaded, but loaded
  identically at runtime).
- **`commit`'s error formatting uses `{e:?}` (Debug), not `{e}`
  (Display)** - a real fix, made after a genuine macOS
  dlopen failure report came back as the useless string "dlopen failed"
  with no further detail. `ort`'s own error type's `Display` never prints
  the underlying OS-level reason, and its `source()` override doesn't
  expose it either - only the full `Debug` formatting recurses deep
  enough to surface the real `dlerror()` message. Worth remembering
  anywhere else in this codebase that wraps a third-party error for
  display: `{e}` can be strictly less informative than `{e:?}`.

### `stft.rs` - the short-time Fourier transform

**Purpose.** Forward and inverse STFT matching PyTorch's `torch.stft`/
`torch.istft` *exactly* (reflect-padding, a periodic Hann window,
NOLA-normalized overlap-add) - not "an" STFT implementation, but a
bit-faithful match to the specific convention the vocal-separation
model's weights were trained against. Any drift here (window shape,
padding, normalization) would degrade separation quality even with
the right model and the right `n_fft`/`hop_length`.

**Key items:** `Stft::new(n_fft, hop)`, `forward(signal) -> Spectrogram`
(reflect-pads by `n_fft/2` each side, then frames/windows/FFTs),
`inverse(frames) -> Vec<f32>` (windowed overlap-add, normalized by the
overlap-added *squared* window - the standard NOLA formula, needed since
`n_fft/hop = 6` isn't a power-of-two ratio that would make the window
trivially constant-overlap-add), `hann_window_periodic` (the *periodic*
Hann window - first sample 0, no repeated symmetric endpoint - distinct
from the *symmetric* Hann window `mdx.rs` separately uses for its own
chunk-level overlap-add), `reflect_pad` (mirrors around the edge sample
without repeating it, matching `numpy.pad(mode="reflect")`).

**Callers/callees.** Used only by `mdx.rs`. Calls `realfft` directly for
the actual FFT math.

**Gotchas:**
- **A model's raw output spectrum isn't guaranteed to have a purely real
  DC/Nyquist bin**, which a real-valued time-domain signal's spectrum is
  mathematically required to have. `realfft` enforces this strictly and
  errors on a stray imaginary component there; PyTorch's own `istft`
  silently tolerates/discards it. `inverse` zeroes those two bins'
  imaginary parts before handing them to `realfft`, specifically to match
  PyTorch's effective behavior rather than reject otherwise-fine model
  output - there's a dedicated test (`inverse_tolerates_a_stray_imaginary_
  part_on_the_dc_and_nyquist_bins`) using a deliberately "dirty" spectrum
  to lock this in.
- **Verified by round-trip reconstruction, not just "it compiles"** -
  `ISTFT(STFT(x)) ≈ x` within floating-point tolerance, against both a
  sine wave and pseudo-random noise, at MDX-Net's actual `n_fft`/`hop`.
  This is what gives real confidence the windowing/normalization
  convention matches PyTorch's, since a subtly wrong normalization
  constant would still "work" in the sense of not crashing.

### `mdx.rs` - the MDX-Net separation algorithm

**Purpose.** The actual vocal/instrumental separation math: chunked
overlap-add, STFT → ONNX model → ISTFT per chunk, and the
derive-the-other-stem-by-subtraction formula - a bit-faithful port of
`audio-separator`'s reference Python implementation (reverse-engineered
by reading that source directly, not reimplemented from a general
understanding of "an" MDX-Net), because matching that *exact* reference
matters more than matching the architecture in the abstract.

**Key items:** `MdxModel` (`InstHq3` default, `KimVocal2` alternative) -
each with its own verified `ModelParams` (`n_fft`, `dim_f`,
`segment_size`, `compensate`, and which `PrimaryStem` it outputs
*directly* - the other is always derived). `InstHq3`: `n_fft` 6144,
`dim_f` 3072, `segment_size` 256, `compensate` 1.022, outputs
Instrumental directly. `KimVocal2`: `n_fft` 7680, same `dim_f`/
`segment_size`, `compensate` 1.009, outputs Vocals directly instead.
`HOP_LENGTH` (1024, hard-coded - UVR uses this for every model it
publishes, confirmed directly in `audio_separator`'s own source, not a
genuine per-model value despite living next to ones that are).
`MdxSeparator::load`/`separate` (peak-normalizes the mix, calls `demix`,
derives the secondary stem by subtraction) /`demix` (the actual chunked
overlap-add loop, `OVERLAP` = 0.25) / `run_model` (one chunk through
STFT → zero the first 3 frequency bins → the ONNX model → ISTFT).

**Callers/callees.** `MdxSeparator` is constructed and driven entirely by
`vocals.rs`. Calls `stft.rs` for the transform and `onnxrt.rs`
(`ensure_loaded`) plus `ort` directly for inference.

**Gotchas:**
- **Every model parameter here was verified against the actual `.onnx`
  file's own hash** (UVR's MD5-of-last-10000KiB scheme), looked up in
  `TRvlvr/application_data`'s own `model_data_new.json` - not taken from
  a secondary description of either model. This is why there's a
  dedicated regression test
  (`every_model_has_its_own_verified_parameters`) locking these exact
  numbers in: a silent edit to any of them would produce wrong - not
  necessarily *crashing* - separated audio.
- **The subtraction formula uses the *normalized* mix, not the final
  peak-rescaled one** (`secondary = -primary*compensate + norm_mix`) -
  this looks like a scale mismatch unless the original peak was already
  ≤ 0.9 (in which case normalization was a no-op), but that's genuinely
  how `audio-separator`'s own default (`invert_using_spec=False`) path
  behaves, replicated as-is rather than "corrected" into different
  output.
- **Which array ends up "instrumental" vs. "vocals" depends on which
  stem the *loaded model* outputs directly** - `MdxModel::KimVocal2`
  flips this relative to the default `InstHq3`, so `Separated`'s two
  fields are never hard-wired to a specific array index.

### `vocals.rs` - the app-facing separation API

**Purpose.** The thin layer between `mdx.rs`'s algorithm and the rest of
the app: resolving which model file to load (bundled/cached/downloaded,
via `model_assets.rs`), decoding/resampling input audio to the model's
fixed 44.1kHz, and writing stems back out to WAV/MP3.

**Key items:** `load_separator()` (always `MdxModel::InstHq3` - the
"Instrumental audio"/"Vocals audio" export checkboxes and video's "Remove
vocals" all go through this one, unconditionally) vs.
`load_separator_with_model(model)` (auto-align's own selectable "Vocal
model" dropdown uses this instead - kept deliberately separate so
experimenting with a different model there can never change what an
export actually produces). `separate`, `separate_vocals_to_temp_wav`
(writes just the vocals stem to a temp file - what auto-align aligns
against). `write_stem_to_file` (WAV directly, or via `encode_via_ffmpeg`
for anything else). `load_stereo_44100`/`resample_to_44100` (via
`rubato`'s FFT-based resampler, only invoked if the source isn't already
44.1kHz). `KeepRanges` (built only through `KeepRanges::new`, which pads
each kept section by `KEEP_PAD_BEFORE`/`KEEP_PAD_AFTER`, sorts, and
merges any whose `KEEP_FADE` fades would overlap) and
`mix_keep_ranges(sep, ranges)` (the instrumental with the vocals stem
faded back in over each range).

**Callers/callees.** `main.rs`'s `start_combined_export` (export
checkboxes) and `start_word_alignment` (auto-align's own isolation step)
are the two callers. Calls `mdx.rs` for the algorithm, `model_assets.rs`
for model resolution, `ffmpeg_path.rs` (`encode_via_ffmpeg`) for non-WAV
output, `rubato` for resampling.

**Gotchas:**
- **One separation pass always produces *both* stems** - whichever one
  the loaded model doesn't output directly is derived by subtraction
  inside `mdx.rs`, not a second, independently expensive model run. This
  is why requesting "Instrumental audio," "Vocals audio," and video's
  "Remove vocals" together in one export only separates once rather than
  three times - `main.rs::start_combined_export` holds the one shared
  result in a local variable (`shared_separation`) and every output that
  needs a stem reads from it.
- **A kept section is the original mix exactly, not a reconstruction.**
  With `MdxModel::InstHq3` the vocals stem *is* mix minus instrumental,
  so instrumental + vocals adds straight back up to the mix, and a
  linear fade between the two keeps the level steady across each edge.
  `mix_keep_ranges` relies on its ranges never overlapping (or the
  vocals would be added twice) - which is why `KeepRanges` can only be
  built through its merging constructor.
- **`separate_vocals_to_temp_wav`'s temp file is the caller's
  responsibility to delete** - it doesn't clean up after itself the way
  `write_stem_to_file`'s own internal `.wav.tmp` intermediate does.
  `main.rs`'s `start_word_alignment` removes it after alignment finishes
  (success or failure).

### `ctc.rs` - the forced-alignment trellis

**Purpose.** The pure dynamic-programming/tokenization math behind
`align.rs`, kept separate specifically so it's testable against
hand-built synthetic emission matrices with an unambiguous correct
answer, with no ONNX Runtime or real model dependency at all.

**Key items:** `Vocab` (`parse(json)` - reads a HuggingFace-style
`{"token": id, ...}` vocab, finding the blank token by matching
`<pad>`/`[PAD]` case-insensitively and the word-delimiter by the literal
`"|"` entry, since token spelling/ID isn't consistent across model
authors; `tokenize(word)` - NFC-normalizes and lowercases first, drops
any character with no vocab entry rather than mapping it to `<unk>`).
`TokenSpan` (`start_frame`/`end_frame`, half-open). `forced_align(emission,
tokens, blank_id)` - runs `build_trellis` then `backtrack`.
`log_softmax` (turns raw model logits into the log-probabilities
`forced_align` needs). `separate_repeats` (inserts an explicit blank
between adjacent identical tokens - see Gotchas).

**Callers/callees.** Called only by `align.rs`. Calls nothing else in
this crate.

**Gotchas:**
- **Adjacent identical tokens need an explicit blank inserted between
  them, or the trellis can't tell them apart** - the double "l" in
  "hello" looks identical to the DP as "one l held for longer" unless
  `separate_repeats` forces a blank between them first. `forced_align`'s
  caller (`align.rs`) is responsible for calling this before building the
  trellis; `ctc.rs` doesn't do it automatically.
- **Backtracking's tie-break (`stay` wins over `advance` unless `advance`
  is *strictly* greater, with a small epsilon) is deliberate, not
  arbitrary** - a frame equally consistent with "still holding the
  current token" and "just started the next one" is credited to the
  token already established, matching the reference forced-alignment
  algorithm's strict convention. Getting this backwards was a real bug
  caught during development (the backtrack initially preferred the wrong
  side of a near-tie, silently shifting every word boundary later than
  it should be) - see `backtrack`'s own doc comment.
- **A character with no vocab entry is dropped, never mapped to
  `<unk>`.** The model has near-zero real probability of emitting
  `<unk>` for an actual spoken syllable, so forcing one into the target
  sequence would only hurt alignment accuracy, not help it.

### `align.rs` - forced alignment orchestration

**Purpose.** Runs a wav2vec2-CTC speech model (via `ort`, loaded through
`onnxrt.rs`) once per already-timed, multi-word line, restricted to that
line's own tapped `[start, end)` window (plus a little padding), to fill
in real audio-derived word timing - "✨ Auto-align words." Deliberately
per-line rather than one whole-song pass: each call only has to figure
out where *within a few seconds of audio* a handful of words fall, and a
mistimed line needs re-tapping regardless of how good alignment is.

**Key items:** `AlignLanguage` (9 variants: `Eng`/`Spa`/`Fra`/`Deu`/`Ita`/
`Por`/`Jpn`/`Kor`/`Cmn`, each with its own `vocab_json()` - see "Where
`assets/align_vocab` fits in" below - `model_filename()`/
`model_download_url()`/`model_sha256()`). `WordAlignment` (`start`/`end`).
`Aligner::load(audio_path, language)` (loads the vocab, resolves/downloads
the model via `model_assets.rs`, decodes the audio to mono 16kHz).
`align_line(words, window_start, window_end)` - the real entry point:
normalizes the audio window (`normalize_zscore` - zero-mean, unit-variance,
matching every bundled model's own `preprocessor_config.json`), runs the
model (`run_model`), converts raw logits to log-probabilities
(`ctc::log_softmax`), builds one flat target token sequence for every word
(with the vocab's word-delimiter between them), and calls
`ctc::forced_align`.

**Where `assets/align_vocab` fits in.** Each language's `vocab.json` is
embedded at compile time via `include_str!` (`vocab_json()` - the same
"small, git-tracked content baked into the binary" pattern `fonts.rs`'s
bundled fonts use), *not* bundled as a `cargo-packager` resource or
downloaded - only the (much larger, ~1.2GB) `.onnx` model files are
fetched separately. The files themselves are small (300 bytes for
English, which only needs the Latin alphabet, up to ~44KB for Mandarin);
`ctc.rs`'s `every_bundled_vocab_parses_and_has_a_blank_and_delimiter` test
checks every one of the 9 at once.

**Callers/callees.** Driven by `main.rs`'s `start_word_alignment`. Calls
`ctc.rs` for the trellis/tokenization, `onnxrt.rs`/`ort` for inference,
`model_assets.rs` for model resolution, `rubato` for resampling if the
input isn't already 16kHz mono.

**Gotchas:**
- **The 9 bundled models aren't all from the same, equally-established
  source.** English is `Xenova/wav2vec2-large-xlsr-53-english`; the other
  8 are `FinDIT-Studio`'s own ONNX conversions of the same base
  `jonatasgrosman`/`kresnik` checkpoints. Every conversion's fidelity was
  verified directly (not just trusted) by comparing the converted model's
  vocabulary against the original PyTorch checkpoint's `vocab.json` -
  an exact match across all 9, essentially impossible for an unrelated or
  mis-converted model to produce by chance - but this is also exactly
  *why* `model_assets::resolve_model`'s hash pinning matters most for
  these 6 specifically: a future compromise of that less-established
  uploader's account couldn't silently swap in a different model for
  someone who already verified and cached the real one.
- **This app isolates vocals *before* running alignment** (see the
  `main.rs` chapter's `start_word_alignment`) - a speech-recognition
  model, trained on clean speech, tracks singing far more reliably
  without instrumentation underneath it. If separation itself fails for
  any reason, alignment falls back to the original mixed audio rather
  than failing the whole run - it's an accuracy improvement, not a hard
  requirement.
- **Word-level results are best-effort, not guaranteed accurate** - a
  real speech model wasn't trained for singing over music, so results can
  be inconsistent on heavily melismatic/stylized vocals or overlapping
  voices (see `FEATURES.md`'s own "Auto-aligning word timing" section for
  the full caveat this app shows users directly).

## Rendering & Output

This chapter covers the two renderers that turn the same resolved
`Vec<TimedLine>` (from the Data Model chapter) into actual output files,
the export dialog's checklist and MP3+G `.zip` writer, the two files that
read `.cdg` bytes back (the exact preview and timing import), the in-app documentation system you may be reading this chapter in, and
the two layers of tooling - `build.rs` and `scripts/build-ffmpeg.sh` -
that produce things the renderers (and the rest of the app) depend on at
runtime. No new DSP/ML concepts here; CD+G, tile, and palette/CLUT are
all already defined in the Glossary.

### `cdg.rs` - the CD+G packet encoder

**Purpose.** The lowest-level piece of the `.cdg` pipeline: a byte-stream
writer with zero knowledge of lyrics, singers, or timing logic - just
"write this instruction, consuming this many packets' worth of time."

**Tile shadow.** `CdgWriter` remembers what every tile on screen shows
(normalized by `canonical_tile`, so e.g. any all-blank tile in one color
compares equal) and `tile_block` silently skips a write that wouldn't
change anything - no packet, no stream time. `tile_differs` exposes the
same check, which `export.rs`'s `band_writes` uses to compute exactly
which tiles a line change needs *before* writing them, so the exporter
can start that many packets ahead of `line.start` and have the line fully
on screen when it's due.

**Key items:** `PACKET_SIZE` (24 bytes), `PACKETS_PER_SEC` (300.0 - *the*
fact that makes CD+G timing work: there's no separate timestamp field in
the format, so timing is purely "how many packets precede this
instruction"). `TILE_COLS`/`TILE_ROWS` (50×18, the format's real canvas)
vs. `SAFE_COLS`/`SAFE_ROWS` (48×16, this app's own safety margin to avoid
the overscan border some players/TVs crop). `CdgColor` (4-bit-per-channel
RGB). `TilePixels` (`[u8; 12]` - one 6×12 tile, bit 5 = leftmost pixel).
`CdgWriter` - `memory_preset`/`border_preset` (clear the whole
screen/border to one color), `load_color_table` (loads 8 colors into
either palette half), `tile_block` (draws one tile at a `(row, col)` in
*safe* coordinates - automatically offset by `SAFE_ROW_OFFSET`/
`SAFE_COL_OFFSET`), `advance_to`/`pad_until` (the only ways time moves
forward), `into_bytes`.

**Callers/callees.** Used only by `export.rs`. Calls nothing else in this
crate - genuinely a leaf module, the lowest layer in the whole project.

**Gotchas:**
- **`advance_to` silently no-ops if the target is already in the past**
  (`pad_until` only ever adds filler packets, never removes any already
  written) - this is what lets `export.rs` issue draw calls slightly out
  of strict chronological order without corrupting the stream, as long
  as each call's *own* target time is monotonically non-decreasing
  overall.
- **Every instruction is one 24-byte packet, always** - `memory_preset`/
  `border_preset`/`load_color_table`/`tile_block` all funnel through the
  same private `push_packet`, so there's exactly one place that enforces
  the format's fixed packet shape (command byte `0x09`, instruction byte,
  4 bytes of unused parity, 16 bytes of instruction-specific data, 4 more
  parity bytes left as zero since software players ignore them).

### `font.rs` - CDG bitmap glyphs

**Purpose.** Renders a character into CD+G's native 6×12-pixel tile
format, sourced from the `font8x8` crate's 8×8 bitmap glyphs. Many of
those glyphs are 7 pixels wide, and tiles sit edge to edge with no space
between them, so `fit_glyph` narrows each one to `GLYPH_COLS` (5)
columns and leaves the tile's 6th column blank as the gap between
letters (dropping empty edge columns first, otherwise merging the most
similar adjacent pair - font8x8's 2px-thick strokes usually make that
nearly lossless). Up to 0.3.5 glyphs used all 6 columns, and letters
touched their neighbours.

**Key items:** `cdg_glyph_rows(ch)` - the fallback chain: font8x8's ASCII
set, then its Latin-1 set (é, ñ, ü, ...), then hand-drawn extras (`…`),
then `fallback_char`'s single-character stand-in (curly quotes -> straight,
dashes -> `-`, other accented letters -> base letter via NFD) looked up the
same way. Substitution is draw-time and one-for-one, so lyric text, char
offsets and word spans are never changed. `fallback_char` is also used by
`video.rs` when the chosen lyric font lacks a glyph.
`cdg_unsupported_chars(text)` lists what still can't be drawn, for the
export dialog's warning. `glyph_tile(ch) -> TilePixels` (a character with
no glyph even after fallback renders blank, same as a space - never a
panic or a placeholder glyph).
`glyph_tile_scaled(ch, scale) -> Vec<Vec<TilePixels>>` - pixel-doubles the
base glyph into a `scale × scale` grid of real tiles, which is how the
current line renders bigger/more legible (2x) when it fits (see
`export.rs`). `reverse6` (font8x8's bit order is "bit 0 = leftmost
column"; CD+G's tile format is the opposite, "bit 5 = leftmost" - this
flips a 6-bit row between the two conventions, and is its own
involution: `reverse6(reverse6(b)) == b` for every possible byte, checked
directly by a dedicated test).

**Callers/callees.** Used by `export.rs` (tiles), `video.rs` (`fallback_char`) and `main.rs` (export-dialog warning). Calls `font8x8` and `unicode-normalization` directly.

**Gotchas:** this is a *fixed* 1-bit bitmap font with no scalable-font
machinery at all. An arbitrary TrueType/OpenType font doesn't reliably
read as letters at one 6×12 tile per character thresholded to 1 bit,
which is *why* `fonts.rs`'s custom system-font picker only applies to the
video export/live preview, never to `.cdg`. The `.cdg`'s smooth font
(`cdg_text.rs`, next) works differently: it draws a whole line across
tiles, at twice this height, in a few bundled fonts checked by eye.

### `cdg_text.rs` - the `.cdg`'s smooth font

**Purpose.** The optional alternative to `font.rs`: draws a lyric line
in a real font (DejaVu Sans Bold, bundled) straight into the `.cdg`'s
tiles, chosen per project as `CdgFont` (`Classic`, the default, or
`DejaVuSansBold`).

**How it works.** `render(font, text, rows)` picks the biggest size that
fits the band's height (`pick_size`; 2 rows = 24 px) and the screen's
width, shrinking a long line down to `MIN_BAND_PX` (13 px). `layout`
places each letter on a whole pixel and each word a space after the
last, then rasterizes with `ab_glyph`: a pixel is lit where the glyph
covers at least half of it (`COVERAGE`). The result is cut into 6×12
tiles, plus `char_cols`, the tile columns each character has pixels in.
`fits` tells `export.rs` when a line must wrap instead, and
`unsupported_chars` feeds the checklist.

**Rust worth noticing:** `CdgFont::face` returns `Option<FontRef<'static>>`
built from the font bytes `video.rs` already compiles in
(`DEJAVU_BOLD`), so the font isn't embedded twice; `None` means the
classic pixel font, and every caller treats that as "not my job".

**Gotchas:**
- **No smoothed edges.** All 16 palette colors are used (see `export.rs`),
  so a pixel is text or background. That's why only bold, plain fonts
  are offered: a thin or decorative font falls apart at this size. Add a
  font to `CdgFont::ALL` only after looking at real lines with it at
  `MIN_BAND_PX` and full size.
- **No two words in one tile column.** The wipe lights a whole tile
  column (6 px) at a time in one color, so a column holding the end of
  one word and the start of the next would light the next word early.
  `layout` pushes a word right to the next tile column only when that
  would happen, so spacing stays natural.
- **Small rows keep the pixel font.** At 12 px tall an outline font is
  no clearer than `font.rs` and its spacing suffers from the rule above,
  so `export.rs`'s `layout_line` uses this module for 1-row rows only
  when the pixel font can't draw the text (Cyrillic, Greek).

### `export.rs` - the `.cdg` renderer

**Purpose.** Lays out lines, words, the title card, the countdown
indicator, and the backing track onto the CDG canvas using
`cdg.rs` + `font.rs`, driven by `lyrics.rs`'s timing - this is the module
that actually decides *where on the fixed 300×216 canvas* things go, not
just *when*.

**Key items:** `Palette` (one `CdgColor` pair per `Singer`, plus
background/preview/title/artist) and its 5 built-in presets
(`default`/`high_contrast`/`sunset`/`ocean`/`abyssal`) - see Gotchas for
the "abyssal" preset's accessibility reasoning. Fixed row layout:
`TITLE_ROW`/`ARTIST_ROW`/`LEGEND_ROW` (1/4/5), `CURRENT_ROW` (6, 2 rows
tall for 2x scale), `BACKING_ROW` (8), `PREVIEW_ROW` (10), `COUNTDOWN_ROW`
(13). `LineLayout` - a line already drawn into tiles (`tiles[row][col]`)
plus the tile columns of each character (`char_cols`), so drawing,
wiping and diffing don't care which font made it.
`layout_line(text, rows, font)` makes one: with the pixel font,
`pixel_layout`'s "shrink if it starts clipping" logic (tries
`PREFERRED_SCALE`, 2x, falls back to 1x if the text wouldn't fit the
48-column safe width, and clips as an absolute last resort); with a
smooth `CdgFont`, `cdg_text::render` for 2-row bands (1-row rows only
when the pixel font can't draw them). `BackingLane` - the backing
track's own pre-computed, time-sorted draw schedule (see Gotchas).
`LineLayout::unit_cols` + `unit_wipe(start, end, cols)` - the wipe: each
timing unit's *tile columns* light one at a time (a 2x letter is two
columns, so half a letter per step) spread across the unit's
`highlight_at..held_until`, the first column exactly at its start;
`draw_column` draws one such column. A column two syllables share goes
to the first (`taken`), so each tile is still drawn once and a wipe costs
no more packets than lighting the word at once.
`title_card_end(timed_lines)`,
`paired_audio_path`/`copy_paired_audio` (the "MP3+G" convention - copying
the loaded audio next to the export under a matching base filename).
`render_cdg_with_settings` - the actual top-to-bottom renderer.
`CdgLayout` (`Classic`/`Page3`/`Page4`, saved per project) - classic uses
the rows above; the page layouts use `PageGeometry` instead (`PAGE3`:
slots at rows 2/5/8, backing row 11; `PAGE4`: slots 1/4/7/10, backing row
14; the countdown stays on row 13 in every layout). `page_line_start` -
a page layout's line start: the first line of a page redraws the whole
screen (everything but the backing row) as that page; any other line just
frees the slot of the line before it, refilling it with the line
`n` ahead (`page_slot` - slots wrap around within a page).
`wrap_for_cdg(line, font)` - runs on every main line before any of that:
a line over `SAFE_COLS` (48) characters (with a smooth font: one that
doesn't fit at `cdg_text::MIN_BAND_PX`) is split at `lyrics::best_split_word`
(repeatedly, until each piece fits or is one word) into consecutive
`TimedLine`s whose units are pinned via `word_overrides`/
`word_end_overrides` to the original's resolved timing, so the wipe is
unchanged; pieces after the first get `CountdownMode::Suppress` so no
break/page change can land mid-line. The checklist (`checks.rs`'s
`cdg_line_length`, or `cdg_line_length_smooth` for a smooth font)
mirrors this: a Note for wrapped lines, a Warning only for backing lines
and unbreakable words.

**Callers/callees.** Called by `main.rs`'s `start_combined_export`. Calls
`cdg.rs`, `font.rs`, and `lyrics.rs` (`word_timings`, `countdown_window`,
`singer_legend`, `effective_singer_label`, and more).

**Gotchas:**
- **Every forward step of the main loop goes through `BackingLane::advance`,
  never `w.advance_to` directly.** Since `CdgWriter::advance_to` only ever
  moves forward (see the `cdg.rs` section above), and backing lines
  start/end independently of the main lines, the backing row's draws
  can't be emitted from inside the main per-line loop - they'd land too
  early or be silently dropped. Instead the whole backing schedule is
  computed up front and `advance(w, t)` first emits every backing op at or
  before `t`, so both rows' wipes interleave in true time order.
- **`BackingLane::background` is the page layouts' "draw when there's
  time" queue.** A refilled slot costs up to ~100 tiles (1/3 s of
  packets) - drawn all at once at a line's start, it'd push that line's
  first wipe steps late. Instead the writes are queued, already diffed
  against the screen, and `drain_background` sends them in place of the
  filler packets `advance_to` would otherwise pad with - never past the
  next timed write. Nothing else may draw to a queued tile until it's
  written: the queue is flushed (as part of the next line's ahead-of-time
  writes) before any line starts, and dropped before anything that
  redraws those rows anyway (a page clear, a new page, the outro). In the
  classic layout it's always empty, so classic output is unchanged.
- **The CDG palette is 16 slots, and all 16 are used** - 8 via the low
  CLUT (background + 3 voice pairs + preview), 8 via the high CLUT
  (title + artist + screaming, default and backing pairs). There's no room
  for another voice color pair. There's no
  "Default" voice slot hiding in the low CLUT - it lives in the high one,
  alongside title/artist/screaming.
- **The "Abyssal" preset's color choices are a deliberate *lightness*
  contrast, not a hue contrast** - every voice pair is a clearly dim tone
  against a clearly bright one, and no pair relies on a red-vs-green
  axis (the one combination that fails hardest under the most common
  forms of color blindness). See `Palette::abyssal`'s own doc comment for
  the exact reasoning per pair - this wasn't an incidental color choice.
- **Every CDG color is only ever an *approximation* of a "nice" hex
  value** - 4 bits per channel means 16 possible levels, not 256, so even
  a carefully chosen preset can be off by a few values per channel from
  its nominal target. This is a real ceiling of the format itself, not a
  precision bug in this renderer.

### `checks.rs` - the pre-export checklist

**Purpose.** Before you export, the export dialog shows a short
checklist: problems that would look wrong in the output, and things
worth knowing. Nothing here *stops* an export - missing timing, which
does, is handled separately by `main.rs`'s `missing_timing_reason`.
Every check is a pure function over the song's data, so each one can
be tested without opening a window.

**Key items:**

- `run(lines, title, artist, settings, duration, targets) -> Vec<Issue>`
  - the only entry point for the checklist. It runs every check that
  matters for the formats being exported, and returns the results with
  warnings first.
- `Targets { cdg, timed }` - which kinds of export are ticked. Some
  checks only matter to the `.cdg` (its 48-character rows, its built-in
  font); others matter to anything that uses timing.
- `Issue { severity, message, line, fix }` - one checklist entry.
  `Severity` is `Warning` ("will visibly look wrong") or `Note` ("worth
  knowing, often fine"). `line` is the line a **Show** button jumps to.
  `fix` is an optional one-click fix - currently only
  `Fix::SplitLine(i)`, which splits a too-long line in two.
- The checks themselves, one private function each:
  - `cdg_line_length` - a line longer than a `.cdg` row (`SAFE_COLS`,
    48 characters). A main line wraps onto two rows automatically, so
    that's a note; a backing line, or one word that long, gets cut off,
    so that's a warning.
  - `cdg_unsupported_chars` - characters the `.cdg`'s font can't draw
    (they show as blanks): the pixel font's, or with a smooth font
    `cdg_text::unsupported_chars`. One warning lists them all. `Targets`
    carries the project's `cdg_font` for this and the line length.
  - `past_song_end` - lines that start after the audio ends.
  - `short_lines` - lines sung for under 0.3s (`MIN_LINE_SECS`), almost
    always an accidental double-tap.
  - `short_words` - words highlighted for under 60ms, which flash
    instead of wipe.
  - `estimated_word_timing` - lines whose word timing is still the even
    guess. Uses the public `lines_on_estimated_timing`.

**Callers/callees.** `main.rs`'s `draw_export_checklist` calls `run`,
adds its own color-readability notes, and draws the list.
`lines_on_estimated_timing` is also used by `line_statuses` (the
"estimated" status in the timing table) and by the step bar's
Fine-tune step. Calls into `lyrics.rs` (resolving timing, word timings,
`best_split_word`), `font.rs` (`cdg_unsupported_chars`) and `cdg.rs`
(`SAFE_COLS`).

**Rust worth noticing** (a good file for beginners - see the
[Suggested Reading Order](#suggested-reading-order)):

- **An "accumulator" parameter.** Each check takes
  `issues: &mut Vec<Issue>` and pushes onto it, instead of returning its
  own list. `run` makes one empty `Vec` and lends it to each check in
  turn.
- **Sorting by a `bool`.** `issues.sort_by_key(|i| i.severity !=
  Severity::Warning)` puts warnings first: for a warning the key is
  `false`, and `false` sorts before `true`. Rust's sort keeps items with
  equal keys in their original order, so each group stays in the order
  the checks found them.
- **A closure that changes variables around it.** In
  `cdg_unsupported_chars`, `let mut collect = |text, line| { ... }`
  adds to the `chars` list and sets `first_line`, both declared just
  above it. Because it changes them, the closure itself has to be
  `mut`.
- **Both loop styles side by side.** `short_lines` is a plain `for`
  loop; `short_words` does the same kind of job as an iterator chain
  (`.filter(...)`, `.map(...)`, `.collect()`).

**Gotchas:**

- **Adding a check** means a new private function with the same
  `(..., issues: &mut Vec<Issue>)` shape, a call to it from `run` in the
  right `targets` branch, and a test. The tests at the bottom
  (`long_line_is_flagged_for_cdg_with_a_split_fix`,
  `double_tapped_line_is_flagged`, ...) show the fixture shape.
- **One issue per kind, not per line**, for checks that could fire on
  many lines (`past_song_end`, `short_words`, `estimated_word_timing`):
  `line_list` turns the line numbers into "lines 3, 5, 9 and 4 more",
  so a badly timed song gives a short checklist instead of a hundred
  entries.

### `zipfile.rs` - writing the MP3+G `.zip`

**Purpose.** Karaoke hosting software often imports songs as a `.zip`
holding a `.cdg` and its `.mp3` with the same name (the "MP3+G zip").
This file writes that `.zip` itself, byte by byte, rather than adding a
whole zip library for one small job - it only needs two crates the app
already uses: `flate2` (compression) and `crc32fast` (checksums).

**Key items:**

- `write_zip(path, entries)` - the public function. `entries` is a list
  of `(name inside the zip, file contents)` pairs.
- `build_zip(entries, (dos_time, dos_date)) -> Result<Vec<u8>>` - does
  all the real work, building the whole archive in memory. Each entry
  is compressed (*deflated*), or *stored* as it is if compressing
  doesn't make it smaller, as with an MP3, which is already compressed.
- The layout of a zip file, in the order `build_zip` writes it: for
  each file, a *local header* (name, sizes, checksum) followed by its
  data; then a *central directory* listing every file again with where
  it starts; then an *end record* saying where the central directory
  is. Unzip tools read a zip from the end.
- `put16`/`put32` - append a number as 2 or 4 bytes, little-endian
  (lowest byte first), which is what the zip format uses.
- `dos_now`/`dos_from_unix` - zip files store dates in the old MS-DOS
  format: the year, month, day, hour, minute and second packed into two
  16-bit numbers, counting years from 1980.

**Callers/callees.** Called only by `main.rs`'s `run_export`, for the
"MP3+G zip" output. Before calling it, `run_export` converts the song to
MP3 with `vocals::encode_via_ffmpeg` if it isn't one already.

**Rust worth noticing:**

- **A block as a value.** `let deflated = { let mut enc = ...;
  enc.write_all(data)?; enc.finish()? };` - a `{ ... }` block's last
  expression is its value, so a few setup lines can produce one result
  without a separate function.
- **Hexadecimal and bit operations.** Constants like
  `LOCAL_HEADER_SIG: u32 = 0x0403_4b50` are the format's fixed "magic
  numbers" (the `_` is just for readability). `dos_from_unix` packs a
  date with `<<` (shift left) and `|` (bitwise or), and the
  `dos_timestamps` test unpacks it again with `>>` and `&`.
- **`as` conversions.** `data.len() as u32` turns a `usize` into the
  4-byte number the format needs. `as` doesn't check that the number
  fits, which is why `build_zip` first checks every size is at most
  `u32::MAX` and stops with `bail!` if not.

**Gotchas:**

- **The timestamp is a parameter of `build_zip`**, not read from the
  clock inside it. That's what makes the tests repeatable: they pass a
  fixed time and get identical bytes every run. Only `write_zip` reads
  the real clock (`dos_now`).
- **The tests read the zip back the way a real unzip tool does** -
  `read_back` walks the central directory, decompresses each entry and
  checks its name, size and checksum - so they test what other programs
  will see, not just that some bytes were written.
- **No ZIP64, no encryption.** Plain zip files are limited to 4GB per
  file, far beyond any `.cdg` or MP3, and karaoke software doesn't
  expect encryption.

### `cdg_decode.rs` - playing a `.cdg` back for the preview

**Purpose.** The live preview has a **.cdg (exact)** mode that shows
exactly what a karaoke machine will show: the real 300×216 screen, the
16-color palette, the blocky font. To do that, this file *plays back*
the actual bytes the `.cdg` export would write. It's the opposite of
`cdg.rs`: that file turns drawing instructions into packets; this one
turns packets back into pixels.

**Key items:**

- `CdgDecoder` - the screen: one palette number (0-15) per pixel, plus
  the 16 colors. `apply(packet)` applies one 24-byte packet. Because
  it's also Host mode's CD+G player for discs made by other programs,
  it understands every instruction in the format: clear the screen
  (memory preset), fill the border, draw a 6×12 tile (plain or XOR),
  load half the palette, scroll (preset and copy, with the fine offsets
  discs use to scroll smoothly), and define a transparent color.
  Instructions that don't exist (damaged packets in old rips) are
  ignored.
  `rgba()` turns the screen into color bytes ready to draw.
- `CdgPlayback` - a whole song's `.cdg` bytes plus a decoder, for
  showing the screen at any moment. `new(bytes)` decodes the song once
  from start to finish, saving a copy of the decoder (a *checkpoint*)
  every 1,500 packets - 5 seconds at 300 packets a second.
  `seek(t)` moves to time `t`. Moving forward a little just applies the
  next few packets. Moving backwards, or far ahead, starts from the
  nearest checkpoint, so seeking never decodes more than about 5
  seconds of packets.

**Callers/callees.** `main.rs` keeps the preview's state in
`CdgPreviewState`. `update_cdg_preview` notices when anything the
`.cdg` depends on has changed (it hashes those inputs into a key, at
most every 250ms, since dragging on the timeline changes them every
frame), renders new bytes with `export::render_cdg_with_settings` on a
background thread, and builds a `CdgPlayback` there too.
`draw_cdg_preview` then calls `seek` each frame and draws the result.
`export.rs`'s tests also use `CdgPlayback`, to check what the rendered
`.cdg` actually looks like on screen. Host mode's player
(`host/player.rs`) uses `CdgPlayback` too, to play karaoke discs.
Depends only on `cdg.rs`'s constants.

**Rust worth noticing:**

- **Binding a pattern that matches several values.** In `apply`,
  `inst @ (INST_TILE_BLOCK | INST_TILE_BLOCK_XOR) => { ... }` matches
  either instruction, and `inst @` keeps which one it was, so the arm
  can check `if inst == INST_TILE_BLOCK_XOR`.
- **`as_chunks::<PACKET_SIZE>()`** splits a byte slice into
  fixed-size 24-byte arrays - one per packet - with no copying.
- **Editing through a reference.** `let px = &mut
  self.pixels[...];` then `*px ^= color;` - `*` means "the value this
  reference points to", and `^=` is XOR, which is what XOR tiles do.
- **A test-only method.** `pixel(x, y)` is marked `#[cfg(test)]`, so it
  exists only when the tests are compiled.
- **A different background-job shape.** Unlike the
  `Arc<Mutex<Option<T>>>` pattern in "How the Modules Talk",
  `update_cdg_preview` uses a *channel* (`std::sync::mpsc`): the thread
  `send`s the finished `CdgPlayback`, and the main thread checks with
  `try_recv`, which never waits.

**Gotchas:**

- **"Exact" really means the real bytes.** The preview doesn't imitate
  the `.cdg`; it decodes the same output the export writes. A bug in
  `export.rs` shows up in the preview the same way it would on a
  karaoke machine - that's the point.
- **Garbage in never panics.** Ripped discs carry damaged packets, so
  every field is masked to its valid bits and nothing a packet says can
  index outside the screen. A test feeds the decoder random packets to
  check it.
- **The border is one solid color.** Discs that scroll draw the next
  strip in the border before scrolling it in, and that half-drawn work
  isn't meant to be seen, so the border shows the last border or memory
  preset's color, as the format intends.
- **`seek` returns the packet position.** If it's the same as last
  frame, nothing changed on screen, so `main.rs` skips uploading the
  image to the GPU again (`shown_pos`).

### `cdg_import.rs` - reading timing back out of a `.cdg`

**Purpose.** **Import timing from .cdg…** takes an existing karaoke
`.cdg` - say, a censored release of a song you want to redo uncensored
- and copies its line and word timing onto your lyrics, so you don't
have to tap and fine-tune the song from scratch.

The hard part: a `.cdg` contains **no text and no timestamps**. It's
only "paint this tile" and "change this color" instructions, 300 a
second. What it does contain is the highlight *wipe*: as each word is
sung, its pixels are repainted from the "unsung" color to the "sung"
color, left to right. This file watches for that.

**How it works, in three steps** (the module's own `//!` comment
explains each in more detail):

1. **Find wiped pixels** (`wiped_pixels`). Decode the whole file,
   recording when each text pixel changed from one non-background color
   to another. Changes to or from the background color are text being
   drawn or erased, not wipes.
2. **Group them into lines** (`group_lines`). Follow the wipe as it
   sweeps left to right along one band of the screen. A jump back to
   the left, a different height on screen, or a pause over 6 seconds
   starts a new line. Groups that are too tall (a picture), too small,
   recolored all at once, or not moving left to right (an animation)
   are thrown away.
3. **Split lines into words** (`CdgLine::words`). Blank gaps between
   columns of pixels separate words. Each word's start time is when the
   wipe first reached it.

The *words themselves* come from your lyrics - there's no text
recognition (OCR). `apply_timing` matches your lines to the `.cdg`'s
lines by **word count**:

- A line whose word count matches gets full word timing
  (`set_line_timing`), including any held pause before the next word.
- A line whose count differs (a changed lyric) gets only its start and
  end; its word timing is estimated.
- Lines with no match are left untimed, for you to tap.

`ImportReport::summarize` turns those counts into the status-bar
message.

**Key items:** `extract_timing(bytes) -> Vec<CdgLine>` (steps 1-3),
`apply_timing(&mut lines, &cdg) -> ImportReport`, `CdgLine`
(`start()`, `end`, `words(gap)`), and the private `align`, which
matches the two lists of word counts.

**Callers/callees.** Called only by `main.rs`'s `import_cdg_timing`,
which first makes sure the lyrics are already parsed (a `.cdg` has no
words to supply) and makes the whole import one undo step. Uses
`lyrics::timing_units` to give syllables the right times.

**Rust and algorithms worth noticing:**

- **Dynamic programming in `align`.** Matching two lists in order,
  where either side may have extra or missing items, is a classic
  problem - the same family as a spell-checker's "edit distance" and
  `ctc.rs`'s trellis. `align` fills a table where `cost[i][j]` is the
  cheapest way to match the first `i` lyric lines with the first `j`
  `.cdg` lines, then walks back through it (`back`) to recover the
  steps. One lyric line may match two `.cdg` lines, or the other way
  round, so your line breaks needn't match the original's.
- **Trying every setting and keeping the best.** How wide a gap
  between words is depends on the font the original program used.
  `apply_timing` tries every gap from 2 to 16 pixels and keeps the one
  that matches the most lines word for word - a simple, reliable
  alternative to guessing.
- **Sorting decimal numbers.** `f64` values can't be sorted with plain
  `.sort()`, because `NaN` ("not a number") isn't less or greater than
  anything. The code uses `total_cmp`, which defines an order for every
  value, including `NaN`.
- **`BTreeMap`** - a map that keeps its keys sorted. `LineBuild::cols`
  maps each pixel column to its wipe times, so reading it back gives
  columns left to right for free.

**Gotchas:**

- **It decodes packets itself instead of using `cdg_decode.rs`.** It
  needs each pixel's old and new color at the moment it changes, which
  `CdgDecoder` doesn't expose - that only gives the finished screen.
  The two share the packet constants' values but not code.
- **Real files are messy.** It was tested against `.cdg`s from three
  different karaoke programs, which wipe in different ways (XOR tiles,
  plain tiles, smooth sweeps), draw text letter by letter, or animate
  intro graphics. Most of the constants at the top
  (`LINE_RESET_PX`, `LINE_PAUSE_SECS`, `MAX_LINE_HEIGHT`, ...) exist
  because of one of those. Change them carefully, and run the tests -
  `round_trips_this_apps_own_cdg` exports a `.cdg` with this app and
  checks the import gets the same word times back, within a small
  tolerance (the wipe moves in steps, not continuously).
- **Labelled beta** (in the app's help text and the README), because a file from an unfamiliar program
  can still trip it up. The report always tells the user how many lines
  matched exactly, and Ctrl+Z undoes the whole import.

### `fonts.rs` - system font loading for video/preview

**Purpose.** Enumerates installed system fonts and loads one's raw bytes,
for the optional custom lyric-text font - scoped to the video export and
live preview only (both real scalable-font renderers), never `.cdg` (see
`font.rs`'s Gotchas above for why).

**Key items:** `BUNDLED_FONTS` (`Creepster`, `Nosifer` - both SIL Open
Font License 1.1, baked into the binary via `include_bytes!`, merged into
the picker's results alongside whatever's actually installed on the
machine). `list_family_names()` (via `font-kit`'s `SystemSource`,
deduplicated/sorted - can take a noticeable moment on a machine with many
fonts, meant to run on a background thread). `load_family_bytes(name)` -
checks the bundled list first, else asks `font-kit` for the real family
and picks whichever face scores closest to "normal" (upright, weight 400)
via `normal_face_distance`, since a family's enumeration order isn't
guaranteed to put the regular weight first.

**Callers/callees.** Called by `main.rs` (`start_font_list_job`,
`ensure_font_loaded`). Results feed into `video.rs`'s `render_video`
(`custom_font_bytes`) and the live preview. Calls `font-kit` directly.

**Gotchas:** `font-kit`'s own enumeration can repeat a family name once
per style/weight file on some platforms/backends - `dedup_sorted`
exists specifically to collapse that before it ever reaches the picker
UI, not just for a tidier alphabetical order.

### `video.rs` - the `.mp4` renderer

**Purpose.** An independent frame-by-frame RGB24 renderer (anti-aliased
text via `ab_glyph`, embedded DejaVu Sans/Sans Bold by default) piped
into a bundled `ffmpeg` subprocess, driven by the *same* `lyrics.rs`
timing `export.rs` uses - but with real room to work with (arbitrary
resolution, no 16-color ceiling), so it shows a whole verse-style block
of lines at once instead of just one current line.

**Key items:** `Resolution` (`Hd1080`/`Uhd4k`), `VideoCodec`
(`Av1` default via SVT-AV1, CRF-based; `H264` via openh264, fixed-bitrate,
kept for compatibility - see the DSP/ML chapter's `ffmpeg_path.rs` section
for *why* two codecs). `Background` (`Image`/`Video`) and `BackgroundFit`
(`Cover`/`Contain`). `Rgb8`/`VideoPalette` (full 8-bit color - no 4-bit
ceiling here). `Canvas` (a plain RGB24 buffer with `fill`/`set_from_rgb24`/
`dim`/`blend_pixel`). `draw_text_line_chars` (per-character color, used
for the singer legend), `draw_text_line_wipe` (the actual continuous
color-wipe - blends `highlight`/`unsung` across a few pixels right at the
wipe boundary rather than a hard per-letter snap), `draw_text_line_uniform`
(one flat color, with an `opacity` multiplier for fades).
`render_frame` - the single function that decides what one frame at time
`t` looks like: title card, intro countdown, the current block (sung/
singing/upcoming slots, each independently faded via `lyrics.rs`'s
fade functions), the rolling hand-off into freed slots, the countdown
indicator. `fit_filter` (an `ffmpeg` `-vf` filter string for
Cover/Contain). `load_image_background`/`spawn_background_video_decoder`/
`extract_video_background_thumbnail` (the three ways a background
actually gets pixels). `render_video` - spawns the real encoding
`ffmpeg` process, loops over every output frame, writes each one to its
stdin.

**Callers/callees.** `render_video`/`extract_video_background_thumbnail`
called by `main.rs`; `render_frame`'s math is shared with the live
preview the same way export/preview/video all share `lyrics.rs`'s own
timing functions (not by the live preview calling into `video.rs`
directly) - see the "How the Modules Talk" chapter's "How data crosses
module boundaries" section. Calls `lyrics.rs` extensively, `ab_glyph`
for text, `ffmpeg_path.rs`'s `command()` for every `ffmpeg`
invocation, `image` for still backgrounds.

**Gotchas:**
- **A real AV1 background video used to hang indefinitely**, retrying
  hundreds of times with "Your platform doesn't support hardware
  accelerated AV1 decoding" - not fixable by any `-hwaccel` CLI flag,
  since this app's own `ffmpeg` build had no *software* AV1 decoder at
  all before `dav1d` was added (see the `scripts/build-ffmpeg.sh` section
  below for the real root cause). `-hwaccel none` is still set on both
  background-video `ffmpeg` invocations as a belt-and-suspenders measure,
  not the actual fix.
- **A background video's thumbnail extraction retries at several seek
  points, not just frame 0** (`THUMBNAIL_SEEK_CASCADE`: 0.5s, 3s, 8s,
  15s, then frame 0 itself) - some real-world files (confirmed directly:
  one downloaded/remuxed via a tool like `yt-dlp`) have a leading stretch
  that fails to decode at all (a spliced-in title card/fade-in with
  different stream parameters from the rest of the file), which makes a
  single fixed seek come up empty even though the rest of the file is
  perfectly fine.
- **A later background-video frame decode hiccup just freezes on the
  last good frame rather than failing the whole export** - only a
  failure to decode the *first* frame is treated as fatal. A multi-
  minute export shouldn't abort over one transient glitch near the end.
- **`render_frame` does *not* touch the background** - the caller
  (`render_video`'s own per-frame loop) fills the canvas first (flat
  color, a decoded image, or the next video frame, then optionally
  dimmed), and `render_frame`'s own drawing is all `blend_pixel`-based
  specifically so it composites correctly over either case without
  needing to know which one it is.

### `codex.rs` - the in-app documentation browser

**Purpose.** The window you may be reading this very paragraph in: a
`CommonMarkViewer`-rendered sidebar-plus-article browser over a small set
of this project's own existing docs, embedded at compile time so there's
no runtime path to get wrong and no second copy of any doc's content to
drift out of sync.

**Key items:** `Article` (`title`/`category`/`content`, all `&'static
str`). `ARTICLES` - the small static table (Features, Architecture,
Build Troubleshooting, the Legal Disclaimer, Changelog), each
`include_str!`'d straight from its real root-level `.md` file.
`DISCLAIMER_TEXT` - `DISCLAIMER.md`'s content, embedded once and reused
both as a Codex article *and* as `main.rs`'s first-run disclaimer modal,
so there's one `include_str!` site for it, not two. `LEARN_THE_CODE_TEXT`
- this very file, embedded the same way. `split_markdown_chapters(md)` -
splits a markdown string on `"## "` heading boundaries into one `Article`
per chapter (plus an "Overview" article for any content before the first
heading), all under a shared `"Learn the Code"` category - see "Why
`LEARN_THE_CODE.md` is split into several articles" below.
`all_articles()` - the combined, `OnceLock`-cached list `main.rs`'s
`draw_codex` actually iterates: `ARTICLES` plus
`split_markdown_chapters(LEARN_THE_CODE_TEXT)`.

**Callers/callees.** `all_articles()`/`DISCLAIMER_TEXT` are read by
`main.rs` (`draw_codex`, `draw_disclaimer_modal`). Calls nothing else in
this crate - it has no dependency on `egui_commonmark` itself either;
that rendering happens entirely in `main.rs`.

**Why `LEARN_THE_CODE.md` is split into several articles, unlike every
other article here.** Every other doc this module embeds (`FEATURES.md`,
`ARCHITECTURE.md`, etc.) is short enough to read as one scrolling pane.
This guide isn't - it's a code-level, file-by-file walkthrough, long
enough that showing it as a single article would mean scrolling through
the whole thing to reach any one chapter, since `egui_commonmark` 0.17
has no anchor-link/jump-to-heading support at all (checked directly
against its source before deciding this, not assumed). Splitting on `"##
"` headings gets a real chapter sidebar instead, while `docs/LEARN_THE_
CODE.md` stays exactly one file on disk - the same "one real place this
content lives" guarantee every other article already has, just
implemented with one extra step for this one doc.

**Gotchas:**
- **The split only recognizes headings at exactly `"## "` (level 2)** -
  a `"### "` (level 3) heading inside a chapter is correctly *not* a
  split point (there's a dedicated test for this), which is why every
  chapter in this guide uses `###` for its own internal subsections
  rather than `##`. Using `##` for a subsection by mistake would silently
  fragment that chapter into several separate Codex entries.
- **`Article`'s `title`/`category`/`content` are all literally `&'static
  str` byte-slices of the one embedded `LEARN_THE_CODE_TEXT` constant**,
  not owned `String`s - splitting never allocates new text, only
  computes new start/end byte offsets into the same compiled-in data.
  This is what makes `all_articles()`'s `OnceLock` cache cheap to build
  once and keep for the life of the process.

### `build.rs` - Windows icon/version embedding

**Purpose.** A `cargo build.rs` script, not part of the app's own
runtime code at all - on Windows only, it embeds the app icon plus basic
version/description metadata directly into the compiled `.exe`'s own PE
resources, via the `winresource` crate.

**Key items:** checks `CARGO_CFG_TARGET_OS == "windows"` and no-ops
entirely otherwise. Sets the icon from `assets/icons/abyssal-cdg-icon.ico`,
overrides `ProductName`/`FileDescription` (winresource's own default
`ProductName` is the crate name, `"abyssal-cdg"`, not this app's real
display name). A failure here is reported as a `cargo:warning`, not a
hard build error - a broken taskbar/Alt-Tab icon isn't worth failing the
whole Windows build over.

**Callers/callees.** Invoked automatically by `cargo build` on every
Windows build (that's what a `build.rs` is - no explicit call site).
Calls `winresource` directly.

**Gotchas:** this is a *separate* concern from `cargo packager`'s own
`icons` config in `Cargo.toml`, which only sets the *installer's* icon
(the `.msi`/setup `.exe`) and Start Menu shortcut - `cargo packager`
never touches the compiled binary's own PE resources. Without `build.rs`,
the installed app's actual `.exe` (taskbar, Alt-Tab, "Open File
Location," Add/Remove Programs) would show Windows' generic executable
icon regardless of what the installer itself looks like.

### `scripts/build-ffmpeg.sh` - building the bundled `ffmpeg`

**Purpose.** Builds this project's own LGPL-only `ffmpeg` (no x264/x265)
from source, along with everything it links against: `openh264`
(headers/ABI only - see the DSP/ML chapter's `ffmpeg_path.rs` section for
why the *runtime* library is a separate download), LAME (MP3 encoding),
dav1d (software AV1 *decoding*), and SVT-AV1 (AV1 *encoding*). Run by the
release workflow for all 4 platforms from one script, with platform
differences handled entirely through environment variables rather than
forking the script itself.

**Key items/pinned versions:** `FFMPEG_VERSION` (`n7.1`), `LAME_VERSION`
(`3.100`), `DAV1D_VERSION` (`1.4.3`), `SVT_AV1_VERSION` (`v2.3.0` -
pinned *below* v3.0.0 deliberately, see Gotchas), `OPENH264_VERSION`
(`2.6.0`, must match `ffmpeg_path.rs`'s own pinned version exactly, since
the two need to agree on the C ABI). `OPENH264_OS` auto-detection -
reproduces openh264's own Makefile's exact `uname`-based formula rather
than guessing a platform name independently. Per-library build steps in
order: openh264 (built, then discarded - never bundled), LAME (static),
dav1d (static, via Meson), SVT-AV1 (static, via CMake), then `ffmpeg`
itself (`--disable-autodetect --disable-gpl --disable-nonfree
--enable-static --disable-shared`, plus `--enable-libopenh264`/
`--enable-libmp3lame`/`--enable-libdav1d`/`--enable-libsvtav1`).

**Callers/callees.** Run by `.github/workflows/release.yml` for all 4
release targets (see the "Build, Test, CI & Release" chapter). Not
invoked by `cargo build`/`cargo test` at all - none of its output is a
build-time dependency of this crate.

**Non-obvious design decisions and gotchas (this script accumulated
several real, CI-discovered fixes - each is worth knowing before
touching the build):**
- **`SVT_AV1_VERSION` is pinned below v3.0.0 because v3.0.0 made a
  breaking API change** (`svt_av1_enc_init_handle`'s signature, and a
  renamed/removed config field) that the pinned `ffmpeg` version's own
  `libsvtav1.c` wrapper (written before that change) doesn't know about
  - a newer SVT-AV1 tag fails with a real compile error, not something
  fixable by any flag. The `ffmpeg` version and the SVT-AV1 version are
  coupled to each other, not independently upgradable without also
  patching `libavcodec/libsvtav1.c` to match.
- **`--disable-autodetect` is load-bearing, not tidiness** - without it,
  `./configure` silently links against whatever matching-named codec
  libraries happen to already be installed on the *build machine*,
  discovered the hard way when a build host with its own system ffmpeg/
  codec packages produced a binary linked against *those* instead of the
  LGPL-only ones this script just built, including at least one nonfree
  codec none of this script's own flags requested.
- **`openh264`'s own build bakes a *versioned* library name into what it
  produces** (`libopenh264.so.8`, or an absolute build-machine path on
  macOS) - harmless for openh264's own releases, but this copy is never
  actually shipped (only linked against for headers/ABI), so what
  matters is that `ffmpeg`'s own build records a *simple, fixed* expected
  filename matching exactly what gets bundled/downloaded at runtime. Linux
  gets this via a Makefile override (`SHAREDLIBSUFFIXMAJORVER=so`, with a
  self-referential-symlink side effect fixed up immediately after);
  macOS needs a different fix (`install_name_tool -id`, since its
  install-name is an absolute build path, not a simple suffix) - verified
  end-to-end on Linux with `readelf` and a real build+link+run+encode
  test against Cisco's actual binary swapped in; the macOS path is
  written from documented flags but hasn't been run outside this
  project's own CI.
- **`USE_ASM=No` for openh264 is scoped to macOS arm64 *only*, not
  applied more broadly** - its NEON assembly failed to compile on the
  GitHub Actions macOS arm64 runner's toolchain (a known openh264/Apple
  Silicon issue). Disabling it for the macOS x86_64 cross-compile target
  instead *broke that build*: openh264's own Makefile only adds the
  `-arch x86_64` flag inside its `USE_ASM=Yes` branch, so disabling asm
  there silently dropped the architecture flag entirely, producing a
  host-arch library that `ffmpeg`'s own link-time check correctly
  rejected as "not found." A real example of a fix for one platform
  breaking a different one, caught by a real CI run, not predicted in
  advance.
- **Every `eval ./configure ...` (not a plain unquoted expansion) exists
  so a value like `FFMPEG_CONFIGURE_EXTRA`/`LAME_CONFIGURE_EXTRA` can
  itself contain a quoted, space-containing argument** (e.g.
  `--cc="clang -arch x86_64"` for the macOS cross-compile case) and have
  that quoting actually respected - a plain unquoted expansion word-splits
  on every space regardless of quotes, which is exactly what broke the
  first real CI run of the macOS cross-compile case.
- **The Linux recipe (no cross-compile flags at all) is the one that's
  actually been run and verified end-to-end**; the macOS cross-compile
  and Windows/MSYS2 paths are written from each tool's own documented
  flags but hadn't been exercised for real outside this project's own CI
  until the release workflow itself ran them - see the script's own
  top-of-file comment for the exact scope of what's verified vs. what's
  "should work, per the docs."

## Host Mode: `src/host/`

Everything up to here is about *making* karaoke files. Host mode is the
app's second job: **running a karaoke night** with files you already
have. It keeps a searchable library of a folder of karaoke files, runs
the singer rotation, plays songs on a TV, plays background music between
singers, prints a songbook, and takes song requests from guests' phones.
The user guide is [HOST_MODE.md](../HOST_MODE.md); this chapter and the
next are about how it's built.

All of it lives in one folder, `src/host/`, as 32 modules under one
parent, `host/mod.rs`. Three things keep it separate from the editor:

- **It's a Cargo feature.** `main.rs` declares it as
  `#[cfg(feature = "host")] mod host;`, and the `host` feature is on by
  default. `cargo build --no-default-features` builds the editor alone,
  with none of Host mode's code or dependencies. CI builds and tests
  both ways.
- **It's off until the user turns it on.** A one-time prompt after the
  first-launch disclaimer, and a **🎤 Host** button in the editor's top
  bar. When it's off, nothing in `src/host/` runs: no threads, no file
  watching, no network.
- **It only borrows three editor modules**: `audio.rs` (decoding audio
  files), `cdg_decode.rs` (playing `.cdg` graphics) and `ffmpeg_path.rs`
  (finding the bundled `ffmpeg`, for video). Nothing in the editor
  depends on `host/` except `main.rs`, which owns one `host::HostState`.

### How `main.rs` hands over

In `main.rs`, eframe's `logic()` runs Host mode's night before every
frame, and also while the window is minimized or hidden behind others:

```rust
fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
    #[cfg(feature = "host")]
    self.host.logic(ctx);
}
```

Then in `ui()`, right after the editor's own housekeeping:

```rust
#[cfg(feature = "host")]
{
    self.host.draw_prompt(ctx, self.show_disclaimer_modal);
    self.host.singer_screen(ctx);
    if self.host.is_active() {
        // ... pause the editor's audio ...
        for request in self.host.ui(ui) {
            match request {
                host::HostRequest::OpenCodex => self.codex_open = true,
                host::HostRequest::OpenInEditor(source) => {
                    self.open_from_library(source)
                }
            }
        }
        self.draw_codex(ctx);
        self.draw_disclaimer_modal(ctx);
        return;
    }
}
```

Three things to notice:

1. **`logic` runs every frame, whichever screen is showing, and also
   when no frame is drawn.** A song playing on the TV keeps playing,
   and phones keep getting answers, even while the operator is in the
   editor. eframe doesn't call `ui()` at all while the window is
   minimized or covered (macOS, and Wayland compositors, stop asking
   for frames then), but it still calls `logic()` whenever something
   asks for a repaint, as the phone link's thread does for every
   message. Up to 0.4.0 the night ran from `ui()`, so minimizing the
   app froze the room: phones couldn't join, queue or send photos.
   `logic()` mustn't draw. The singer screen, a window of its own, is
   registered from `ui()` but draws itself (see `screen_window.rs`), so
   it keeps playing while the main window is covered.
2. **When the Host screen is showing, `ui()` returns early**, before the
   editor's keyboard shortcuts. Otherwise Space would tap lyrics behind
   the Host screen.
3. **Host mode asks for things it can't do itself.** `HostState::ui`
   returns a list of `HostRequest`s (`OpenCodex`, and `OpenInEditor` for
   a library song, see `to_editor.rs` below) for `main.rs` to carry out,
   rather than reaching into the editor's state.

**Gotcha:** "New Project" rebuilds the whole app state with
`*self = KaraokeApp::new()`, and `HostState` is part of that state.
`start_new_project` moves the running `HostState` out first and back in
after, so starting a new project mid-show doesn't stop the player, the
music or the phone room.

### The shape of Host mode

```
main.rs: KaraokeApp
  └── host::HostState  (mod.rs)      settings (host.json), the windows
        ├── Library    (worker.rs)   ─── "host-library" thread: scans,
        │     snapshot() -> Arc<LibraryIndex>       watches, rescans
        └── Night      (night.rs)    everything about tonight
              ├── Show      (rotation.rs)   singers, queues, who's next
              ├── Player    (player.rs)     ─── loader / ffmpeg threads
              ├── MusicLibrary (music.rs)   ─── music folder thread
              ├── OtherApps (mediactl.rs)   ─── media controls thread
              └── Phones    (phones.rs)     the phone room
                    └── RelayLink (relay.rs) ─── "host-relay" thread
                        or LocalServer (local.rs) ─── "host-local" thread,
                                                      one per phone
```

Every long-running piece of work has its own thread and talks to the UI
thread without ever making it wait: the library through a shared `Arc`
snapshot, the player, music and relay through channels. The UI thread
owns all the state (`Show`, the guests, the settings) and is the only
thing that changes it. That one rule is why the rotation logic can be
plain, single-threaded code with exact tests.

### `mod.rs` - `HostState`, the Host screen

**Purpose.** The entry point: Host mode's settings, the on/off prompt,
the Host screen's layout, and its windows (Host settings, the songbook,
Phones).

**Key items:**

- `HostState` - owns the `HostSettings`, the `Library` handle and the
  `Night`, both `Option`s that are `None` while Host mode is off.
  `ensure_running` (called every frame from `background`) starts them
  when Host mode is on.
- `turn_off` drops the `Library` and the `Night`. Dropping them is what
  stops their threads (see the `Drop` impls below).
  `turn_off_and_remove_data` also deletes Host mode's own files through
  `settings::remove_data`, and never touches song or music folders.
- `ui` draws the Host screen: the top bar, the transport and rotation
  (from `night.rs`), and the library view (`ui.rs`). The library view
  doesn't change anything itself. It returns `ViewAction`s, and
  `HostState::apply` carries them out (saving settings, sending
  commands to the library thread).
- `SettingsTab` - the Host settings window's tabs: Library, Playback,
  Background music, Phones, Host mode.
- The top bar's windows each live in their own module and are drawn
  from here: Phones (`phones_ui.rs`) and Song requests (`asks_ui.rs`).

**Gotcha:** some settings exist in two places. `HostSettings` (saved
in `host.json`) holds the player, music and phone settings, and `Night`
keeps its own working copies. The Playback and Background music tabs
edit `Night`'s copies, and `sync_prefs` copies them back into
`HostSettings` and saves, but only once no mouse button is held, so
dragging a volume slider doesn't write `host.json` on every frame. The
Phones tab goes the other way: it edits `settings.phones` and copies it
into `night.phone_prefs`. If you add a setting `Night` reads, follow
whichever pattern its tab uses.

### `settings.rs` - `host.json`

**Purpose.** Host mode's own settings file, kept apart from the editor's
`preferences.json` so "remove Host data" can't touch editor settings.

**Key items:** `HostSettings` (enabled, prompt shown, library folders as
`SavedRoot`s, `PlayerPrefs`, `MusicPrefs`, the songbook's options and
`PhonePrefs`); `HostSettings::load_from`/`save_to`; `data_dir(app_id)`
(the same folder `eframe` uses for the editor's files); and `remove_data`,
which deletes `host-library.json`, the library cache, `show.json`,
`host-phones.json` and `host-requests.json`, and writes a fresh `host.json` with Host mode off
(remembering that the prompt was already shown, so it doesn't ask
again).

`PhonePrefs` also has the song request settings (`asks`, the host's own
`ask_link` page, and whether and how its QR code shows), and `QrLook`,
the size, brightness and `QrCorner` of the codes on the singer screen.
`QrLook::clamped` keeps a hand-edited `host.json` within the sliders'
ranges. `PlayerPrefs::screen_pos` is where the singer screen was last,
so it opens there again.

**Gotcha:** every field has `#[serde(default)]`, so a `host.json` from an
older version (missing newer fields) still loads. Keep it that way when
adding one. A field whose default isn't the type's own default needs
`#[serde(default = "...")]` (or a struct-level `#[serde(default)]` with a
`Default` impl), or an old file gets `false` or `0` where the app
expects something else. The reverse is sometimes what you want:
`Options` has no struct-level default, so a `show.json` saved before
auto-advance was on by default still reads `auto_advance_secs: null`
and keeps it off (a test checks this).

### The library: `library.rs`, `naming.rs`, `store.rs`, `worker.rs`

These four turn "a folder somebody pointed at" into a list of songs with
stable numbers.

**`library.rs` - one folder at a time.** `scan_folder(dir)` lists one
folder (not recursively) and returns a `FolderScan`: the `FoundSong`s
in it and anything `Skipped` (with a reason). It pairs files into songs:
a video on its own, a `.cdg` with an audio file of the same name, or an
MP3+G `.zip` (checked with `classify_zip`, which reads only the zip's
directory and wants exactly one `.cdg` and one audio file inside). When
none of those is there, an Abyssal project (`.abyzl`) is a song too, and
so is an `.lrc` or UltraStar `.txt` with its audio (`is_ultrastar` peeks
at a `.txt`'s first line, since most text files aren't lyrics).
`SongFiles` holds which files make up a song, `playable()` says whether
Host mode can play them, and `rendered()` says it's one of those played
by rendering it (see `player.rs` below). Nothing here panics on odd input:
an unreadable folder or a broken zip becomes a `Skipped` entry.

**`naming.rs` - file name to artist and title.** Pure functions, tested
with a big table of real-world-style names. `split` strips noise
(`[Karaoke]`, leading track numbers), pulls out a disc ID
(`SC8125-03`), and splits on the separator. Then `resolve` decides which
side is the artist. With `NameOrder::Auto`, `decide_order` looks at the
whole folder: a side matching the folder's name is the artist; otherwise
the side that *repeats* across the folder is (an artist has many songs,
a title usually appears once).

**`store.rs` - what's remembered: `host-library.json`.** Each song's
**number**, the operator's name fixes, and per-folder "swap artist and
title" choices. Numbers are the whole point: a guest writes "1234" on a
slip, so a song must keep its number forever. `Store::reconcile` gives
new songs the next number (`next_number` only ever grows, so a number is
never reused) and follows renamed or moved files two ways: rename events
from the file watcher (`Store::rename`), and as a fallback, matching a
song that disappeared to a new one with the same size, modification time
and extension. Entries unseen for `FORGET_AFTER_DAYS` (180) are dropped.

**`worker.rs` - the library thread.** `Library::start` spawns the
`host-library` thread, and the UI gets:

- `snapshot()` - the latest finished `LibraryIndex` (every `Song`, ready
  to show and search), as an `Arc`. The thread builds a whole new index
  and swaps the `Arc` inside a `Mutex`; the UI clones the `Arc` (cheap)
  and reads it without holding any lock. `LibraryIndex::generation`
  goes up with each publish, so the UI (and the phones) can tell when
  to refresh.
- `status()` - what the thread is doing, for the status line.
- `send(Cmd)` - commands over a channel: new folders, a rescan, name fixes.

**Duplicates** are marked as the index is built: `mark_copies` walks the
songs (already sorted by folded artist and title, so copies sit next to
each other) and gives every copy `copies` (how many) and, for all but
one, `copy_of` (the number of the copy guests see: one that plays, a
video before a zip before a `.cdg`, then the lowest number).
`Song::listed()` is what the songbook and the phones' song list filter
on, so a guest sees each song once while the host still sees every copy.

Inside, `Worker::run` waits for commands with a timeout. It drains
everything already queued, so a burst of watcher events becomes one
rescan, and it runs a periodic rescan every `PERIODIC_RESCAN` (5 minutes).
A periodic rescan only re-lists folders whose modified time changed. Once
an hour it's a deep one that lists every folder, because a file replaced
in place doesn't change its folder's time. File watching uses `notify` and
`notify-debouncer-full`, but the periodic rescan is the safety net:
watchers miss changes made by another computer on a network share, and
can fail outright on a huge tree.

**Rust worth noticing:**

- **Surviving its own bugs.** `supervise` runs the worker inside
  `std::panic::catch_unwind(AssertUnwindSafe(...))`. If it panics, the
  message goes into `Status::error`, and the worker restarts after 2
  seconds, up to `MAX_RESTARTS` times. A bug in scanning becomes "the
  library isn't updating" on screen, not a crash in the middle of a
  show.
- **`impl Drop for Library`** stops the thread when the handle is
  dropped: set an `AtomicBool`, send `Cmd::Shutdown`, and wait up to 3
  seconds. That's why `turn_off` only has to drop it.
- **Recovering a poisoned lock.** The helper `lock` is
  `m.lock().unwrap_or_else(|e| e.into_inner())`. A `Mutex` is "poisoned"
  when a thread panicked while holding it; this takes the data anyway,
  because a half-finished status line is better than a second panic.

### `cache.rs`, `netfs.rs`, `search.rs`, `ui.rs`

**`cache.rs` - a head start.** Saves the last scan as
`host-library-cache.json`, so a 16,000-song library on a NAS is on
screen the moment Host mode opens. The worker then only re-lists folders
whose modified time changed (`library::dir_mtime`). The cache is only
ever a head start: a missing, damaged or out-of-date one is ignored and
the library is scanned as usual.

**`netfs.rs` - is this on a network share?** `is_network(path)` checks
the file system type (from `/proc/self/mountinfo` on Linux and the
output of `/sbin/mount` on macOS) against a list of network file
systems; on Windows it asks `GetDriveTypeW` whether the drive is
remote. The UI marks those folders 🌐 and explains that changes made
from other computers arrive with the periodic rescan.

**`search.rs` - forgiving search.** `normalize` folds case, accents,
`&`/`and`, `feat.`/`ft.`, punctuation, and Cyrillic or Greek letters that
look like Latin ones (`LOOKALIKES`), so typing "suicide" finds a title
written with a Cyrillic `с`. Each `Song` stores its folded `search_key`.
`Query::score` ranks a match: 0 for the song number itself, 1 if every
word typed starts a word in the key, 2 if every word appears somewhere.
The phone page has a JavaScript copy of the same folding, so search on a
phone finds the same songs.

**`ui.rs` - the library view.** Draws the folder list, the first-scan
preview ("does this look right?", with a button to swap artist and
title), the status line, the
search box and the song table, sortable and virtualized so 16,000 rows
scroll smoothly. It reads a snapshot and returns `ViewAction`s; it never
changes anything itself.

**`to_editor.rs` - "Open in the editor".** `source_for(song, known)`
decides what a song opens as: an `EditorSource::Project` (an `.abyzl`
with the same name beside the song, or one of the editor's recent
projects with the same folded artist and title: `known_projects` reads
those when the Host screen opens), or an `EditorSource::Cdg` (its audio
and `.cdg`, for a song made elsewhere), or nothing for a video or zip
with no project, in which case the menu item is disabled and says why.
In `main.rs`, `open_from_library` asks about unsaved work like any
project load, then `open_song` starts a project with the audio and
keeps the `.cdg` in `song_cdg` for the "Import timing from this song's
.cdg" button.

### The night: `rotation.rs` and `showfile.rs`

**`rotation.rs` - who sings next.** The biggest piece of pure logic in
Host mode: no egui, no files, no clock. `Show` holds the singers
(`Singer`, each with a `queue` of `Entry`s), the round-robin `cycle`,
the song playing now (`Current`), and tonight's `history`. Everything
changes through methods: `add_singer`, `queue_song`, `move_entry`,
`set_away`, `play_next`, `start_next`, `finish_current`, `new_night`...
Each returns a `Result<_, ShowError>` instead of trusting its caller. The
operator's buttons, the phones and the saved file all go through the
same methods.

`upcoming()` works out the next turns for the current `Style`: round
robin with newcomers slotted in right after the current song (the
default), plain round robin, fair play (whoever has sung least),
first come first served, or manual. The module docs walk through an
example cycle.

**Rust worth noticing:** *time is a counter.* Instead of reading the
system clock, `Show` has a `clock: u64` that `tick()` bumps on every
change, and "when" means "at which tick". Tests are then exact and
repeatable: no sleeping, no "roughly 2 seconds later".

`Options` holds the rotation settings, among them
`auto_advance_secs: Option<u32>`, the countdown to the next singer
(`None` = off). It's `Some(30)` by default, and `auto_advance_delay`
remembers the number of seconds while it's off, so the **⏭ Auto**
switch can turn it back on with the same delay. That countdown is for
starting after a break; `intro_secs` (5 by default) is how long the
singer screen introduces the next singer when a song ends and someone
is already up (0: straight on; see `Night::song_ended`).

`line_up()` is `upcoming()` and then, in the round-robin styles, more
rounds the same way round until every queued song is placed: the
phones' Line-up shows each turn, not just the next round.

**Gotcha:** a singer joins the cycle when they queue their first song,
not when their name is added. Someone who takes ten minutes to choose
shouldn't find their newcomer slot already gone.

**`showfile.rs` - surviving a crash.** `save(dir, show)` runs after
every change to the show. It writes `show.json.tmp`, flushes it to
disk, keeps the previous save as `show.json.bak`, then renames the new
one into place, so at every instant at least one complete copy exists.
`load` tries the save, then the temp file, then the backup. If the
power goes out mid-song, the night comes back where it was.

### `player.rs` - playing a song

**Purpose.** Plays a library song (a video, a `.cdg` with its audio, an
MP3+G zip, or a project or lyrics file rendered to CD+G) and hands out
the picture for the singer screen.

**How it works:**

- **Audio is the master clock.** It's decoded whole into memory
  (through `audio::open_decoder`, which uses symphonia) and played with
  a `rodio` `Sink`. Everything visual follows the audio position, and
  nothing ever slows the sound down for the picture.
- **CD+G** graphics are decoded from the `.cdg` bytes at the audio
  position each frame, with `cdg_decode::CdgPlayback`, the same decoder
  the editor's exact preview uses.
- **Video** comes from the bundled `ffmpeg`. `VideoStream::spawn` starts
  an `ffmpeg` process that scales the video to the chosen height,
  letterboxes it to 16:9, and writes raw RGBA frames to a pipe. A
  `host-video` thread reads frames into a `sync_channel(VIDEO_QUEUE)`
  (8 frames). `frame()` shows the one matching the audio time, drops
  late frames, and keeps early ones for later.
- **The picture is shared.** `PictureFeed` (`Player::feed()`) holds the
  song's picture source and a `Clock`: the audio position, when it was
  read, and the speed. `Player::sync_clock` sets it from the `Sink` every
  frame (and on pause, seek, stop and key changes), and
  `PictureFeed::frame()` reads the picture at `pos + elapsed * rate`. So
  the singer screen's own window can ask for the picture between the
  main window's frames, or while the main window isn't drawing at all.
- **Loading never blocks.** `play` and `preload` hand the work to a
  `host-load` thread (`spawn_load`) and get a channel back. `night.rs`
  preloads the song that's up next, so when its singer is called, it
  starts at once.
- **Background music** has its own track (`music_play`,
  `music_set_volume`...), played next to the karaoke song so the two
  can cross-fade. It's streamed from the file, so its loudness is
  measured in a pass of its own (`music_level`, the first five minutes)
  before it starts. `night.rs` deals the next track early and has it
  measured meanwhile (`music_prepare`), so there's no gap between tracks.
- **Quiet songs** may need turning up further than their peaks allow. The
  song's sound goes to the speakers through `limiter.rs`, which knows how
  much it's turned up (`Drive`) and eases down just the peaks that would
  distort. The whole song is in memory, so it can look a few milliseconds
  ahead without a delay. `loud_report.rs` measures many songs in the
  background to show what leveling does to a library.
- **Projects and lyrics files** play as the CD+G an export would write.
  `load_media` (on the loader thread) calls `render_for_host` in
  `main.rs`, which builds `ExportInputs` for the song (`from_project`,
  the same as batch export, or `lyric_file_inputs` for an `.lrc` /
  UltraStar file) and runs the CD+G steps of `run_export`, lead-in
  included. The player then puts that lead-in's silence before the
  decoded audio (`pad_start`), as the export pads its audio file. A test
  in `main.rs` checks the result is byte for byte the exported `.cdg`.
- **Key and tempo** (`set_adjust`) hand the song's audio to a
  `host-key` thread running `keyshift::process`, and the song carries on
  meanwhile. When the new audio arrives, `swap_audio` starts it in a new
  `Sink` at the same point in the song. A song that starts in a
  singer's key waits for it (`is_loading` stays true) instead of
  starting in the wrong one. `media_audio` keeps the original, so every
  change starts from it, and dropping the `Shifting` job sets its cancel
  flag.

**`keyshift.rs` - the key changer.** Pure audio processing, no egui and
no threads of its own. A key change of `k` semitones is a time-stretch
by `p = 2^(k/12)` followed by resampling by `p`: same length, every
frequency times `p`. A tempo change is the stretch alone. The stretch is
a phase vocoder (FFT frames 4096 samples long, put back together a
different distance apart, each frequency's phase advanced to match),
with *identity phase locking*: only the peaks advance by their own
frequency, and the bins around each peak keep their phase relation to
it, which keeps instruments from sounding smeared. The resampler is a
windowed sinc read from a table, low-passed when the pitch goes up so
nothing folds back. The tests measure a sine's frequency and length
after each change.

**Rust worth noticing:**

- **A bounded channel is a speed limit.** With `sync_channel(8)`, the
  reader thread's `send` waits when 8 frames are already queued. So
  `ffmpeg` can't race ahead and fill memory with frames; it's held back
  by the pipe until the picture catches up.
- **Draining stderr.** A second thread keeps the first 8 KB of `ffmpeg`'s
  error output (for the "why no picture" message), then reads and throws
  away the rest. If nobody read it, `ffmpeg` would block once the pipe
  filled.

**Gotcha:** `ffmpeg` will happily open a playlist (`.m3u8` and friends)
and fetch whatever it lists, including web addresses. Library folders
hold downloaded files, and a project's audio path can name any file, so
every `ffmpeg` run here puts `LOCAL_FILES_ONLY` (`-protocol_whitelist
file`) before its `-i`: it may read files from disk and nothing else.
It's an *input* option, so it has to come before `-i`, not after. The
test `ffmpeg_reads_library_files_from_disk_only` points a playlist at a
local listener and checks nothing connects.

**Gotcha:** a video that won't decode (AV1, for one, in this `ffmpeg`
build) still plays its sound. The picture area says why
(`picture_error`) instead of failing the whole song.

**Gotcha:** with a tempo change, the `Sink`'s position isn't the song's.
`position()` multiplies by the speed and `seek()` divides by it, so
everything outside the player (the progress bar, the CD+G and video
frames) works in the song's own time and never needs to know.

### `display.rs` - the singer screen

**Purpose.** What the TV shows. `draw(painter, rect, screen, codes)`
draws one `Screen`: `Picture` (the song's picture, or why there isn't
one), `UpNext` (singer, their photo if they added one, song, countdown)
or `Idle` (the next few singers and the music playing). The same function draws the small preview in the
operator's window, so what the operator sees is what the room sees.

Over the host's picture, words get a dark box (`panel_behind`), as dark as
the host set it (`Look::box_pct`). As it fades, `outlines` goes through the
text already drawn and puts dark copies of it, shifted a little in twelve
directions, in a spot reserved behind it.

What the host arranges is kept as shares of the screen, so it looks the
same on any TV and on the preview. `collage.rs` has the pictures on top
(copied to the data folder, dragged and sized on the preview), `slides.rs`
draws each spot (one picture, or several that fade in turn, timed by the
clock alone so every view shows the same one), and `layout.rs` says how far
the title, sign-up line and music line are from their usual places. Words
that were moved get a box of their own.

`codes` is a `Codes`: the QR code `Card`s to show (each a texture and a
caption: the Wi-Fi code, the phone room's, the host's own request
page), plus their size, brightness and `Corner`. They're drawn on the
`UpNext` and `Idle` screens, and over a song's `Picture` too when
`during_songs` is set (the host's **Keep them on screen during songs**).
`card_layout(rect, n, size_pct, corner, clear)` works out where the
cards go: one per corner, the first card in `corner` and the others in
the next corners round (`CORNERS`: bottom right, bottom left, top left,
top right). It shrinks them so a card never takes more than 45% of the
screen's width, two on the same side never meet, and a card in a top
corner never comes within `clear` of the middle (on the `UpNext` screen
with a photo, the photo's half-width, so a code never covers the
singer's face). It's a pure function, so a test checks every starting
corner and number of codes. `Night::owned_codes` puts the room's code first,
so it gets the corner the host chose. Brightness is a gray tint on the
white card and the code, so the dark modules stay black and the code
keeps its contrast.

### `screen_window.rs` - the singer screen's window

The singer screen is a separate egui viewport (a second OS window),
which the operator drags onto the TV and makes fullscreen. It's a
*deferred* viewport (`show_viewport_deferred`): it gets its own redraws
and draws itself from its own callback. An *immediate* viewport, which
it was until 0.4.6, is only drawn during the main window's `ui()`, and
when a compositor (Wayland especially) stops giving a covered window
frames, eframe stops calling `ui()`: the TV froze whenever a browser
covered the app.

A deferred viewport's callback must be `Send + Sync + 'static`, so it
can't borrow `Night`. `ScreenShare` is an `Arc<Mutex<ScreenState>>`
both sides hold: `Night::update_screen` (from `logic()`) writes what to
show (`ScreenView`: `Picture`, `UpNext` or `Idle`), the QR codes
(`OwnedCodes`) and fullscreen; the window's `window_ui` pumps the
`PictureFeed` into its texture, draws with `display::draw`, and leaves
what the operator did (double-click, F11 or Ctrl+Cmd+F, Esc, close, moved)
and whether the window is really fullscreen (`is_full`: a Mac's green
button changes that without asking, see `really_full` in `night.rs`) in
`events` for `update_screen` to act on. It hides the mouse pointer over
the window, shows a short "double-click or F11" (on a Mac, Ctrl+Cmd+F) hint when the pointer
moves (`draw_screen_hint`), and its position goes into
`PlayerPrefs::screen_pos` while it isn't fullscreen, to open it there
next time.

**Gotcha:** CD+G pictures are 300x216 pixels. Stretched straight to a
TV's size with nearest-neighbour, some source pixels become one screen
pixel wider than others, and letters look uneven; smoothed instead,
they blur. `screen_window.rs` does both in turn: `upscale_pixels`
repeats each pixel 3x3 (`PIXEL_ART_SCALE`), and the texture is then
drawn with linear filtering, which only softens each pixel's edge.

### `night.rs` - the operator's controls

**Purpose.** Ties the rotation, the player, the singer screen, the music
and the phones together, and draws the operator's controls: the
transport bar (`transport_ui`) and the rotation panel (`rotation_ui`).

**`Night::logic`, every frame** (and while the window is hidden):

1. Handle player events (`player.poll()`): a song started, ended or
   failed. A failed song goes back into its singer's queue with a
   message for the operator.
2. Run the auto-advance countdown, if one is set: start it when someone
   is next and nothing is playing, unless the next singer is on hold.
   (When a song ends with someone up, `song_ended` starts them straight
   away, or after the `intro_secs` introduction.)
3. Preload the next song.
4. Set the picture's clock (`player.sync_clock()`) and tell the singer
   screen what to show (`update_screen`).
5. `music_tick` - fade the background music out for a song and back in
   afterwards. A karaoke song waits (`deferred`) until the music has
   faded, so the two never collide.
6. `phones_tick` - let `Phones` handle what phones sent and send what
   changed (see the next chapter). Song requests go into the `AskBook`,
   and when the library changes (or a request comes in),
   `AskBook::match_library` looks for requests a song now matches; each
   one's guest is told with `RoomLogic::ask_found`.
7. Save the show if it changed.

The singer screen draws itself, in its own window (`screen_window.rs`).

**Gotcha:** the hold. `hold: Option<Option<EntryId>>` is `Some(next)`
when the operator wants the next singer to wait: after **Wait**,
**⏹ Stop**, **↩ Put back**, or a song that failed. It records *who* was
next (`Some(None)` when nobody was), and is released when the next entry
changes or a song starts. Holding a person rather than setting a flag
matters: a failed song goes back to the front of its singer's queue, and
a plain "hold" flag would be cleared by that very change. A night also
starts held (`Night::new` computes who's next before anything runs), so
reopening the app mid-show never starts a song by itself.

**Gotcha:** music only plays while someone could hear it on purpose:
while the Host screen is showing or the singer screen is open
(`host_visible || self.screen_open`). Leaving Host mode on while making
karaoke files in the editor shouldn't start music in the background.

### Background music: `music.rs` and `mediactl.rs`

**`music.rs` - from the host's own folders.** `MusicLibrary::start` scans
and watches the music folders on a thread of its own. `Shuffle` deals
tracks out in shuffled order, each once before any repeats, and is
seeded from the clock (`Shuffle::with_seed` gives tests a fixed order).
The fades live in `night.rs`.

**`mediactl.rs` - or from the app already playing.** The other music
source: Spotify, Apple Music or a browser tab, controlled through the
operating system's own media controls. A private `trait Backend` has one
implementation per system, each in a `#[cfg(...)]` module: MPRIS over
D-Bus plus the PulseAudio/PipeWire mixer on Linux, the System Media
Transport Controls plus WASAPI on Windows, and AppleScript for Spotify
and Music on macOS. `OtherApps` runs the backend on its own thread,
because system calls can be slow (AppleScript especially) and the UI
must never wait on them. It only touches apps that were playing when a
song started, and only resumes what it paused itself.

**Rust worth noticing:** *one interface, a different body per system.*
`backend()` exists once per `#[cfg(target_os = ...)]` module and returns
a `Box<dyn Backend>`. The code using it never mentions an operating
system. A fourth `#[cfg(not(any(...)))]` version returns an error, so
the crate still compiles on other systems.

### The songbook: `songbook.rs`, `pdf.rs`; and `zipread.rs`

**`songbook.rs`** turns a `LibraryIndex` into `Entry`s and writes them as
a printable PDF (`pdf()`) or a single web page with search (`html()`).
Every song shows its number, the same number a guest can write on a
request slip. The web page escapes every name it writes, because song
names come from file names, and file names come from anywhere.

**`pdf.rs`** is a small PDF writer: text, lines and gray levels, which
is all the songbook needs. The DejaVu fonts are compiled into the app
with `include_bytes!` and embedded whole in each PDF. Text is written by
glyph number (`Identity-H`), with a `ToUnicode` map so the PDF stays
searchable and copyable. Characters DejaVu hasn't got come from the app's
Chinese, Japanese and Korean font (`ui_fonts::CJK`). That one is 16 MB, so
only the characters a songbook uses go into its PDF (`cff_part`).

**`zipread.rs`** reads MP3+G zips: it lists entries from the zip's
central directory and extracts one, stored or deflated. Entries are only
ever extracted into memory, never onto disk, with a size cap
(`MAX_ENTRY`), so a hostile zip can't write files anywhere.

## Host Mode: Phone Requests

Guests scan a QR code, search the song list on their phone and put
themselves in line. That needs three programs working together:

```
 guest's phone                    the relay                      the host's computer
 (relay/src/phone/)               (relay/src/worker.js)          (src/host/)

 phone.js  ── WebSocket ──>  Worker + one "Room"  <── WebSocket ──  relay.rs (RelayLink)
 (browser)  <──────────────  Durable Object per   ──────────────>   phones.rs (Phones,
                             room: routes sealed                     RoomLogic)
                             messages, reads none                    -> rotation.rs (Show)
```

- **The phone page** is a small web page (HTML, CSS and plain
  JavaScript, no framework) that the relay serves.
- **The relay** is a Cloudflare Worker. Phones and the desktop both
  connect *out* to it, so guests can be on any network (mobile data
  included) and the host never has to open a port on their router.
- **The desktop** is the only authority. A phone can only *ask*; every
  request is checked in `phones.rs` and applied through the same
  `Show` methods the operator's buttons use.

Everything between the phones and the desktop is **end-to-end
encrypted**: the relay passes along messages it can't read. SECURITY.md
has the full threat model, including what this design deliberately
doesn't protect against.

With no internet, there's a second way: **local-only mode**, where the
desktop app *is* the relay, for phones on its own Wi-Fi (`local.rs`,
below). Everything else in this chapter works the same in both modes.

### Two layers of messages: `protocol.rs`

**Purpose.** Defines every message, in two layers:

- **The envelope**, which the relay reads: who a message is for, plus
  sealed (encrypted) text. `FromRelay` is what the relay tells the
  desktop (`Hello`, `Join`, `Leave`, `Msg`), and `ToRelay` is what the
  desktop tells it (`To` one phone, `All` phones, `Kick`, `Close`).
- **The messages inside the sealed text**, which only the desktop and the
  phones can read: `FromPhone` (`Hello`, `Queue`, `Remove`, `Move`,
  `Away`, `Library`, `Ask`) and `ToPhone` (`Welcome`, `Refused`, `Rotation`,
  `You`, `Ack`, `Library`, `LibrarySame`, `LibraryChanged`, `Bye`).

Both layers are versioned. `VERSION` is the inner protocol (a phone says
which one it speaks in its `Hello`, and gets `Refused` with
`Why::Version` if it doesn't match), and `RELAY_PROTO` is the
envelope's (checked when the relay says hello).

Also here: `clean_name`, which every guest name (and every singer name,
through `rotation.rs`) goes through: control and invisible formatting
characters removed (they could reorder text on the TV or hide things),
spaces collapsed, at most 40 characters. `clean_text(text, max)` does
the same for any length (song requests use it), and `web_link` accepts
the host's own request page only as an `http`/`https` address with a
host name and no spaces or HTML characters, since phones turn it into a
link. And `to_one`, which splits a
big message (like the song list) into pieces of `MAX_PART` (256 KB),
because the relay won't pass on anything near a megabyte.

**Rust worth noticing - serde does the parsing:**

- `#[serde(tag = "t", rename_all = "kebab-case")]` on `FromPhone` means
  `FromPhone::Queue { r, song }` is the JSON
  `{"t":"queue","r":"...","song":12}`. Parsing a message and checking its
  shape are one step: anything that doesn't fit an enum variant is a
  parse error, and `Phones::tick` ignores it.
- `#[serde(other)] Unknown` on `FromRelay` catches any message type a
  newer relay might add, so an old app keeps working instead of
  dropping the connection.
- `#[serde(untagged)]` on `ToRelay` writes each variant as just its
  fields (`{"kick":"..."}`), with no type tag, which is the shape the
  relay expects.

### `e2e.rs` - the encryption

**Purpose.** Seals and opens messages with AES-256-GCM under the **room
key**.

**How the keys work:**

- When the host opens a room, `new_secret()` and `new_key()` each make
  32 random bytes from the operating system (`getrandom`).
- `room_id(secret)` is the first 22 characters of the SHA-256 hash of
  the secret, in base64url. The room ID is public (it's in the link);
  the secret never leaves the desktop. When the desktop connects, it
  sends the secret, and the relay checks that it hashes to the room ID.
  So only the desktop can host its room, and the relay needs no
  accounts or storage to check that.
- The **key** goes in the QR link after `#`:
  `https://<relay>/r/<room>#k=<key>`. Browsers never send the part after
  `#` to the server, so the relay never sees the key.
- `RoomCrypto::seal(dir, plain)` makes a fresh random 12-byte nonce and
  returns `base64url(nonce || ciphertext+tag)`. The *associated data*
  is `"<room>|h"` for messages from the desktop and `"<room>|g"` for
  messages from a phone (`Dir::FromHost`/`Dir::FromGuest`). That data
  isn't secret, but the tag covers it, so a message can't be replayed
  into another room or bounced back in the other direction.
- `token_hash` - a guest's token is stored only as a SHA-256 hash, so
  `host-phones.json` alone can't be used to pose as a guest.

`phone.js` does the same with the browser's Web Crypto API. The two
implementations must agree byte for byte; the end-to-end browser test
(`relay/test/phone-e2e.mjs`) is what checks that.

Local-only mode is sealed the same way. Browsers don't offer Web Crypto
on plain `http://` pages, so there `phone.js` loads `gcm.js`: the AES-GCM
of noble-ciphers (an audited JavaScript library), bundled unchanged into
one file. The browser test runs both ways, so it checks both against
`e2e.rs`.

### `relay.rs` - the desktop's connection

**Purpose.** One WebSocket from the desktop to the relay, on its own
`host-relay` thread. It knows nothing about guests or songs; it moves
envelopes and reports what happened.

**Key items:**

- `RelayLink::start(base, room, secret, repaint)` spawns the thread and
  returns a handle with `send(ToRelay)`, `poll() -> Vec<LinkEvent>`
  (`Online`, `Offline`, `Join`, `Leave`, `Msg`) and `status()` (a
  `LinkStatus`, for the light on the Phones button). Dropping the handle
  stops the thread.
- `run` is the reconnect loop. After a failure it waits with
  exponential backoff (0.5 s doubling to 15 s, plus up to 250 ms of
  random jitter so many apps don't retry in step). If the relay
  *refuses* (wrong version, bad secret), it waits a minute instead.
- `session` is one connected session. tungstenite's WebSocket is
  blocking, so the socket has a 40 ms read timeout (`POLL`). Each pass
  of the loop sends everything waiting in the channel, sends a ping
  every 25 s, then reads for at most 40 ms. Seventy seconds of silence
  means the link is dead.
- `test_relay(url)` - the **Test connection** button: checks the relay's
  `/health` answer, then opens a real phone-style WebSocket to a
  throwaway room.

**Gotchas:**

- **Messages sent while offline are dropped**, not queued. That's
  deliberate: when the link comes back, `Phones` treats every phone as
  new and sends everyone their full state anyway.
- Playback never waits on any of this. Losing the internet only pauses
  phone requests.

### `local.rs` - local-only mode: the app is the relay

**Purpose.** For a party with no internet: the app serves the phone page
and the phones' WebSockets itself, on the local network. `LocalServer`
has the same `send`/`poll`/`status` as `RelayLink` and produces the same
`LinkEvent`s, so `phones.rs` drives either one the same way, and it
speaks the relay's side of the envelope to the phones, so the only
change `phone.js` needed was to skip encryption for a `#local` link.

**How it works:**

- `LocalServer::start(ip, port, room, repaint)` runs a listener thread
  (`host-local`) that opens the port (retrying, and reporting a busy
  port in the status) and accepts connections, one thread per
  connection (`host-local-conn`), up to `MAX_CONNECTIONS`.
- `serve` reads the request head (at most 8 KB, within 5 seconds), and
  answers `GET` for a fixed list of paths: the phone page for *this*
  room only, its script, style and icon (built in with `include_str!`
  from `relay/src/phone/`), and the WebSocket. There's no file system
  access at all, so there's nothing to traverse. Before any of that, the
  request's `Host` header must be this server's own `ip:port`, or the
  answer is a 421. That stops *DNS rebinding*: a web page elsewhere that
  points its own name at this computer can make the browser send it
  requests, but they carry that name in `Host`, not this address.
  `same_room` compares the room ID from the path in constant time, so how
  long a wrong guess takes says nothing about how close it was.
- `guest` checks the WebSocket request (including that its `Origin` is
  `http://` plus that same address, so another website a guest has open
  can't connect),
  answers the handshake with `tungstenite::handshake::derive_accept_key`,
  then hands the socket to tungstenite with
  `WebSocket::from_partially_read`. From there `guest_loop` is the
  relay's per-phone logic in Rust: a 16 KB message cap, a token bucket,
  pings, and `{"t":"closed"}` / close codes 4001 and 4003 that the
  phone page already understands.
- `lan_addresses` lists this computer's IPv4 addresses (the `if-addrs`
  crate), and `pick_address` chooses one: the host's pick, else the
  address the default route uses (`default_route_ip`, a UDP "connect"
  that sends nothing), skipping virtual adapters such as Docker's. Left
  to itself it prefers a private address (`is_private_address`: 10.x,
  172.16-31.x, 192.168.x, link-local, a carrier's 100.64-127.x), and only
  then a public one, which would put the page on the internet rather
  than just the Wi-Fi. The Phones settings warn when the address in use
  is public.

**The link is the key.** A local link is
`http://<address>:<port>/r/<room>#local&k=<key>`. `#local` tells the
page it's served by the app, and the key works as on a relay link. A
code printed before 0.5.5 has no key: the page says it's out of date
and asks `/r/<room>/old-code`, so the Phones window can tell the KJ. The
room ID (22 characters from a 256-bit secret) is what lets a phone in.

**Switching during an outage.** `Phones::switch_to_local` keeps the relay
room in `PhonesFile::relay_room` and opens a local one; `back_to_relay`
restores it, so the code on the tables works again. Guests join again
each time (their tokens are stored per web address, so a phone is a new
guest on the other code), and their names match singers already in the
show, which is what sends them to "Waiting to be let in" rather than
taking over those singers on their own.

**Gotcha:** the server binds to the chosen address only, not every
network the computer is on. If that address changes (a new Wi-Fi), the
next `Phones::update_lan` notices within 10 seconds and starts the
server again on the new one, and the QR code changes with it.

### `just_play.rs` - the simple player

▶ Just play plays songs someone already has, with none of Host mode's
setup. It lives in `host/` because it uses Host mode's player and singer
screen, but it needs Host mode to be neither on nor set up: `HostState`
keeps it in `just` (made the first time it's opened) and shows it when
`just_active` is set, and `main.rs` draws it instead of the editor then.

Three parts:

- **Which song a file belongs to.** `song_for` looks beside a dropped
  `.cdg` for the audio of the same name (any case), or beside an `.mp3`
  for its `.cdg`, so dropping either one works. `songs_from` takes a whole
  drop: folders go through the library's `scan_folder`, and a `.cdg` and
  its `.mp3` dropped together become one song.
- **The playlist** (`Playlist`) is pure: `playing` (the song on) and
  `cursor` (what ▶ Play starts). Removing or moving songs keeps both
  pointing at the same songs; the tests check each case.
- **`JustPlay`** owns a `Player` and a `ScreenShare` of its own, like a
  `Night` does, and runs the same way: `logic` every frame (from
  `HostState::logic`, shown or not), so a song ending moves on even with
  the window covered. A karaoke night always wins: `set_blocked` pauses
  this player while the night's song is on.

The list is saved as each song's main file (`SongFiles::primary`) and
looked up again with `song_for` at the next start. `.m3u` playlists go
through `m3u_text` and `m3u_paths` (which also reads other players' ones:
relative paths and `file://` links).

### `opened.rs` and `file_types.rs` - double-click to play

When a file is double-clicked, Windows and Linux start the program with
the file's path on its command line, even if Abyssal is already open. So
`main` calls `opened::start` before anything else. The first copy takes a
lock file (`File::try_lock`, which the system lets go of if the app
crashes) and listens on a port of this computer only, written with a
random password to `instance.json`. A later copy with a file to open finds
the lock taken, sends the file (and the password) to that port, and quits:
the song plays in the window already open. (Several files opened together
start several copies at once, so a copy waits up to 3 seconds for the
first to be listening.)

A Mac works differently: the system tells the running app, through the
app delegate's `application:openURLs:`, and that's also how the file it
was started with arrives. winit already has a delegate, so `opened::mac`
adds that one method to winit's delegate class, in the moment just before
the app finishes launching (`NSApplicationWillFinishLaunchingNotification`),
when the class exists and before the files are sent.

Either way, the paths go in one queue that `main.rs`'s `logic` empties
into `open_files`.

`file_types.rs` makes double-clicking open Abyssal at all, only when the
user says yes. The installers could do it, but cargo-packager's would
take over every type given (even `.zip`) without asking, so the app does
it itself: `reg.exe` commands on Windows and a few files on Linux, worked
out by pure functions that the tests check on any system.

### `remote.rs` and `remote_ui.rs` - the KJ's phone as a remote

The guests' phones all share the room key, so the remote can't use it:
then any guest could send what the remote sends. `remote.rs` gives it a
key of its own, in three steps, with no network and no clock of its own
(`now` is passed in), so its tests can play both sides:

1. **Pairing.** `start_pairing` makes a one-time key for the remote code's
   link (`/k/<room>#p=...`, the page `relay/src/phone/remote.js`). The
   first phone to send `pair` sealed with it uses it up.
2. **The OK.** The laptop asks (`remote_ui.rs`). `allow` sends that phone
   a new random key, sealed with the pairing key.
3. **Each connection proves itself.** The phone says `hello` and gets a
   random challenge; every `cmd` carries it and a number that only goes
   up. A copied message has an old number, or another connection's
   challenge, so it's refused.

`phones.rs` hands it every message the room key couldn't open (`handle`),
and saves its key only with "Remember my phone".

What the remote can do is `remote::Command` (pause, stop, next, the
volumes, music, moving a singer). `night.rs`'s `remote_command` does each
one the way the laptop's own button does, and checks the values first
(another device sent them). `remote_state` is what the remote shows; it's
sent only when it changes (`Remote::send_state`). The page asks "Are you
sure?" before Stop and Next singer: the app doesn't, as the laptop's own
buttons don't either.

### `phones.rs` - the room, the guests and the rules

**Purpose.** Everything about what phones may do, in two layers:

- **`RoomLogic`** - the rules, with no network and no encryption. It
  takes messages that are already opened and returns `Out`s to send:
  `Out::Send(To, ToPhone)` (to one connection or all of them) or
  `Out::Kick(conn)`. Being pure is what makes the rules testable.
- **`Phones`** - the room as the Host screen runs it: the `SavedRoom`
  (relay address or local port, secret, key), the link to the phones (a
  `Link` enum: `Link::Relay(RelayLink)` or `Link::Local(LocalServer)`),
  the `Codec`, and saving `host-phones.json` so a restart reopens the
  same room. The QR codes printed for the tables keep working.

**Guests.** A `Guest` has an ID, a token hash, a name, an optional
`singer` (their `SingerId` in the `Show`), and a `GuestState`: `In`,
`Pending { claims }` (waiting for the host), `Declined` or `Kicked`. It
also has `photo_blocked` (the host removed their photo), `regular`
(they joined with a regular's name; see `photos.rs`) and `stars` (song
numbers they starred, newest first, at most `MAX_STARS`).
`FromPhone::Star` sets or clears one (`RoomLogic::star`: admitted guests
only, a song that's in the library, and it never adds them to the
rotation), and `ToPhone::You` sends the list back. `ToPhone::Rotation`'s
`stars: true` tells the phone page this app keeps stars, so a newer page
never sends them to an older app. (On the phone they're called
favorites.)

**The Line-up.** `ToPhone::Rotation`'s `up` has one `InLine` per turn
in `Show::line_up()` order, each with its song (unless
`Rules::lineup_songs` is off) and `mins`, about how many minutes until
it starts. `RoomLogic::timing` (a `Timing`, set each frame by
`Night::line_timing`) gives what's left of the song playing now, each
song's length and the pause between songs; minutes are rounded up, so
the rotation is sent again about once a minute, not every second. A
song's length is how long it played before, else a `.cdg`'s size
divided by 7,200 bytes a second, else the night's average
(`DEFAULT_SONG_SECS` before anything has played). A
guest and a singer are different things: a phone becomes a singer when
it's let in, a singer the host added by hand has no phone, and "This is
really..." (`RoomLogic::link`) joins the two.

**`RoomLogic::handle`, for each message:**

1. Rate limit: every connection has a token bucket (bursts of 20, then
   2 a second). Over the limit, a request gets `Ack` with `Why::Slow`.
2. `Hello` - a returning guest proves who they are with their token; a
   new one sends a name (`hello`), which is cleaned. Only the host can
   link a phone to an existing singer, or anyone could take over someone
   else's songs by typing their name. A name in use is answered with
   `NameInUse`: nobody is added, and the page asks for another name
   (ideas from `names.rs`) or sends the same one with `me` ("That's
   me!"). Then, with approval off (the default), `admit` lets the guest
   straight in as "Ann (new phone)". (A page from before 0.5.3 doesn't
   say `pick`, so it can't ask: it still gets "Ann 2" from
   `names::numbered`.) `Guest::asked` keeps the name they typed;
   `questions` works out from it who they may be, and the host answers
   with `same_person` or `someone_else`. With approval on, they wait, as
   `Pending { claims: Some(..) }` if the name is a singer's.
   `Rename` changes a guest's own name later (`rename_self`). It may never
   give them what belongs to someone else: a name in use is refused, and a
   regular's name only makes the host be asked. `Before` asks the host
   whether they're the singer from earlier nights with their name; the
   host's yes sets `Guest::knows`, and `Night::phones_know` then fills in
   that singer's songs (`RoomLogic::again`), which `You` carries.
3. `Queue`, `Remove`, `Move`, `Away` go through `request`, which:
   - ignores a request ID longer than 64 characters;
   - answers a request ID it has seen before with the same answer, but
     doesn't apply it twice (phones resend after a dropped connection,
     so this must be safe);
   - only applies it for a guest who is `In`, to that guest's own
     singer (`singer_for`, which re-adds the singer if a "New night"
     removed it);
   - checks ownership: `Remove` and `Move` only work on the guest's own
     entries (`Why::NotYours`).
4. `Ask` - a request for a song that isn't in the library. It goes
   through the same duplicate and "is this guest `In`" checks, but not
   `singer_for`: asking for a song doesn't put anyone in the rotation.
   It's refused if the host turned requests off or uses their own page
   (`Why::AsksOff`), or if artist and title are both empty
   (`Why::EmptyAsk`), and each guest has their own bucket (3 at once,
   then one a minute). Accepted ones wait in `asked` until `Night`
   collects them with `take_asks()` and adds them to its `AskBook`.
   `Night` then calls `note_ask(guest, id)`, so the guest's
   `asks` remembers the request is theirs. When a song arrives for it,
   `ask_found` moves it to the guest's `added` (an `AddedSong`), which
   `ToPhone::You` carries to the phone until the guest answers the
   alert with `AskSeen` (that guest's own only). The guest is
   remembered by ID, not by name, so a request sent without a name is
   still told to the phone that sent it.
5. `Library` - sends the song list, unless the phone already has this
   version. The list is tab-separated lines (`number`, `artist`,
   `title`, `disc ID`; never file paths), gzipped if the phone can unpack
   gzip, and its version is a hash of the text. A phone can ask for it
   at most once every 10 seconds.

**`refresh`, every frame:** builds the `Rotation` (names only: guests
never see other people's songs; it also tells phones whether they may
ask for songs, and the host's request page if there is one) and each connected guest's `You`, and
sends them only if they differ from what was last sent
(`sent_rotation`, `sent_you`). Most frames send nothing.

**`Phones::tick`, every frame** (from `Night::logic`): make sure the
link is running while a room is open; turn each `LinkEvent` into
`RoomLogic` calls, opening sealed messages on the way in; tell phones
when the library changes; `refresh`; seal and send everything; save
`host-phones.json` if it changed.

**Rust worth noticing:**

- **A closure as a parameter.** `request` takes
  `apply: impl FnOnce(&mut Self, GuestId, SingerId, &mut Show) -> Result<(), Why>`.
  All the shared checking (IDs, duplicates, who the guest is) happens
  once in `request`, and each message type passes in only the part
  that's different. `FnOnce` says the closure runs at most once, which
  is all `request` needs.
- **Testing without a network.** The tests drive `RoomLogic` through a
  small helper struct (`T`) with a fake clock (`now` moves forward by
  hand), so rate limits and duplicate requests can be tested exactly.
  The tests that need a real relay (`host_a_room_for_a_browser_test`,
  and `real_relay_routes_between_host_and_phones` in `relay.rs`) are
  marked `#[ignore]` and read the `ABYSSAL_TEST_RELAY` environment
  variable.

**Gotchas:**

- `Phones::close` forgets the guests, and a new room gets a new secret
  and key, so the old QR code stops working.
- `RoomLogic::new_night` (called by "New night") keeps the room open but
  forgets guests whose phones aren't connected. Without it, last week's
  names would stay taken forever.

### `phones_ui.rs`, `qr.rs` and `cloudflare.rs`

**`phones_ui.rs`** draws the host's side: the **📱 Phones** button with
its status light and waiting count, the Phones window (the QR code,
letting guests in, each guest's menu) and the Phones tab of Host
settings (which relay to use). The slow jobs here, Test connection and
the Cloudflare setup, use a small `Job` type: an `Arc<Mutex<JobState>>`
that a thread fills in and the UI reads each frame. It's the same
background-job pattern described in "How the Modules Talk".

**`qr.rs`** - `image(text)` turns the room's link into an
`egui::ColorImage` with the `qrcodegen` crate, with the four-module
white border QR readers need. `night.rs` keeps it as a texture, made
again only when the link changes.

**`cloudflare.rs` - one-click relay.** Puts the relay on the host's own
Cloudflare account through Cloudflare's HTTP API, using `ureq`:
find the account, upload the Worker and its Durable Object, turn on its
`workers.dev` address (or attach a custom domain), then wait until it
answers `test_relay`. The relay's files are compiled into the app with
`include_str!` (`RELAY_MODULES`), so the app uploads exactly the code in
`relay/`, and the test `the_built_in_relay_matches_the_repo` checks
they're the same. The API token is kept in the system's password store
with the `keyring` crate (`save_token`, `load_token`, `forget_token`),
never in a settings file.

**Rust worth noticing:** the deploy's tests run against a fake
Cloudflare: `mock()` starts a tiny HTTP server on `127.0.0.1:0` (port 0
means "any free port") that answers from a closure and records every
request. `deploy_checked` takes the final "does it answer?" check as a
parameter (`check: &dyn Fn(&str) -> Result<String, String>`), so tests
can pass one that doesn't need the real internet.

### `popular.rs` - how often songs were sung

**Purpose.** The library's **Sung** column and **🔥 Popular here**.

`popular::count` goes over the kept recaps and the show's own nights and
returns a `Sung`: a `Count` (times, nights, tonight) for each song, in the
library's order. A recap's song is looked up by artist and title, then by
number, for a song whose name was fixed since (numbers are never given to
another song). Copies add up on the one guests see (`copy_of`).

`Night::sung` keeps the answer until the library changes or a song ends, and
the nights read from disk until `past_nights_changed` (a new night, or a
deleted recap). `Sung::version` goes up each time, which tells
`LibraryView` to sort again. `filter_sort` doesn't know the counts, so
`LibraryView::show` sorts by them itself; that sort is stable, so equal
songs stay by artist.

### `people.rs` and `people_ui.rs` - singers from earlier nights

**Purpose.** Knowing a singer the next time they come: their name, how many
nights they've been, and their songs with the key and tempo.

**By name.** `Show::new_night` clears the singers and never reuses an ID,
so an ID means nothing on another night. `Person`s are matched by name,
ignoring capitals.

**Nothing is counted twice.** `host-people.json` holds only the nights that
are over. `People::list(show)` copies it and adds the show's own nights
(from `Night::recaps`) every time it's asked. `People::new_night` does the
same addition for good, just before the history is cleared. A song counts
if `RecapSong::sung` says so, and a night counts once per person, with the
same 8-hour gap as the recap.

**Forgetting during the night.** Tonight's history still has the songs of
someone who was just forgotten, and would bring them back. So `forgotten`
notes their singer ID and how long the history was: their songs before
that don't count. It's an ID so that the forgotten name isn't written
down. `skip` does the same for everyone (Forget everyone, or remembering
switched off). `new_night` clears both.

**The first time.** With no file yet, `People::load` fills it from
`recap::kept`. Once there is a file, even an empty one, that never happens
again, so forgotten people don't return. `Played::adjust` (the key and
tempo a song was sung in) is new in 0.5.3; `Show::fill_in_adjusts` fills it
in for a show saved by an older version.

**Sing it again.** `people::again` turns a person's songs into ones that
can be queued: the same file if the library still has it, otherwise the
same artist and title. It goes through the whole library once, so
`Night::sang_before` keeps the answer in `AgainCache` until the library,
the show or the known people change. `Night::sing_again` queues the song and
then sets the singer's key and tempo for it with `Show::set_adjust`, the
same place the **Key** buttons write to. The right-click menu can't work
out the list while it's being drawn (the singer is borrowed), so it notes
who it's for in `again_menu` and shows the songs one frame later.

**The name box.** `name_box` takes ↓, ↑ and Enter before the text box can
see them, and only while names are listed. The names can be clicked but
aren't in the Tab order, so Tab still goes from **Singer** to **Song**.

### `photos.rs` - guests' photos and regulars

**Purpose.** A guest's photo from their phone, and regulars: guests the
host kept when closing a room, matched by name next time.

**How a photo travels.** The phone crops and shrinks it on a canvas
(`shrinkPhoto` in `phone.js`) and sends `FromPhone::Photo` with the JPEG
in base64. `RoomLogic::photo` (in `phones.rs`) takes it only from an
admitted guest, with photos on (`Rules::photos`), not blocked, and
within a rate limit (`PHOTO_BURST`, `PHOTO_EVERY`); an empty one takes
the photo off. It never adds the guest to the rotation. `photos::clean`
then checks it: at most `MAX_PHOTO_BYTES` (8 KB), decoded as JPEG only
with `image::Limits` (at most 1024 pixels a side, 16 MB of memory), at
least 32 pixels, and drawn again as a new `PHOTO_PX` (160) square JPEG.
The phone learns where things stand from `ToPhone::You`'s `photo`
(`PhotoState`: `None`, `Set`, `Blocked`), and sends the photo it
remembers when the app doesn't have it.

**Key items:** `Photo` (the JPEG bytes in an `Arc`, and a `stamp` unique
to each photo so `night.rs` keeps one texture per photo, in
`photo_tex`). `Key::Guest`/`Key::Regular` name the files in
`host-photos/`; `store`, `load` (which re-encodes a file again, in case
it was changed) and `remove_guest_files`. `Regulars` (the list in
`host-regulars.json`, with each regular's stars, at most
`MAX_REGULARS`, plus their photos): `named`, `keep`, `set_stars`,
`stars`, `forget`, `save`.

**Who saves what.** `RoomLogic` holds guests' photos in memory and marks
changed ones in `dirty_photos`; `Phones::save_photos` writes or deletes
those files on the next tick (or when the room closes). Keeping photos
out of `host-phones.json` matters: that file is compared every frame
to see whether it changed.

**Regulars.** `RoomLogic::keep_regulars` (from **Close the room** →
**Keep guests as regulars**) records each admitted guest's name, photo
and starred songs (`Regulars::keep`, then `set_stars`). When someone
joins with a regular's name, `hello` sets `Guest::regular`; if that
regular has a photo or stars, the host is asked whether it's them,
because anyone can type a name and only the host should hand out
someone's photo or song list. `give_regular` then gives them both. While
there's no answer (or it was "someone else"), `keep_regulars` leaves that
regular's own photo and stars alone.

**Gotcha:** the phone page's Content-Security-Policy allows `data:`
pictures but not `blob:` ones, so `phone.js` reads the chosen file with
`FileReader.readAsDataURL`, not `URL.createObjectURL`.

### `asks.rs` and `asks_ui.rs` - songs guests asked for

**`asks.rs`** keeps the list of songs guests asked for that aren't in the
library, in `host-requests.json`. `AskBook` holds `SongAsk`s (artist,
title, note, who asked, if they said, when, whether the host ticked
**Got it**, and `found`, the song number once one matches) and saves the same way as the rest of Host mode: to a
`.tmp` file, then renamed into place, and only when something changed
(`save_if_changed`). It never holds more than `MAX_ASKS` (1,000): a new
request first drops the oldest one already ticked off, then the oldest
of all. `csv()` writes the spreadsheet export, quoting every field.

`match_library(index)` checks the open requests against the library
and returns a `Found` for each one a song now matches (marking it done,
with `found` set). Artists and titles are compared after
`search::normalize`, and a leading "the" is dropped from artists.
With an artist, the song's title may have more words around the asked
one ("Rosanna (Live)"), and the shortest such title wins; with only a
title, it has to be the same title, or a request for "Hello" would
match every song called Hello. A test covers each of these.

**`asks_ui.rs`** is the **📝 Requests** button and window: a grid with a
**Got it** tick and a 🗑 per request, **Delete done**, and **Export for
a spreadsheet…** (a save dialog through `rfd`).

**Rust worth noticing:** `when(at)` formats a request's time in the
computer's own time zone with `chrono::Local`. The rest of the app
stores times as plain seconds since 1970; `chrono` only turns them into
a date at the moment they're shown.

**Gotcha:** a spreadsheet treats a cell that starts with `=`, `+`, `-`
or `@` as a formula, and some run them when the file is opened. A guest
types the song names, so `csv()` puts a `'` in front of any field that
starts with one of those (or a tab or carriage return), and the
spreadsheet shows it as plain text (CSV injection). A test checks it.

### The relay: `relay/src/worker.js`

**Purpose.** Routes sealed messages between one desktop and its phones,
and serves the phone page. It's about 300 lines of JavaScript, and
relay/README.md describes it for people running their own.

**How it works:**

- The Worker's `fetch` handles plain requests: `/health`, the phone page
  at `/r/<room>` (sent with a strict Content-Security-Policy), its
  script and style under `/p/`, and the service worker. A WebSocket
  request to `/ws/<room>` goes to that room's **Durable Object**: a
  small object Cloudflare keeps one copy of per name, so the desktop
  and every phone in a room reach the same one.
- `Room` uses the **WebSocket Hibernation API** (`ctx.acceptWebSocket`).
  Cloudflare can unload the object between messages while keeping the
  sockets open, so an idle room costs nothing. Anything that must
  survive that goes in the socket itself: each phone's connection ID
  and IP address are stored with `serializeAttachment`, and sockets are
  found again by *tags* (`"host"`, `"guest"`, `"c:<id>"`).
- The relay gives each phone its connection ID (`randomId`). Phones
  can't choose one, so one phone can't pose as another.
- Limits: 16 KB per phone message, 150 phones per room, 60 from one IP
  address, and a token bucket per phone. When the desktop's last
  connection closes, phones are told, and an alarm closes the room 15
  minutes later.

### The phone page: `relay/src/phone/`

`index.html`, `phone.css` and `phone.js`, plus `sw.js` and an icon.
`phone.js` is organized in sections marked `// ---- ... ----`:

- **Room, key and what's saved** - reads the key from `location.hash`
  and keeps it, the guest's token and the outbox in `localStorage`, so
  a reload rejoins as the same guest.
- **Encryption** - `seal`/`open` with Web Crypto, matching `e2e.rs`. On
  an `http` page (`SUBTLE` is false: Wi-Fi only mode) they use `gcm.js`
  instead, loaded the first time it's needed.
- **Search** - `normalize`, a copy of `search.rs`'s folding (including
  the look-alike letters), so the phone finds what the app would.
- **The saved song list** - kept in IndexedDB, so search works
  instantly, offline and on a weak signal. Only a version check goes
  over the network when nothing changed.
- **Browsing by artist** - `groupArtists` groups the songs once, when
  the list arrives: by the folded sort name (`sa`, "the" dropped, so
  "TOTO" and "Toto" are one artist and "The Who" is under W), then by
  first letter. `renderBrowse` only ever draws one letter's artists or
  one artist's songs, never the whole list, so it stays quick on an old
  phone with a big songbook. Opening an artist calls `history.pushState`,
  so the phone's Back button (`popstate`) returns to the letters instead
  of leaving the page. With no letter picked (`browse.letter` null),
  every artist is listed under letter headings, added
  `BROWSE_CHUNK` rows at a time as an `IntersectionObserver` sees the
  end of the list, so a songbook of thousands of artists still opens
  fast. **My favorite songs** is shown the same way, as if
  it were an artist (`STARRED`, a key no folded artist name can be).
- **Stars** - `starredList` is the app's list (`you.stars`) with star
  changes still in the outbox applied on top, so a tap shows at once and
  survives a dropped connection. The star itself is a small SVG in
  `phone.css` (a `data:` picture), not the ★ character: not every
  phone's fonts have one.
- **The outbox** - every request gets a unique ID and waits in
  `localStorage` until the desktop's `Ack` arrives. If the connection
  drops, it's sent again on reconnect, and the desktop's duplicate
  check in `request` makes resending safe.
- **Views** - every piece of text goes on the page with `textContent`,
  never `innerHTML`, so a song or guest name can't inject markup. The
  host's own request page is the one link the desktop sends: `webLink`
  checks it again on the phone (only `http`/`https`) before setting it
  as a link's `href`, and it opens in a new tab with `noopener`. The
  relay's Content-Security-Policy would block injected script anyway.

`sw.js` is a service worker: it fetches the page from the network first
(so updates arrive) and falls back to its saved copy, so reopening the
tab works with no signal at all. (Browsers only run service workers on
`https` pages, so in local-only mode there's none; the song list and the
outbox are still saved.)

**Gotcha:** the phone page and the desktop speak a protocol that must
match. If you change a message in `protocol.rs`, change `phone.js` too,
and bump `VERSION`/`PROTOCOL` if old pages can't understand the new
messages. There's a recipe for this in "How-To Recipes".

## How the Modules Talk

The previous three chapters covered every module on its own. This one
covers the connective tissue: literally which module imports which
(verified directly against every real `use crate::`/`crate::module::`
reference in the source, not inferred from descriptions), how the
handful of shared data types cross those boundaries, and how background
work and the UI stay in sync.

### The dependency graph

`main.rs` depends on every other module (it declares each one as
`mod ...;`, including `host` and the test-only `test_support`).
Everything *below* `main.rs` forms a clean, acyclic, 6-layer graph - no
module ever depends on one above it. (Doc-comment
links like ``[`crate::export::Palette`]`` aren't dependencies and aren't
counted.)

```
Layer 0 (zero dependencies on anything else in this crate):
  audio  cdg  codex  ctc  fonts  lyrics  model_assets  onboarding
  prefs  recent  stft  timeline  waveform  zipfile

Layer 1 (depend only on Layer 0):
  cdg_decode   -> cdg
  font         -> cdg
  ffmpeg_path  -> model_assets
  onnxrt       -> model_assets

Layer 2 (depend only on Layers 0-1):
  align   -> ctc, model_assets, onnxrt
  checks  -> cdg, font, lyrics
  export  -> cdg, font, lyrics
  host    -> audio, cdg_decode, ffmpeg_path   (the whole host/ folder)
  mdx     -> onnxrt, stft

Layer 3 (depend only on Layers 0-2):
  video   -> export, ffmpeg_path, font, lyrics
  vocals  -> ffmpeg_path, mdx, model_assets

Layer 4:
  formats -> export, lyrics, video
  project -> lyrics, video

Layer 5:
  main.rs -> every module above
```

A few of these are worth calling out specifically, because they're easy
to miss just from reading each file's own module doc:

- **`video.rs` depends on `export.rs`** - not just on `lyrics.rs`.
  `render_video` calls `export::title_card_end` directly (`let card_end =
  crate::export::title_card_end(timed_lines);`) rather than
  recalculating when the title card ends itself. This is exactly the
  kind of single-source-of-truth sharing `ARCHITECTURE.md`'s data-flow
  section describes for the *timing* functions (`countdown_window`, word
  timing, ...) - it extends to this one small piece of layout math too,
  so the `.cdg` and `.mp4` title cards can never disagree about when
  they end.
- **`project.rs` depends on `video.rs`**, which looks backwards at first
  (a persistence module depending on a *renderer*) - but it's only
  depending on `video.rs`'s small, plain data types (`Background`,
  `BackgroundFit`, `Resolution`, `VideoCodec`), which happen to be defined
  there because that's the module they're most relevant to, not because
  `project.rs` needs any of `video.rs`'s actual rendering logic.
- **`formats.rs` sits near the top, not the bottom.** It used to depend
  only on `lyrics.rs`, but its subtitle exporters reuse the video's voice
  colors (`video::VideoPalette`) for the `.ass` styles and the outro card
  (`export::Outro`) for both subtitle formats - so it's now a Layer 4
  module alongside `project.rs`.
- **`video.rs` depends on `font.rs`** - not for drawing (video text is
  real TrueType via `ab_glyph`), only for `font::fallback_char`, the same
  plain stand-ins (curly quote -> straight quote, accented letter -> base
  letter) the `.cdg` font uses, applied when the chosen lyric font lacks a
  glyph.
- **`timeline.rs`'s production code has zero crate-internal
  dependencies** - the one `use crate::lyrics::...` in that file is
  inside its own `#[cfg(test)]` module (a regression test building a
  realistic `LyricLine`/`TimedLine` fixture), not something the real
  drag-resolution math depends on.
- **`host/` is a whole folder that only touches the editor in a few
  places.** All 30 of its modules together use just `audio.rs` (to
  decode audio), `cdg_decode.rs` (to play CD+G) and `ffmpeg_path.rs` (to
  run `ffmpeg` for video), all from `host/player.rs`, plus, for "Open in
  the editor", the editor's Recent list (`recent.rs`, from `host/mod.rs`)
  and `project.rs`'s file extension (from `host/to_editor.rs` and
  `host/library.rs`), and, to play projects and lyrics files, `main.rs`'s
  `render_for_host` (from `host/player.rs`), the one place host code
  calls into `main.rs`. (`cdg.rs` and
  `zipfile.rs` show up in its tests only, to build sample files.) No
  editor module depends on `host/`, which is what lets
  `--no-default-features` leave it out completely. Inside the folder,
  `mod.rs` owns `night.rs` and the library thread, `night.rs` owns the
  rotation, player, music and `phones.rs`, and the pure-logic modules
  (`rotation.rs`, `naming.rs`, `search.rs`, `protocol.rs`) depend on
  nothing with a thread or a window.
- **`lyrics.rs`, `cdg.rs`, `ctc.rs`, and `stft.rs` are true leaves** -
  each has zero dependencies on anything else in this crate, which is
  exactly why each is simple to unit-test with synthetic inputs and no
  real model/audio/GUI setup at all.

### How data crosses module boundaries

A handful of types defined in one module are handed, by value or by
reference, across several others - these are the real "connective
tissue" of the app:

- **`lyrics::{LyricLine, TimedLine, Singer, TimingSettings, BackingVocal}`**
  - the most widely shared types in the whole crate. `LyricLine` lives in
  `main.rs`'s `KaraokeApp::lines` and `project::ProjectFile::lines`;
  `TimedLine` is produced by `lyrics::resolve_timing_with_settings` and
  consumed by `export.rs`, `video.rs`, and `main.rs`'s own preview/
  timeline code - never recomputed independently by any of them.
- **Two parallel color representations, never the same struct.**
  `export::Palette` (CD+G's 4-bit-per-channel colors) and
  `video::VideoPalette` (full 8-bit) are each built fresh every frame by
  `main.rs`'s `palette()`/`video_palette()` from the *same* underlying
  `egui::Color32` fields - see the `main.rs` chapter's own gotcha on this
  for the third representation (`project::RgbColor`, for JSON) that
  exists purely for serialization.
- **`project::ProjectFile` is the serialization boundary** between live
  `KaraokeApp` state and disk - `main.rs::to_project_file`/
  `apply_project_file` are the *only* two functions that cross it in
  either direction (see the Data Model chapter).
- **`mdx::MdxModel`/`align::AlignLanguage`** cross from their own modules
  into `main.rs`'s UI (the model/language pickers) and back out into
  `vocals.rs`/`align.rs` as plain arguments - neither carries any state
  of its own beyond which variant was picked.

### The threading model

Three genuinely different kinds of concurrency exist in this app, and
it's worth being able to tell them apart:

1. **Audio playback's own thread, owned entirely by `rodio`.**
   `AudioPlayer` (`audio.rs`) never spawns a thread itself - `rodio`'s
   `Sink`/`OutputStream` do that internally. `main.rs` only ever tracks a
   wall-clock position (`PlaybackClock`) on the *main* thread, deliberately
   decoupled from the real audio device precisely so play/pause/seek math
   can be unit-tested without one.
2. **One-shot background jobs**, for anything slow enough to block a
   frame: waveform decoding, system-font enumeration, auto-align, and
   combined export. Every one of these follows the *exact* same shape
   (first described in the `main.rs` chapter's "background-job pattern"
   section - this is the canonical, cross-cutting version of it):

   ```
   start_*()                          ui(), every frame    
   ┌─────────────────────┐            ┌──────────────────────────┐
   │ std::thread::spawn(  │            │ poll_*():                 │
   │   move || {           │            │   lock the Mutex           │
   │     ... real work ... │  Arc<Mutex │   .take() the result if   │
   │     *result.lock()    │<-<Option<T>>->  Some -> apply to self   │
   │       .unwrap()        │  (shared)  │   else: still running,    │
   │       = Some(outcome); │            │     return true           │
   │   }                   │            │                           │
   │ );                     │  Arc<Atomic│ if poll_*() returned true:│
   │ progress reported via  │->U32>---->│   ctx.request_repaint()   │
   │ the Atomic as it goes  │ (shared)   │                           │
   └─────────────────────┘            └──────────────────────────┘
   ```

   The owned data each thread needs (file paths, model choices, a
   cloned `Vec` of requests) is *moved* into the closure - never a
   borrow of `self`, since the thread can easily outlive the frame that
   started it.
3. **The `ffmpeg` subprocess**, a genuinely separate *process* (not a
   Rust thread at all), piped to over stdin and read from stdout/stderr
   - `video.rs`'s encode loop and background-video decoder, and
   `vocals.rs`'s `encode_via_ffmpeg`, all go through `ffmpeg_path::command()`
   and standard `std::process` plumbing. Host mode's player
   (`host/player.rs`'s `VideoStream`) runs one too, to decode karaoke
   videos into frames.
4. **Host mode's long-lived threads.** Unlike the one-shot jobs above,
   these run for as long as Host mode is on: the library thread
   (`host/worker.rs`), the music folder watcher (`host/music.rs`), the
   media-controls thread (`host/mediactl.rs`) and the relay connection
   (`host/relay.rs`) or, in local-only mode, the local server and a
   thread per phone (`host/local.rs`), plus short-lived song loaders,
   key changers (`host-key`, running `host/keyshift.rs`) and `ffmpeg`
   frame readers in `host/player.rs`. Each is owned by a handle on the UI
   thread whose `Drop` stops it. They hand results over through
   channels (`std::sync::mpsc`) or a shared `Arc` snapshot, and call a
   repaint callback (a boxed closure wrapping `ctx.request_repaint()`)
   when there's something new. The UI thread alone owns and changes the
   state (the show, the guests), so that logic needs no locks at all.

### Keeping the UI in sync with background work

egui is an *immediate-mode* GUI: there's no persistent widget tree to
push updates into - every frame, `ui()` runs top to bottom and
redraws everything from the current state. That has a direct consequence
for background jobs: **if nothing tells egui to redraw, a finished job's
result won't show up until the user moves the mouse or types something**
(egui's default repaint trigger is user input, not a timer). This is
exactly what `ctx.request_repaint()` is for, and why every `poll_*`
method's `true` ("still running") return value matters just as much as
its `false`/result-handling path - `ui()`'s own housekeeping section
calls `request_repaint()` for precisely as long as a job (or audio
playback itself, which has the same issue) is still active, so a
progress bar actually animates instead of appearing frozen between
unrelated user interactions.

## Deep Dives

Eight end-to-end walkthroughs - following one real user action all the
way through the system, across whatever files it actually touches,
rather than describing one file in isolation. Each assumes you've read
the relevant file-level chapters above; these are about the *sequence*,
not re-explaining what each function does.

### The CD+G format, and how `cdg.rs` encodes it

A `.cdg` file is nothing but a flat sequence of 24-byte packets, played
back by a real CD+G decoder at a fixed, unchanging rate of 300 packets
per second - there is no timestamp field anywhere in the format. This
single fact is why `CdgWriter`'s entire timing model is "how many
packets have been written so far" (`current_time_secs`) and why
`advance_to`/`pad_until` (inserting no-op filler packets) are the *only*
way time moves forward - a renderer that wants something to happen at
3.5 seconds just needs 1,050 packets to already exist before writing the
instruction for it.

The real CD+G spec defines more instruction types than this app ever
uses - notably two *scroll* instructions (shifting the whole visible
canvas by a few pixels, used by some real commercial discs for
scroll-on effects) and an XOR variant of the tile-block instruction
(`INST_TILE_BLOCK_XOR`, defined as a constant in `cdg.rs` but marked
`#[allow(dead_code)]` - documented for completeness, never actually
emitted). This app's own encoder only ever needs five instructions:
memory preset and border preset (clear the screen/border to one
palette color), two CLUT-load instructions (load 8 colors into either
half of the 16-color palette), and plain tile-block draws - because
every single thing this app draws (title card, lyric text, the
countdown dots, the legend) is just text or a filled dot, always drawn
fresh rather than scrolled or inverted. The fixed canvas is 50×18 tiles,
6×12 pixels each (`TILE_COLS`/`TILE_ROWS`); this app keeps to a 48×16
*safe* area to avoid the overscan border some real players/TVs crop,
applying a fixed one-tile offset (`SAFE_ROW_OFFSET`/`SAFE_COL_OFFSET`) to
every coordinate it's given.

`export.rs`'s `render_cdg_with_settings` is the only caller that
actually drives this machinery: it loads both CLUT halves once at the
very start, draws the title card (if any) and advances to when it
should disappear, then for each timed line in order - advance to its
start, clear the relevant rows, draw the line's/preview line's base
(unsung) text, then advance through every word's wipe - each tile column
of each character at its own time (`unit_wipe_columns`), redrawn in the
highlight color via `draw_char_column_at`. The color-wipe effect you
actually see on a real player is nothing more than a sequence of single
tile-column redraws, each scheduled at a precise packet position.

### Audio decoding and `ffmpeg` handling, end to end

Two genuinely separate systems handle audio/video I/O in this app, and
it's easy to conflate them:

**Loading/playing the song you're timing against** never touches
`ffmpeg` at all - `audio.rs` decodes directly via `rodio` + `symphonia`
(pure Rust, no subprocess), for both playback (`AudioPlayer::load`/
`play_from_start`/`seek`) and the one-off waveform-peak extraction
(`waveform::build_waveform`, on its own background thread). This is
also what the vocal-separation/forced-alignment pipelines use to decode
their own input audio (`vocals::load_stereo_44100`,
`align::load_mono_16k`) - still no `ffmpeg` involved, since `rodio`/
`symphonia` already read every format this app accepts.

**`ffmpeg` only enters the picture for *encoding*, or for decoding a
background *video*.** Three call sites, all going through
`ffmpeg_path::command()`: `video.rs`'s `render_video` (the real export -
pipes raw RGB24 frames to its stdin, muxes in the loaded audio file, and
encodes with whichever codec was picked), `video.rs`'s
`spawn_background_video_decoder`/`extract_video_background_thumbnail`
(reading a background *video* file - something `rodio`/`symphonia`
don't handle, since they're audio-only), and `vocals.rs`'s
`encode_via_ffmpeg` (converting a separated stem's WAV to MP3 for
non-WAV stem exports). Locating the actual `ffmpeg` binary (and the
`libopenh264` library its H.264 encoder needs) is `ffmpeg_path.rs`'s
entire job - bundled resource, else per-user cache, else (dev builds
only, and only for `ffmpeg` itself) a system install on `PATH`.

### Vocal separation, end to end

Starting from either an export checkbox or auto-align's own isolation
step: `main.rs` calls `vocals::load_separator()` (always `MdxModel::
InstHq3`) or `load_separator_with_model(model)` (auto-align's own
selectable choice), which resolves the actual `.onnx` file via
`model_assets::resolve_model` (bundled → cached → downloaded-and-hash-
verified) and constructs an `MdxSeparator`. `vocals::separate` then
decodes the input file to 44.1kHz stereo (`load_stereo_44100`,
resampling via `rubato` if needed) and hands it to
`MdxSeparator::separate`, which: peak-normalizes the mix (scaling down
only if it exceeds 0.9, never amplifying), chunks it with 25% overlap
(`demix`), and for each chunk - `run_model` converts it to a spectrogram
(`stft::Stft::forward`), zeros the first 3 frequency bins, runs the real
ONNX model, and converts the model's output spectrogram back to audio
(`Stft::inverse`). Chunks are windowed and overlap-added back together,
cropped to the original length, then the model's *primary* output is
rescaled to the original peak and the *secondary* stem is derived by
subtraction from the normalized mix. Whichever of
`Separated.instrumental`/`Separated.vocals` ends up being "the derived
one" depends entirely on which model was loaded (`MdxModel::KimVocal2`
flips it). For the vocals-removed outputs, if anything is marked to keep
its vocals, `vocals::mix_keep_ranges` builds one instrumental with the
vocals faded back in over those sections, shared by every output that
needs it. Finally, `vocals::write_stem_to_file` writes each requested
stem to WAV directly, or to WAV-then-`ffmpeg`-transcode for any other
format.

### Forced alignment, end to end

Clicking "✨ Auto-align words" calls `main.rs`'s `start_word_alignment`,
which first builds one request per already-timed, *multi-word* line
(skipping single-word lines - nothing to split), each with a padded
search window bounded by its neighbors (`align::WINDOW_PAD_SECS`, and
never crossing into a neighboring line's own window). That work moves to
a background thread: first `vocals::separate_vocals_to_temp_wav` isolates
vocals (falling back to the original mixed audio if separation itself
fails - an accuracy improvement, not a hard requirement), then
`align::Aligner::load` loads the selected language's vocab
(`ctc::Vocab::parse`, embedded `assets/align_vocab/*.json`) and `.onnx`
model (`model_assets::resolve_model` again), and decodes the chosen audio
to mono 16kHz (`load_mono_16k`). For each line's request, `align_line`:
z-score normalizes that window of audio, runs the model to get raw
per-frame logits, converts them to log-probabilities
(`ctc::log_softmax`), builds one flat token sequence for the line's
words (vocab IDs per character, with the vocab's word-delimiter token
between words), calls `ctc::separate_repeats` (so adjacent identical
letters are distinguishable to the trellis), then `ctc::forced_align`
(build the trellis, backtrack it) to get each word's `[start_frame,
end_frame)` span - converted back to absolute song-time via the model's
fixed frame-to-seconds ratio. `poll_align_job` applies every successful
line's word times directly into `self.lines[...].word_overrides`/
`word_end_overrides`, and the line's own `start`/`sing_end_override` are
adjusted to match the first/last aligned word, so the line bubble and
its own outer word bubbles land already in sync on the timeline.

### The lyrics/timeline data model, from a single drag

Dragging a bubble on the fine-tuning timeline is the clearest way to see
every layer of the data model work together in one gesture. On
`drag_started()`, `main.rs`'s `draw_timeline` captures a `TimelineDrag`
(which line, whole-line-or-one-word, and a `timeline::DragSession` -
original start/end, drag bounds derived from the *neighboring* lines,
and the pointer's starting x). Every subsequent frame while the mouse
button is held, `DragSession::resolve(current_pointer_x, px_per_sec)` is
called fresh against that *same* captured origin (never an accumulated
per-frame delta - see the `main.rs` chapter's gotcha on why), returning
new `(start, end)` values clamped by `timeline::DragBounds` so the drag
can never cross into a neighbor's time. `main.rs` writes those values
straight into the real `LyricLine.start`/`sing_end_override` (or, for a
word-level drag, `word_overrides`/`word_end_overrides`) - the *exact*
same fields tapping and the timing table write. Releasing the drag calls
`audition_seek` to rewind playback a couple of seconds for immediate
audible feedback, and `main.rs`'s own `track_undo_history` (running at
the end of every frame regardless of what caused the change) notices the
difference and eventually records one single undo step for the whole
drag, not one per frame. Next time anything needs the *resolved* timing
(the live preview, the timeline's own next redraw, an export),
`lyrics::resolve_timing_with_settings` re-derives a fresh
`Vec<TimedLine>` from the mutated `Vec<LyricLine>` - there's no cached
"resolved" state anywhere to invalidate.

### Project save/load, end to end

"Save Project" calls `main.rs::write_project_to`, which calls
`to_project_file()` (the one function that reads every relevant `self`
field into a `project::ProjectFile`) and then `ProjectFile::save_to_file`
- a plain `serde_json::to_string_pretty` write. "Load Project…" is the
exact reverse: `ProjectFile::load_from_file` (plain `serde_json::
from_str`) into `apply_project_file`, which writes every field back onto
`self` *and* resets everything that's deliberately session-only (timeline
zoom, in-progress text edits, the export dialog's checkboxes, undo
history - see the `main.rs` chapter's own gotcha for why that reset
matters). The crash-recovery autosave is the *same* `ProjectFile`
format, written periodically by `ui()`'s housekeeping step
(`project::write_autosave`, to a fixed OS-level path, never the user's
own chosen file) and read back once, at `KaraokeApp::new()`, into
`pending_recovery` - which is what makes the "Recover previous session?"
prompt possible the very next launch if the app never got to clean up
properly last time.

### The export pipelines, end to end

Clicking "Export…" with any combination of outputs checked calls
`main.rs::start_combined_export`, which snapshots everything the
background thread will need (the resolved timing, both palettes, every
export option) and spawns *one* thread covering every selected output,
reporting one combined progress value across equal-weighted phases. Inside
that thread: `.cdg` (`export::render_cdg_with_settings`, then a plain
file write), `.lrc`/UltraStar `.txt` (`formats::export_lrc`/
`export_ultrastar`, same timing), paired audio (`export::copy_paired_audio`,
run once regardless of how many of the three text-ish outputs
triggered it), then - if instrumental audio, vocals audio, or video's
"remove vocals" was requested - vocal separation runs *exactly once*
and every output that needs a stem reuses the same `vocals::Separation`
(see the Vocal Separation deep dive above) - plus, when lines or
sections are marked "keep original vocals," one shared
`mix_keep_ranges` result for the instrumental, zip and video (built from
`lyrics::keep_vocal_sections` over the *lead-in-shifted* inputs, so it
lines up with the padded audio) - and finally `.mp4`
(`video::render_video`, which itself spawns the actual `ffmpeg` encoder
process and, if a background video was chosen, a *second* `ffmpeg`
process purely for decoding it - two separate subprocesses cooperating
within this one phase of this one background thread). `main.rs::
poll_combined_export` applies the final `Vec<ExportOutcome>` to the
status bar once the thread signals completion - each output succeeds or
fails independently, so a missing `ffmpeg` (video export) doesn't stop
the `.cdg`/`.lrc` outputs that don't need it.

### A song request, from a phone to the TV

A guest named Sam is on the venue's Wi-Fi, has scanned the QR code, and
taps **Add** on song 1234. Here's everything that happens, across three
programs.

1. **On the phone (`phone.js`).** `request` gives the message a fresh
   request ID (`newId`) and puts `{t: "queue", r, song: 1234}` in the
   outbox, saved in `localStorage` so a reload or lost signal doesn't
   lose it. **Your songs** (on the Line-up tab) shows it straight
   away, marked "Waiting to send". `flushOutbox` seals each waiting message with the room key (`seal`, Web Crypto
   AES-GCM, associated data `"<room>|g"`) and sends `{d: "<sealed>"}`
   over the WebSocket.
2. **At the relay (`worker.js`, `Room.webSocketMessage`).** The message
   is from a guest socket, so the relay checks its size and Sam's token
   bucket, then forwards `{t: "msg", c: "<Sam's connection>", d}` to the
   desktop. The relay adds the connection ID from the socket's own
   attachment, not from anything the phone sent. It never sees inside
   `d`.
3. **On the desktop's relay thread (`relay.rs`, `session`).** The read
   returns the text. It parses as `FromRelay::Msg`, becomes
   `LinkEvent::Msg { conn, sealed }` on a channel, and the thread calls
   the repaint callback so egui draws a frame soon even if nobody is
   touching the mouse.
4. **On the UI thread, next frame (`Phones::tick`).** `link.poll()` hands
   over the event. `RoomCrypto::open(Dir::FromGuest, ..)` checks the tag
   and decrypts, and serde turns the JSON into `FromPhone::Queue`. Bad
   key, damaged text or an unknown message type: ignored, with a note
   for the host.
5. **The rules (`RoomLogic::handle` -> `request`).** The connection's
   rate limit, then `request`: a new request ID, Sam is `In`, and
   `singer_for` finds Sam's singer. The `Queue` closure checks that
   requests aren't paused and Sam isn't adding songs too fast, looks up
   number 1234 in the phone song list's `by_number` map, and calls
   `show.queue_song`, the same method behind the operator's own
   "Queue for…" menu. The answer, `Ack { r, ok: true }`, is remembered under Sam's
   request ID, so if the phone sends it again after a reconnect, it gets
   the same answer and nothing is queued twice.
6. **Telling everyone (`refresh`, same frame).** The rotation changed,
   so every phone gets a new `Rotation` (names only), and Sam gets a new
   `You` with the song in it. `Phones::send_out` seals each with
   `Dir::FromHost` and hands them to the relay thread, which sends them
   on its next pass, within 40 ms.
7. **Back on the phone.** The `Ack` takes the request out of the outbox,
   and the `You` message redraws **Your songs**. The Line-up tab shows
   Sam's place.
8. **The show saves itself** (`Night::logic` -> `save_if_changed`
   -> `showfile::save`), so a crash now wouldn't lose Sam's song.
9. **Sam's turn.** When the operator presses **▶ Start next singer** (or
   the auto-advance countdown ends), `Night::start_next` calls
   `show.start_next()`, then `play_current` asks the `Player` to play the
   file. It was probably preloaded while the previous singer sang. The
   singer screen switches from `Screen::UpNext` to `Screen::Picture`,
   and every phone's line-up shows Sam singing.

Two things make this robust. The phone keeps the request until the
desktop confirms it (the outbox), and the desktop makes resending
harmless (the request-ID check in step 5). If the Wi-Fi drops after step
1, after step 3 or after step 5, the request arrives exactly once.

In local-only mode the path is the same, minus the internet: step 1
base64url-encodes instead of sealing, step 2 happens in the desktop's own
`local.rs` (`guest_loop`), and step 3's `LinkEvent::Msg` comes from there
instead of the relay thread.

## Rust Concepts Used Here

Not a Rust tutorial - a map from language/library features you'll run
into reading this codebase to the exact place each one actually appears,
so an unfamiliar pattern has a concrete real example to check against
rather than an abstract explanation.

- **`Option`/`Result` and `?`** - the backbone of almost every function
  in this crate. `lyrics::parse_timecode` returns `Option<f64>` (`None`
  means "not a valid time," not "zero"); almost everything in the
  Audio/DSP/ML chapter returns `anyhow::Result<T>`, propagated with `?`.
- **`let`-`else`** - used 100+ times across the crate for "bail out early
  if this isn't `Some`/doesn't match," e.g. `main.rs`'s
  `toggle_backing_line` starts with
  `let Some(line) = self.lines.get_mut(idx) else { return; };` - if `idx`
  doesn't point at a real line, there's nothing to toggle. Prefer
  this over a nested `if let Some(x) = y { ... } else { return; }` for
  exactly this "exit immediately otherwise" shape.
- **Enums with associated data and methods, matched exhaustively** -
  `lyrics::Singer`, `lyrics::CountdownMode`, `video::Background`,
  `video::VideoCodec`, `main.rs`'s `PendingUnsavedAction` (`NewProject` vs.
  `LoadProject(PathBuf)` - the second variant actually carries data). Every
  one of these gets matched without a wildcard `_` arm wherever its full
  set of cases matters, so adding a new variant forces the compiler to
  point at every place that needs updating.
- **`anyhow` for application-level error handling** - `.context("...")`/
  `.with_context(|| format!("..."))` to attach a human-readable "what was
  being attempted" message without losing the original error (see almost
  any `Result`-returning function in the Audio/DSP/ML or Data Model
  chapters); `anyhow::bail!`/`anyhow::ensure!` for "fail right here with
  this message" and "fail unless this condition holds," e.g.
  `ctc.rs`/`align.rs`'s `anyhow::ensure!(...)` guards.
- **Traits implemented, not just consumed.** This crate defines no
  custom traits of its own; it implements traits defined elsewhere. The
  important one is `eframe::App`, implemented by `KaraokeApp` in
  `main.rs` - its `ui` method (called every frame) and `on_exit` are the
  entire GUI's entry point. The other is the standard library's
  `Default`, written by hand (`impl Default for X`, as opposed to
  `#[derive(Default)]`) wherever the right default isn't "every field
  zero/empty" - `CdgWriter`, `export::Palette`, `lyrics::TimingSettings`,
  `timeline::View`, `prefs::Prefs`, among others.
- **`#[derive(...)]`** - `Clone`/`Copy`/`Debug`/`PartialEq`/`Eq`/`Default`
  stacked on small enums and structs throughout (e.g. `codex::Article`'s
  `#[derive(Clone, Copy)]`, added specifically so `all_articles()` could
  build a combined `Vec` - see that chapter). `serde::Serialize`/
  `Deserialize` on everything that round-trips through a project file.
- **`#[serde(default)]` / `#[serde(default = "fn_name")]`** - how
  `project::ProjectFile` stays loadable across every version of itself
  that ever existed: a field added later just needs one of these two
  attributes (see the Data Model chapter's `project.rs` gotchas for why a
  *named* default function is sometimes required instead of the bare
  attribute).
- **Closures as parameters, especially `impl FnMut(f32)`** - every long-
  running operation reports progress through one (`MdxSeparator::separate`'s
  `on_progress`, `Aligner`-driving code in `main.rs`), called from deep
  inside a loop without that loop needing to know *what* the caller does
  with each update.
- **`Arc`/`Mutex`/`AtomicU32` for cross-thread communication** - the
  entire background-job pattern from the "How the Modules Talk" chapter.
  Worth noticing *which* of the two is used for what: `AtomicU32` for a
  single number updated frequently without blocking (progress), `Mutex`
  for a richer value set rarely (the final result) - using a `Mutex` for
  progress too would work, just with unnecessary lock contention on
  every single update.
- **Lifetimes on a struct, not just a function** - `lyrics::TimedWord<'a>`
  borrows `&'a str` for its `text` field rather than owning a `String`,
  since every `TimedWord` is produced fresh from an already-alive
  `TimedLine` and never outlives it.
- **`'static` string slices as compile-time-embedded data** -
  `codex::Article`'s `title`/`category`/`content` fields, and every
  `include_str!`/`include_bytes!` call in the crate (`codex.rs`'s whole
  `ARTICLES` table, `fonts.rs`'s `BUNDLED_FONTS`, `align.rs`'s
  `vocab_json()`, `video.rs`'s embedded DejaVu fonts). Slicing a
  `&'static str` (as `codex::split_markdown_chapters` does) produces more
  `&'static str`s, never a lifetime that needs tracking back to a
  particular call.
- **`OnceLock` for "compute once, cache for the life of the process"** -
  `codex::all_articles()` and `onnxrt.rs`'s own `INIT` (guarding
  `ensure_loaded`'s one-time ONNX Runtime load) are two independent,
  genuine uses of the same pattern, not a coincidence of similar-looking
  code.
- **`std::mem::take`/`std::mem::swap`** - `lyrics::group_into_blocks` and
  `formats::import_kok` both use `std::mem::take(&mut current)` to move a
  `Vec` out of a loop variable while leaving an empty one behind, instead
  of cloning; `video.rs`'s background-video frame handling uses
  `std::mem::swap` to hand a freshly-read buffer over without an extra
  copy.
- **`const fn`** - `cdg::CdgColor::new` and `align::AlignLanguage`'s
  `code()`/`label()` can run at compile time where needed, though nothing
  in this crate currently requires that (regular `fn` would behave
  identically for every real call site today) - it's a cheap, free-to-add
  guarantee for simple, pure constructors/lookups.
- **egui's immediate-mode model** - there's no persistent widget tree or
  event-callback system; `ui()` runs top-to-bottom every frame and
  *is* the UI, which is why `ctx.request_repaint()` matters (see "How the
  Modules Talk") and why so much of `main.rs` reads as straight-line
  imperative code rather than a tree of components.

## How-To Recipes

Step-by-step starting points for common changes - naming the exact
files/functions to touch, in the order you'd touch them. Each assumes
you've read the relevant chapters above.

### Add a new auto-align language

1. Get the model's vocab (a HuggingFace-style `vocab.json`) and save it
   to `assets/align_vocab/<code>.json`.
2. Download the model's real `.onnx` file once and compute its SHA-256 -
   this project pins a verified hash for every downloaded model (see the
   Audio/DSP/ML chapter's `model_assets.rs`/`align.rs` sections); don't
   invent or copy a hash from somewhere else.
3. In `src/align.rs`: add a new `AlignLanguage` variant, add it to
   `AlignLanguage::ALL`, and add its arm to `code()`/`label()`/
   `vocab_json()` (an `include_str!` of the file from step 1)/
   `model_filename()`/`model_download_url()`/`model_sha256()` (the hash
   from step 2).
4. Nothing else needs to change - `main.rs`'s language picker already
   iterates `AlignLanguage::ALL` generically.
5. Verify: `cargo test align::tests::every_bundled_vocab_parses_and_has_a_
   blank_and_delimiter` passes automatically (it iterates `ALL`); for a
   real end-to-end check, the `#[ignore]`d `real_model_smoke_test` (see
   "Debug an alignment problem" below).

### Add a new lyric export format

1. In `src/formats.rs`: write an `export_<format>(timed: &[TimedLine],
   title: Option<&str>, artist: Option<&str>) -> String`, following
   `export_lrc`/`export_ultrastar`'s shape (consume `&[TimedLine]`,
   never `Vec<LyricLine>` - export always works from *resolved* timing).
   If the format should also be importable, add `import_<format>` and a
   `detect_format` case too (see `CONTRIBUTING.md`'s own note on not
   guessing an unconfirmed format's grammar).
2. In `src/main.rs`: add an `export_<format>: bool` field to
   `KaraokeApp`, a checkbox in `draw_export_dialog`, and a branch in
   `start_combined_export`'s background thread (write the file, push an
   `ExportOutcome`, include it in the `phase_count` calculation).
3. Add tests in `formats.rs` mirroring the existing LRC/UltraStar ones
   (a basic round trip at minimum).
4. Update `FEATURES.md`'s "Exporting to..." section and
   `CHANGELOG.md`.

### Add a new UI panel or setting

1. Add the field to `KaraokeApp` in `main.rs`.
2. Add the widget - inline in `ui()`'s relevant panel closure if it
   belongs with existing content there (most of this app's UI works this
   way - see the `main.rs` chapter's "Why `ui` is so long"), or a new
   `draw_*` method only if it's a genuinely self-contained window/dialog.
3. **Decide if it should persist per-project.** If yes: add it to
   `project::ProjectFile`, with `#[serde(default)]` (or a named default
   function if the right default for an old file isn't `Default::default()`
   - see the Data Model chapter's `project.rs` gotchas), and wire it into
   both `to_project_file` and `apply_project_file`. If it's session-only
   (like the export dialog's own checkboxes), it deliberately *shouldn't*
   touch `project.rs` at all - `apply_project_file` resets session-only
   fields to fresh defaults on every load, so don't let a new field
   accidentally bypass that.
4. If it affects timing math specifically, consider whether it belongs in
   `lyrics::TimingSettings` instead of a bare `KaraokeApp` field - that's
   the existing pattern for anything export/preview/`.cdg`/`.mp4` all need
   to agree on.

### Change CD+G colors, layout, or palette behavior

- **Colors/presets**: `export::Palette` and its 5 presets
  (`default`/`high_contrast`/`sunset`/`ocean`/`abyssal`) are the single
  source of truth - `main.rs`'s `ColorPreset::palette()` just calls
  through to one of these. A new preset needs a new `Palette` constructor
  method plus a `main.rs::ColorPreset` variant; it does **not** need any
  change to `video::VideoPalette` - the video renderer's colors are
  derived fresh from the *same* live `egui::Color32` fields every frame
  (see "How the Modules Talk"), never from `export::Palette` directly.
- **Layout**: the fixed row constants at the top of `export.rs`
  (`TITLE_ROW`/`CURRENT_ROW`/`BACKING_ROW`/`PREVIEW_ROW`/`COUNTDOWN_ROW`,
  ..., plus `PAGE3`/`PAGE4` for the page layouts) assume a specific
  vertical budget within the safe 16-row canvas -
  moving one means checking every other row it might now collide with,
  especially the 2-row-tall title/current bands.
- **Palette budget**: this app already uses 14 of CD+G's 16 color slots
  (see the Rendering & Output chapter's `export.rs` gotchas) - adding a
  new always-visible color needs one of the 2 genuinely free high-CLUT
  slots, or taking over a slot nothing currently uses at the same time.

### Add a new font

- **Bundled** (ships inside the binary, always available): drop the
  `.ttf`/`.otf` under `assets/fonts/<name>/`, add an entry to
  `fonts.rs`'s `BUNDLED_FONTS` (an `include_bytes!` + display name pair),
  and add its license info to `THIRD_PARTY_LICENSES.md`. Check the
  license first - `CONTRIBUTING.md`'s bar is commercial use and
  redistribution both genuinely permitted, the same class of license
  DejaVu/Creepster/Nosifer already use; this project has already turned
  down one otherwise-good-looking font ("Bloodlust") over exactly this.
- **Not bundled** (whatever's installed on the user's own machine):
  nothing to do - `fonts::list_family_names`/`load_family_bytes` already
  enumerate every installed system font generically via `font-kit`.
- Either way: this only ever affects the video export and live preview.
  The `.cdg` export has its own short list (`cdg_text.rs`'s `CdgFont`),
  for fonts checked to stay readable with no smoothing at 13-24 px; see
  that section before adding one there.

### Add a new Codex section

- **A short, self-contained doc** (the common case): add a root-level
  `.md` file, then one new `Article { title, category, content:
  include_str!("../YourDoc.md") }` entry to `codex.rs`'s `ARTICLES`
  table. `main.rs`'s `draw_codex` needs no changes - it already iterates
  `codex::all_articles()` generically.
- **Something long enough to want its own in-app chapter navigation**:
  follow this very guide's own pattern instead of adding a single giant
  article - see the Rendering & Output chapter's `codex.rs` section for
  why (`egui_commonmark` has no anchor-link support) and exactly how the
  `"## "`-heading split works.

### Debug an alignment, audio, or export problem

- **Forced alignment producing bad word timing**: first confirm it's not
  the host *line's* own tapped window that's off (auto-align can only
  search within `[line.start - WINDOW_PAD_SECS, line.sing_end +
  WINDOW_PAD_SECS]` - a mistimed line has no good window to search at
  all). For the alignment math itself, `src/align.rs`'s real-audio
  integration test is the right tool:
  `ABYSSAL_CDG_ALIGN_TEST_WAV=<path> cargo test --release
  align::tests::real_model_smoke_test -- --ignored --nocapture` (needs a
  real ~1.2GB model already cached - see `model_assets.rs`). For the
  trellis/backtrack logic specifically, reach for `ctc.rs`'s synthetic-
  emission tests instead - no model or real audio needed to isolate a
  pure alignment-math bug.
- **A real `ffmpeg`/vocal-separation problem**: `ffmpeg_path.rs`'s
  `cargo test --release ffmpeg_path::tests::command_produces_a_working_
  ffmpeg -- --ignored --nocapture` exercises the exact same `command()`
  every real call site uses, against a real bundled/cached `ffmpeg`.
  `vocals.rs`'s `cargo test --release vocals::tests::real_model_smoke_
  test -- --ignored --nocapture` does the same for the separation model
  (synthetic tones, not real music - it only checks the pipeline runs to
  completion without NaNs/silence, not separation *quality*).
- **A `.cdg`/`.mp4` export looking wrong for one specific song**: since
  `main.rs` itself isn't unit-tested (see its own chapter), the fastest
  path is usually reproducing the exact lyrics/timing as a new test in
  the *lower* layer that actually renders it - `export.rs`'s or
  `video.rs`'s own test module, constructing the minimal `LyricLine`s
  that trigger the bad output, rather than trying to debug through the
  whole GUI.
- **Something that only reproduces on a real end-user machine, never in
  CI or on a dev box**: check whether it's actually a packaging/signing
  issue rather than a logic bug first - this exact class of bug has hit
  this project twice (macOS hardened-runtime library validation,
  Windows MinGW runtime DLLs - see the Audio/DSP/ML chapter's
  `ffmpeg_path.rs` gotchas) and in both cases the application code itself
  was entirely correct.

### Add a message to the phone protocol

Say phones should be able to ask for a song to be moved to the end of
their list. A new phone-to-desktop request touches both ends:

1. **`src/host/protocol.rs`** - add a variant to `FromPhone`, e.g.
   `ToEnd { r: ReqId, entry: u64 }`. With
   `#[serde(tag = "t", rename_all = "kebab-case")]`, it arrives as
   `{"t":"to-end","r":"...","entry":7}`. If it needs a new refusal
   reason, add it to `Why`.
2. **`src/host/phones.rs`** - handle it in `RoomLogic::handle`. A request
   that changes the show goes through `request(conn, &r, now, |me, gid,
   sid, show| ..., show)`, so it gets the duplicate check and the
   "only admitted guests, only their own singer" rules for free. Inside
   the closure, check the entry is the guest's own (copy `Move`'s
   `show.find_entry(entry)` match) and call the `Show` method that does
   the work.
3. **Tests** - add one to `phones.rs`'s tests with the `T` helper:
   join a guest, queue two songs, send the new message, check the order
   with `songs_of`, and check another guest gets `Why::NotYours`.
4. **`relay/src/phone/phone.js`** - send it with
   `request({ t: "to-end", entry })` from the place in `renderMine`
   where the other buttons are built. `request` handles the outbox and
   resending; `onAck` shows a toast if the desktop says no (add a line
   for any new `Why` to `WHY_TEXT`).
5. **Versions** - an old desktop that doesn't know `to-end` can't parse
   the message and ignores it, so the phone would wait forever. If the
   new page could meet an old app, bump `VERSION` in `protocol.rs` and
   `PROTOCOL` in `phone.js` together, so the mismatch is reported
   clearly instead.
6. **Run it for real** - `cargo test`, then the browser test
   (`relay/test/phone-e2e.mjs`, steps at the top of the file) against a
   local relay (`cd relay && npx wrangler dev`).

The relay needs no change: it never looks inside messages.

## Build, Test, CI & Release

**Local build.** `cargo build --release` / `cargo test` / `cargo run
--release` - see `README.md`'s "Building" section for OS package
prerequisites and `CONTRIBUTING.md`'s "Before opening a PR" checklist
(`cargo test`, `cargo clippy --all-targets` with no *new* warnings, a
unit test for anything touched in the pure-logic modules, a `CHANGELOG.md`
entry). If the build fails outright, `BUILD_TROUBLESHOOTING.md`'s first
guess is almost always right: this project's committed `Cargo.lock`
needs Rust 1.95+ (the strictest `rust-version` of any locked dependency -
egui/eframe 0.37 - and declared as `rust-version` in `Cargo.toml`),
and an OS-packaged `rustc` is frequently older than that - switch to
`rustup` rather than chasing the error further. `cargo build`/`cargo
test` need none of `ffmpeg`, `openh264`, or any ONNX model file - those
are only resolved at *runtime*, the first time a feature that actually
needs one runs (see the Audio/DSP/ML chapter).

**`build.rs`** runs on every `cargo build`, but only *does* anything on
Windows: embeds the app icon and version/description metadata into the
compiled `.exe`'s own PE resources (see the Rendering & Output chapter -
this is separate from `cargo packager`'s own, installer-only icon
config).

**Host mode is a Cargo feature.** `host` is on by default, so `cargo
build` and `cargo test` include it. `cargo build --no-default-features`
builds the editor alone, and `cargo test --no-default-features` runs
the editor's tests alone - worth running after any change to `main.rs`
near a `#[cfg(feature = "host")]`, since that's where the two builds
can drift apart.

A few Host mode tests need a relay running and are marked `#[ignore]`:
start one locally (`cd relay && npx wrangler dev`), then run them with
`ABYSSAL_TEST_RELAY=http://127.0.0.1:8787 cargo test -- --ignored`.
`relay/test/phone-e2e.mjs` drives the real phone page in headless
Chromium against a room hosted by the real desktop code; the steps are
at the top of that file. It runs against local-only mode too
(`ABYSSAL_TEST_RELAY=local`, no relay needed), where it also checks the
page really is an insecure one, as on a phone.

**CI** (`.github/workflows/ci.yml`) runs on every push/PR: one job across
all 3 platforms (`cargo fmt --check`, `cargo clippy --all-targets -D
warnings`, `cargo test`, `cargo build --all-targets`, then clippy and
`cargo test` again with `--no-default-features`), plus a separate
`cargo audit` job checking `Cargo.lock` against the RustSec advisory
database.

**Release** (`.github/workflows/release.yml`), triggered by pushing a
`v*` tag, is the big one - for each of 4 platform targets: runs
`scripts/build-ffmpeg.sh` (see the Rendering & Output chapter), fetches
Cisco's openh264 runtime binary (HTTPS, SHA-256-verified against a
pinned hash - see the Audio/DSP/ML chapter), fetches the bundled MDX
model and ONNX Runtime (building the latter from source for the one
target with no prebuilt binary, macOS x86_64), `cargo build --release`,
then `cargo packager` to produce the actual installer. A separate
`release` job downloads every platform's artifacts, generates a
`SHA256SUMS.txt` alongside them, and creates the GitHub release. Every
action in both workflows is pinned to a commit SHA rather than a mutable
version tag (a deliberate security-hardening change - it protects
against a compromised/retargeted upstream Action tag silently
changing what CI executes).

**Where this is genuinely fragile, and why**: the release workflow is
the one part of this project that can't be fully exercised outside real
CI (no local machine has all 4 target platforms, and some of its steps -
the macOS cross-compile, the Windows MSYS2 build - were written from
each tool's own documented flags rather than run locally first). Several
real, previously-shipped bugs only ever surfaced on a genuine release
build or a real end-user's machine: the macOS arm64 openh264 NEON
assembly failure, the AppImage `linuxdeploy` dependency-discovery issue,
the macOS hardened-runtime library-validation rejection, the Windows
MinGW-runtime-DLL startup failure (see the Audio/DSP/ML chapter's
`ffmpeg_path.rs` gotchas for those two), and the AppImage's `AppRun`
permissions (cargo-packager sets it to mode 764, which newer
`appimagetool` builds refuse to package - `release.yml`'s Package step
now makes it executable first). If
something only breaks on a tagged release, start by assuming it's one of
these classes of issue, not a logic bug in the Rust code itself.

## Suggested Reading Order

There are two paths: one for people new to Rust or to programming, which
starts with the smallest, simplest files, and one for people who
already know Rust and want to understand the whole app quickly.

### If you're new to Rust

The big files (`lyrics.rs` at about 4,400 lines, `main.rs` at over
12,000) are where the app's most important code lives, but they're a
hard place to start. This path begins with small files you can read
completely, and each stage adds one new kind of code. Every file has a
chapter in this guide, and your editor's "go to definition" (usually
F12 or Ctrl+click) jumps to anything a file uses from somewhere else.

**Habits that help on every stage:**

- **Read the tests first.** They're at the bottom of each file, and each
  one is a small, concrete example: "given this, the function returns
  that". Then read the function itself.
- **Run a file's tests by itself**, for example `cargo test timeline::`,
  and try changing something to see what fails - the same as step 11
  of [Start Here](#start-here-your-first-rust-file).
- **Don't aim to understand every line.** Get the overall idea of a
  function, then move on. Things click on the second or third file that
  uses the same pattern.

**Stage 1 - small files that save settings.** You've already read
`recent.rs` in [Start Here](#start-here-your-first-rust-file). Next:

1. **`onboarding.rs`** (under 100 lines) - remembers whether you've
   accepted the disclaimer. Almost the same shape as `recent.rs`, so
   it's a chance to check your understanding without help.
2. **`prefs.rs`** (under 200 lines) - your per-computer settings, such
   as tap latency and UI size. New here: a hand-written `impl Default`,
   `#[serde(default = "...")]` for settings added in later versions, and
   checking that loaded values are within sensible limits.

**Stage 2 - pure logic with lots of tests.** No files, no GUI: data
in, answer out.

3. **`timeline.rs`** (about 540 lines, 17 tests) - the math behind the
   fine-tuning timeline: converting between seconds and pixels, and
   working out what a drag does. It uses nothing from any other file in
   the app. Good for enums (`DragMode`), small structs (`View`,
   `DragBounds`), methods in `impl` blocks, and `match`. Try
   `classify_drag` first: about ten lines that decide whether you
   grabbed a bubble's left edge, right edge, or middle.
4. **`checks.rs`** (about 450 lines) - the pre-export checklist in the
   export dialog. Your first file that uses types from another module
   (`use crate::lyrics::{...}`), so it's a gentle introduction to
   `LyricLine` before you meet `lyrics.rs` itself. Each check walks over
   the song's lines, some with plain `for` loops and some with iterator
   chains (`.iter()`, `.zip()`, `.chain()`), so you can compare the two
   styles side by side.

**Stage 3 - working with bytes.** How a program writes a real file
format, one byte at a time.

5. **`zipfile.rs`** (about 220 lines) - writes the `.zip` for MP3+G
   exports. Numbers written as bytes (`to_le_bytes`), hexadecimal
   constants (`0x0403_4b50`), and `bail!` for errors.
6. **`cdg.rs`** (about 300 lines) - the lowest level of the `.cdg`
   format: 24-byte packets, colors and tiles. Pair it with the CD+G
   entries in the [Glossary](#glossary).

**Stage 4 - the data model.** Now the core of the app. Don't read
`lyrics.rs` top to bottom; read these parts, in this order:

7. **`lyrics.rs`'s main types** - `LyricLine` (one line of the song:
   its text, singer, and timing), the `Singer` enum, and `KeepSection`.
   Every other part of the app works with these.
8. **Small `lyrics.rs` functions with tests** - `format_timecode` and
   `parse_timecode` (with the `timecode_format_and_parse_round_trip`
   test), then the keep-vocals functions `add_keep_section`,
   `normalize_keep_sections` and `shift_keep_sections`, each followed by
   its tests.
9. **`lyrics.rs`'s `parse_pasted_lyrics` and `resolve_timing`** - how
   pasted text becomes lines, and how raw timings become the clean,
   ordered `TimedLine`s every export reads. These are longer; read the
   [`lyrics.rs` chapter](#lyricsrs---the-data-model) alongside them.
10. **`project.rs`** - how all of the above is saved as a `.abyzl` file
    and loaded back, including from older versions of the app.

**Stage 5 - how the window ties it together.** Don't read `main.rs`
from the top. Follow one feature through it instead:

11. **The Recent menu** - search `main.rs` for `menu_button("🕘 Recent"`.
    You already know `recent.rs`; this is the GUI side.
12. **The K key** (keep original vocals) - search for `fn
    mark_keep_point`, then follow what it calls into `lyrics.rs`. It
    shows how a key press becomes a change to the song's data, and how
    undo notices it without extra code. The
    [`main.rs` chapter](#app-core-mainrs) explains the pieces.

After this you have the foundations. Switch to the path below for the
rest of the app - you'll find most of its early steps already familiar.

### If you already know Rust

The order this guide was written in is a reasonable default (it's the
order that let each chapter build on real understanding from the one
before it, not an arbitrary choice):

1. **This guide's own Big Picture/Project Map/Glossary** - the shape of
   the whole thing before any code.
2. **`lyrics.rs`** - the data model everything else is built on; nothing
   else will make sense without it.
3. **`main.rs`** - skim it once, specifically to see how `lyrics.rs`'s
   types actually get used end to end (tapping, the timing table, the
   timeline), even though it's the file you'll come back to piece by
   piece rather than read start to finish in one sitting.
4. **`formats.rs` then `timeline.rs`** - the two direct consumers of
   `lyrics.rs`, each small enough to read in one sitting.
5. **`cdg.rs` → `font.rs` → `export.rs`** - the complete, simpler of the
   two renderers, in the order each builds on the last. Then
   `checks.rs` (the pre-export checklist), `zipfile.rs` (the MP3+G
   `.zip`), and the two readers of real `.cdg` bytes: `cdg_decode.rs`
   (the preview's exact-output mode) and `cdg_import.rs` (Import timing
   from .cdg).
6. **`project.rs`, `recent.rs`, `prefs.rs`, `onboarding.rs`** - the
   persistence layer, now that you know what's actually being persisted.
   Then `audio.rs` and `waveform.rs`, playback and the timeline's
   waveform.
7. **`stft.rs` → `mdx.rs` → `vocals.rs`** - vocal separation end to end,
   reading the DSP foundation before the algorithm that depends on it.
8. **`ctc.rs` → `align.rs`** - forced alignment, same reasoning.
9. **`model_assets.rs` and `onnxrt.rs`** - can come any time after step
   7, but make more sense once you've seen what actually calls them.
10. **`fonts.rs` → `video.rs`** - the richer renderer, once `export.rs`
    (which it partially depends on) is already familiar.
11. **`ffmpeg_path.rs`** - last among the "real" modules, since it's a
    supporting utility nearly everything in steps 7-10 leans on but none
    of them are *about*.
12. **`codex.rs`, `build.rs`, `scripts/build-ffmpeg.sh`** - tooling and
    meta-concerns, read whenever you need them rather than up front.
13. **Host mode, any time after step 5** - it barely touches the editor.
    Start with `host/mod.rs` and `night.rs` for the shape, read
    `rotation.rs` (the pure logic) closely, then `worker.rs` and
    `player.rs` for the threads. For phone requests: `protocol.rs` ->
    `e2e.rs` -> `phones.rs` -> `relay.rs`, then `relay/src/worker.js`
    and `relay/src/phone/phone.js`, and finish with the "A song request,
    from a phone to the TV" Deep Dive. `local.rs` makes sense last: it's
    `worker.js` again, in Rust.

If you're arriving to fix one specific kind of bug rather than learn the
whole codebase, it's faster to start from whichever Deep Dive matches
and follow its own file references outward instead of this list.

## Practice Exercises

Reading code teaches you a lot; changing it teaches you more. There are
two sets here:

- **Exercises 1-5 are step by step**, for anyone new to Rust. Each
  says exactly which file to open, what to type or change, which
  command to run, and what you should see. Worked answers are at the
  end of this chapter, under [Check your answers](#check-your-answers) -
  try first, then compare.
- **Exercises 6-10 give hints only**, and are larger. Working out which
  files to change is part of the exercise.

**Before you start each exercise:**

1. Run `cargo test` and check that everything passes, so you know any
   failure afterwards came from your change.
2. If you get stuck and want to start over, `git checkout -- src/`
   throws away all your changes to the source code. (It only touches
   files under `src/`, and it can't be undone, so make sure that's what
   you want.)

**When you've finished each one**, run the same checks CI runs on every
change:

```bash
cargo fmt                                   # formats your code the standard way
cargo clippy --all-targets -- -D warnings   # fails on any warning
cargo test                                  # every test must pass
```

None of these exercises needs a real song or ML model - the tests and
the compiler do the checking.

### Step-by-step exercises

**1. Your first test** - `src/recent.rs`

You've already read this file in
[Start Here](#start-here-your-first-rust-file). Its tests check
`push_front` on lists that already have items in them, but not on an
empty list.

1. Scroll to the `mod tests` block at the bottom of `src/recent.rs`.
2. Below the `push_front_dedupes_and_moves_to_front` test, add a new
   test named `push_front_into_an_empty_list`. It should:
   - make an empty list: `let mut list: Vec<PathBuf> = Vec::new();`
     (the `: Vec<PathBuf>` tells Rust what kind of list it is, because
     an empty list gives it no clue);
   - call `push_front` with `PathBuf::from("first")`;
   - use `assert_eq!` to check the list is now exactly
     `vec![PathBuf::from("first")]`.
3. Run `cargo test recent::`.

**What you should see:** `test recent::tests::push_front_into_an_empty_list ... ok`
and `test result: ok. 5 passed` - one more than before.

**Make sure it can fail.** A test that can never fail checks nothing.
Change `"first"` in your `assert_eq!` to `"second"` and run the tests
again: your test should now fail, showing `left` (what the code made)
and `right` (what you expected). Change it back.

**2. Test an edge case** - `src/checks.rs`

The pre-export checklist warns about lines sung for under 0.3 seconds
(`MIN_LINE_SECS`), because those are almost always an accidental
double-tap. There's a test that a 0.1-second line *is* flagged
(`double_tapped_line_is_flagged`). Good testing also checks the
opposite: that a normal line is *not* flagged.

1. Open `src/checks.rs` and find the `mod tests` block. Read the
   helpers at its top: `timed(text, start, end)` makes a timed line,
   and `check(lines, duration)` runs the whole checklist on them.
2. Read `double_tapped_line_is_flagged`, then add a new test below it
   named `half_second_line_is_not_flagged`. Make one line with
   `timed("fine", 1.0, 1.5)`, pass it to `check` with `None` for the
   duration, and check that there are no issues at all.
3. Run `cargo test checks::`.

**Hint:** a `Vec` has an `is_empty()` method. To see *what* went wrong
when a check like this fails, `assert!` can take a message after the
condition: `assert!(issues.is_empty(), "{issues:#?}");` prints every
issue it found.

**Why half a second, not exactly 0.3?** Decimal numbers in computers
are often stored *very slightly* off: in Rust, `1.3 - 1.0` is
`0.30000000000000004`, but `2.3 - 2.0` is `0.2999999999999998`, which is
under 0.3. Tests that sit exactly on a limit can pass or fail depending
on which numbers you picked. Keep test values clearly on one side of
the limit.

**3. Add a method, then use it** - `src/lyrics.rs`

`KeepSection` (a part of the song where vocal removal keeps the
original voice) has a `start` and an `end`, in seconds. Code that needs
its length works out `end - start` each time. Give the struct a method
for it.

1. In `src/lyrics.rs`, search for `pub struct KeepSection`.
2. Right after the struct's closing `}`, add an `impl KeepSection`
   block with one method, `pub fn duration(&self) -> f64`, that returns
   `self.end - self.start`. Give it a `///` doc comment saying what it
   returns.
3. Run `cargo build`. You'll get a warning:

   ```
   warning: method `duration` is never used
       --> src/lyrics.rs:1981:12
   ```

   The compiler noticed that nothing calls your method yet. This
   project's CI treats every warning as an error, so this would fail
   there - unused code has to be used or removed.
4. Use it. A little further down, `normalize_keep_sections` throws away
   sections that don't run forwards, in two places, with
   `k.end > k.start`. Change both to `k.duration() > 0.0`. (That's a
   *refactor*: the code is written differently, but does exactly the
   same thing.)
5. Add a test named `keep_section_duration_is_end_minus_start` near the
   other keep-section tests (search for
   `fn add_keep_section_accepts_either_order_and_merges`). Make a
   `KeepSection` from 10.0 to 12.5 and check its `duration()` is `2.5`.
6. Run `cargo build` (no warning now), then `cargo test keep_section`.

**What you should see:** your new test passing, and every existing
keep-section test still passing. That's the point of tests when you
refactor: they prove you didn't change the behaviour.

**4. Every word timed by hand** - `src/lyrics.rs`

Each line's words get their highlight times from an *estimate*,
weighted by how long each word is, unless a word has been timed by hand
(`word_overrides`). No test yet checks a line where *every* word was
timed by hand, so the estimate is never used at all.

1. In `src/lyrics.rs`, search for
   `fn manual_word_override_takes_precedence_over_estimate`. Read it:
   it builds a line, times one word by hand, resolves the timing, and
   checks the result. You'll copy its shape.
2. Below it, add a test named
   `every_word_overridden_uses_only_the_manual_times`:
   - make a line `"one two three"` with `LyricLine::new`, and set its
     `start` to `Some(10.0)`;
   - set its `word_overrides` to
     `vec![Some(10.0), Some(11.2), Some(12.5)]` - one time per word;
   - resolve it with `resolve_timing(&lines, Some(20.0))`, and get the
     words with `word_timings(&timed[0])`;
   - check every word's `highlight_at` is exactly the time you gave it,
     and every word's `is_manual` is `true`.
3. Run `cargo test every_word`.

**Hint:** to compare all three times at once, collect them into a
`Vec`: `words.iter().map(|w| w.highlight_at).collect()`. To check
something is true of every item, iterators have `.all(...)`.

**5. Add a color preset** - `src/export.rs` and `src/main.rs`

The Colors panel's **Preset** dropdown offers ready-made color schemes.
Add your own. This one touches two files, and the compiler will guide
you through most of it.

1. **Make the colors.** In `src/export.rs`, find `pub fn sunset()`.
   Copy the whole function, paste it just after, rename it (say,
   `forest`), and change its colors. Each `CdgColor::new(r, g, b)`
   takes red, green and blue from **0 to 15** - the `.cdg` format only
   has 16 levels of each.
2. **Add it to the list of presets.** In `src/main.rs`, search for
   `enum ColorPreset` and add a `Forest` variant after `Ocean`.
3. **Run `cargo build` and let the compiler find the rest.** You'll get
   three errors like this one:

   ```
   error[E0004]: non-exhaustive patterns: `ColorPreset::Forest` not covered
       --> src/main.rs:1499:15
   ```

   Each is a `match` on `ColorPreset` that now has a case it doesn't
   handle: `label()` (the name shown in the dropdown), `palette()`
   (which colors it uses) and `default_font()` (most presets have none).
   Add `Forest` to each, copying how `Ocean` is handled. This is one of
   Rust's best features: when you add a new kind of thing, the compiler
   lists every place that has to know about it.
4. **Run `cargo build` again.** It now builds, with one warning:
   ``variant `Forest` is never constructed``. The dropdown shows the
   presets listed in `ALL_COLOR_PRESETS`, just below the `impl
   ColorPreset` block - and yours isn't in it. Add
   `ColorPreset::Forest,` to it. The compiler will then tell you the
   list's declared size is wrong (`expected an array with a size of 5,
   found one with a size of 6`): change `[ColorPreset; 5]` to
   `[ColorPreset; 6]`.
5. **Check your colors are readable.** Run
   `cargo test built_in_presets`. The test
   `built_in_presets_pass_every_readability_check` checks every preset
   in that list for text that's hard to read on its background. If one
   of your colors is too dark or too close to another, it fails and
   says which, for example:

   ```
   Forest: [
       "Female upcoming text is hard to read on the background (contrast 1.0:1 - aim for 3:1 or more). Try a lighter color, or a darker background.",
   ]
   ```

   Adjust that color and run it again.
6. **See it.** Run `cargo run`, open the **Colors** section, and pick
   your preset from the dropdown. The preview uses it straight away.

You didn't need to touch `video.rs`: the video export gets its colors
from the same palette (see "Change CD+G colors, layout, or palette
behavior" in How-To Recipes).

### Further exercises

Roughly increasing difficulty. Each names the real files and functions
involved, but working out the full set of changes is up to you.

6. **(Easy)** Add a test to `formats.rs` for an LRC file with a
   multi-tag chorus line (`[00:10.00][01:20.00]Chorus line`) that *also*
   has LRC2 word-level tags inside it - confirm both resulting lines get
   the same word timing. Hint: `import_lrc_handles_multiple_time_tags_
   per_line` and `import_lrc2_populates_word_overrides` are the two
   existing tests to combine.
7. **(Easy-medium)** Add a "Stretch" `video::BackgroundFit` variant that
   distorts the aspect ratio to exactly fill the frame (no cropping, no
   letterboxing). Hint: touches `BackgroundFit`'s enum/`label()`,
   `fit_filter` (a new `ffmpeg` `-vf` scale string with no
   `force_original_aspect_ratio`), and `load_image_background`'s
   `image`-crate equivalent for the still-image case.
8. **(Medium)** Pick any constant in `lyrics.rs` that *isn't* already
   exposed via `TimingSettings` (e.g. `SUNG_LINGER_SECS`,
   `COUNTDOWN_LEAD_SECS`) and make it configurable the same way
   `seconds_per_word`/`min_sing_duration`/`countdown_gap_threshold` are.
   Hint: `TimingSettings`'s struct/`Default` impl, `project::ProjectFile`'s
   `#[serde(default)]` field, and the Timing panel's sliders in `main.rs`
   are the three places to touch, in that order.
9. **(Medium-hard)** Add a brand new `Singer` variant (e.g. a 7th voice
   category). Hint: this one genuinely fans out everywhere - `lyrics.rs`
   (`Singer` itself, `ALL`, `label`), `export.rs` (`Palette`'s new color
   pair, `singer_colors`), `video.rs` (`VideoPalette`'s matching pair,
   its own `singer_colors`), `project.rs` (`ProjectColors`'s new fields,
   with `#[serde(default)]` for old project files), and `main.rs` (new
   `color_*` fields, color pickers, the M/F/D/S-style keyboard shortcut
   if you want one). Doing this exercise is the fastest way to really
   feel how many places a new "always visible" concept touches in this
   codebase.
10. **(Hard)** Add SHA-256 hash-pinning to a brand new hypothetical
   download site, from scratch, mirroring `model_assets::resolve_model`'s
   real pattern exactly (bundled → cached → download-then-verify →
   delete-on-mismatch). Hint: re-read that function's own doc comment
   first, then write the equivalent for a made-up "download a bundled
   SVG icon pack" feature as a design exercise - you don't need to wire
   it into the real UI, just get the resolve/verify logic itself right
   and unit-tested the way `model_assets.rs`'s own tests do (a tiny local
   HTTP server, not a mocking library).

### Check your answers

These are one way to solve exercises 1-5. Yours may look different and
still be right - if `cargo test`, `cargo fmt` and `cargo clippy` are all
happy, it works.

**1.** In `src/recent.rs`'s `mod tests`:

```rust
#[test]
fn push_front_into_an_empty_list() {
    let mut list: Vec<PathBuf> = Vec::new();
    push_front(&mut list, PathBuf::from("first"));
    assert_eq!(list, vec![PathBuf::from("first")]);
}
```

**2.** In `src/checks.rs`'s `mod tests`:

```rust
#[test]
fn half_second_line_is_not_flagged() {
    let issues = check(&[timed("fine", 1.0, 1.5)], None);
    assert!(issues.is_empty(), "{issues:#?}");
}
```

`&[...]` makes a slice holding one line, which is what `check` takes.

**3.** In `src/lyrics.rs`, after `pub struct KeepSection { ... }`:

```rust
impl KeepSection {
    /// How long this section lasts, in seconds.
    pub fn duration(&self) -> f64 {
        self.end - self.start
    }
}
```

In `normalize_keep_sections`, the two `retain` lines become:

```rust
sections.retain(|k| k.start.is_finite() && k.end.is_finite() && k.duration() > 0.0);
// ...
sections.retain(|k| k.duration() > 0.0);
```

And the test:

```rust
#[test]
fn keep_section_duration_is_end_minus_start() {
    let section = KeepSection {
        start: 10.0,
        end: 12.5,
    };
    assert_eq!(section.duration(), 2.5);
}
```

`&self` means the method borrows the section to read it - it doesn't
change or take it. Comparing `f64`s with `assert_eq!` is safe here
because 12.5 - 10.0 comes out exactly 2.5; for results that might be
very slightly off, tests compare with a small tolerance instead.

**4.** In `src/lyrics.rs`'s `mod tests`:

```rust
#[test]
fn every_word_overridden_uses_only_the_manual_times() {
    let mut lines = vec![LyricLine::new("one two three")];
    lines[0].start = Some(10.0);
    lines[0].word_overrides = vec![Some(10.0), Some(11.2), Some(12.5)];
    let timed = resolve_timing(&lines, Some(20.0));
    let words = word_timings(&timed[0]);
    let times: Vec<f64> = words.iter().map(|w| w.highlight_at).collect();
    assert_eq!(times, vec![10.0, 11.2, 12.5]);
    assert!(words.iter().all(|w| w.is_manual));
}
```

**5.** In `src/export.rs`, next to `sunset()` (your colors will
differ - these pass the readability test):

```rust
/// A green preset - dark forest background, leaf and gold text.
pub fn forest() -> Self {
    Self {
        background: CdgColor::new(0, 2, 1),
        default_unsung: CdgColor::new(8, 11, 8),
        default_highlight: CdgColor::new(15, 13, 3),
        male_unsung: CdgColor::new(8, 11, 8),
        male_highlight: CdgColor::new(15, 13, 3),
        female_unsung: CdgColor::new(10, 12, 7),
        female_highlight: CdgColor::new(6, 15, 6),
        duet_unsung: CdgColor::new(9, 11, 6),
        duet_highlight: CdgColor::new(15, 11, 0),
        preview: CdgColor::new(5, 7, 5),
        title: CdgColor::new(12, 15, 8),
        artist: CdgColor::new(9, 12, 9),
        screaming_unsung: CdgColor::new(13, 10, 8),
        screaming_highlight: CdgColor::new(15, 4, 2),
        backing_unsung: CdgColor::new(7, 10, 10),
        backing_highlight: CdgColor::new(6, 15, 13),
    }
}
```

In `src/main.rs`: `Forest,` added to `enum ColorPreset`; then
`Self::Forest => "Forest",` in `label()`,
`Self::Forest => Palette::forest(),` in `palette()`, and
`| Self::Forest` added to the `None` arm of `default_font()`; then
`ALL_COLOR_PRESETS` becomes `[ColorPreset; 6]` with
`ColorPreset::Forest,` at the end.

## Ideas for Future Improvements

Only items actually grounded in something seen in the real code or its
own comments - not invented wishlist items.

- **Host mode's "Abyssal's shared relay" option is greyed out** -
  `host/phones.rs`'s `SHARED_RELAY` is `None`, so hosts must use their
  own Cloudflare account or their own relay. Running a shared relay is
  an operations question more than a code one (`relay/wrangler.toml`'s
  optional `[[ratelimits]]` block exists for exactly that case).

- **`main.rs::resolved_with_indices` duplicates `lyrics::resolve_timing_
  with_settings`'s sort-and-chain logic** rather than calling it,
  specifically to also track each result's original index into
  `self.lines` (see the `main.rs` chapter's own gotcha). A cleaner long-
  term fix would be giving `lyrics.rs` an index-returning variant of
  `resolve_timing_with_settings` itself, so there's only one real
  implementation of "sort by start, chain to the next start" to keep
  correct.
- **No in-app way to tune the MDX separation model's own parameters**
  (segment size, overlap, denoise) or pick a vocal-removal model other
  than the hardcoded `InstHq3` for the general export checkboxes (see
  `FEATURES.md`'s own "Known limitations") - auto-align already has a
  model picker (`align_vocal_model`); extending that same picker to the
  general "Instrumental audio"/"Vocals audio"/"Remove vocals" checkboxes
  would be a contained, well-scoped change given `vocals::load_separator_
  with_model` already exists and does exactly this for auto-align.
- **AV1 export's `crf=32` "was picked ... but hasn't been tuned against
  a real export yet"** - direct quote from `video.rs`'s own comment on
  `VideoCodec::Av1`'s encode args. A real, currently-open calibration
  task, not a hypothetical one.
- **`.kbp` (KaraokeBuilder Studio) import remains deliberately
  unimplemented** - `formats.rs`'s own module docs and `CONTRIBUTING.md`
  are explicit about why (no confident first-hand grammar knowledge, and
  a guess risks silently wrong timing) and what's needed to add it for
  real (a sample file or spec to verify against).
- **No paid code signing or notarization** (Windows Authenticode, Apple
  Developer ID) - `SECURITY.md`'s own "Release artifact integrity" notes
  this is a cost decision, not an oversight; the `SHA256SUMS.txt`
  published with every release proves a download
  matches what was actually built, but can't prove *who* built it the
  way real signing would.
