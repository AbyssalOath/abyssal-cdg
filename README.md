<p align="center">
  <img src="assets/icons/abyssal-cdg-icon@2x.png" alt="Abyssal CDG Creator icon" width="256">
</p>

<h1 align="center">Abyssal CDG Creator</h1>

<p align="center">
  <a href="https://github.com/AbyssalOath/abyssal-cdg/actions/workflows/ci.yml"><img src="https://github.com/AbyssalOath/abyssal-cdg/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/AbyssalOath/abyssal-cdg/releases/latest"><img src="https://img.shields.io/github/v/release/AbyssalOath/abyssal-cdg" alt="Release"></a>
  <img src="https://img.shields.io/badge/status-beta-yellow" alt="Status: beta">
  <img src="https://img.shields.io/badge/rust-stable-blue" alt="Rust: stable">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="License: AGPL-3.0"></a>
</p>

**Make karaoke, play it, and host the night.** One free app for all three:

- **Make** real karaoke files from a song and its lyrics: a `.cdg` for
  karaoke machines and MP3+G players, an MP4 karaoke video, subtitles, or
  lyric files. No instrumental? Built-in AI vocal removal makes one. No
  lyrics? It can find them online, or write them out from the singing.
  Got a whole folder of songs? It can do them all, hands-off.
- **Play** the karaoke songs you already have with **▶ Just play**: drag
  them in, they play on your TV. No setup.
- **Host** a karaoke night with **Host mode** (beta): your song library,
  the singer rotation, a screen for the TV, and song requests from
  guests' phones.

**Built for karaoke that's actually on time.** Ever sung along to a custom
karaoke video where the words light up too early, too late, not at all, or
a whole line at once? This app is made to get that right: auto-align can do
a first pass, then you can fine-tune every word and syllable - tap it, drag
it, nudge it - until the highlight lands exactly when it's sung. Karaoke
creations you can be proud of.

<table>
  <tr>
    <td width="50%"><a href="assets/screenshots/main-window.png"><img src="assets/screenshots/main-window.png" alt="Abyssal CDG Creator main window"></a><br><sub>The app</sub></td>
    <td width="50%"><img src="assets/screenshots/demo.gif" alt="Exported karaoke video with the word-by-word highlight wipe"><br><sub>The result</sub></td>
  </tr>
</table>

**Free and open source, for Windows, macOS and Linux.** Everything - vocal
removal, video export, auto-alignment - runs on your own computer. No
account, no uploads, nothing extra to install.

## Download

Get the installer for your system from the
**[latest release](https://github.com/AbyssalOath/abyssal-cdg/releases/latest)**:
`.msi`/`.exe` (Windows), `.dmg` (macOS), `.AppImage`/`.deb` (Linux).

The app isn't code-signed, so the first launch shows a warning on Windows
and macOS, and the Linux AppImage needs `chmod +x` first.
**[docs/INSTALLING.md](docs/INSTALLING.md)** has the one-click way past
each, plus how to verify your download.

## What your computer needs

Everything runs on your computer's processor: no graphics card is used,
so a gaming GPU doesn't speed anything up. Making, playing and hosting
karaoke run on almost any computer. The AI parts (vocal removal,
Auto-align, writing out the words, the UltraStar melody and the
📂 Whole folder batch) work on any computer that runs the app. They're
quicker with more processor cores.

| | Needed | Recommended for the AI parts |
|---|---|---|
| System | Windows 10 or 11 (64-bit), macOS (Apple Silicon or Intel), or 64-bit Linux (Ubuntu 22.04 or newer, or similar) | |
| Processor | Any 64-bit processor with 2 or more cores | 8 cores or more (a recent Intel Core i7, AMD Ryzen 7, or any Apple Silicon Mac) |
| Memory | 8 GB | 16 GB |
| Disk space | About 250 MB for the app, plus your songs and exports | Up to about 2.5 GB more for the AI models, which download the first time each is used: Auto-align about 320 MB per language (1.2 GB for Chinese, Japanese or Korean), writing out the words about 870 MB |

How long the AI parts take for one 3-minute song, measured on an 8-core
laptop processor (AMD Ryzen 7 5850U) and on the same computer held to
fewer cores:

| | 8 cores | 4 cores | 2 cores |
|---|---|---|---|
| Vocal removal (also the first step of Auto-align, writing out, the melody and Whole folder) | 2 min | 7 min | 14 min |
| Auto-align (after vocal removal) | 35 s | 2 min | about 4 min* |
| Writing out the words (after vocal removal) | 1 min | 4 min | about 8 min* |

\* Estimated from the 4-core time; the others were measured.

A video export takes a few minutes more, depending on its size. The
AI parts use up to about 3 GB of memory while they run.

**You're responsible for the audio and lyrics you use with this tool** -
see [DISCLAIMER.md](DISCLAIMER.md).

## Your first song in five steps

The **step bar** across the top of the app walks you through these and
always shows what to do next.

1. **Audio** - load the song (mp3, wav, flac, ogg, m4a, aac), or drop it
   on the window.
2. **Lyrics** - paste them (one line per line; a blank line starts a new
   verse) and click **Parse lyrics**, or load an LRC/UltraStar/KOK file.
   Redoing a song you already have as a `.cdg`? **Import timing from
   .cdg…** copies its line and word timing onto your lyrics (beta).
3. **Tap** - press Play, then **Space** the instant each line starts and
   again when it ends - or switch to **Words** and hold Space for each
   word while it's sung, timing every word in one listen. Slow the song
   down or loop a line if it's fast.
4. **Fine-tune** *(optional)* - click words as they're sung, drag bubbles
   on the timeline, or let **🪄 Auto-align** do it from the audio.
5. **Export** - pick your formats, check the pre-export checklist, done.

Press **F1** in the app for every keyboard shortcut, and untick **💡 Tips**
once you know your way around.

## Highlights

**Timing**
- **Find the lyrics online** by artist and title (LRCLIB), often with each
  line's time already, the match closest to your audio's length first.
- **No lyrics anywhere? Write them out from the singing** with the Whisper
  speech model, on your computer, as timed lines to fix.
- **A whole folder, hands-off**: music out, lyrics found (beside the song,
  online or written out), every word timed, exported; then a list of the
  songs to check, and why.
- Tap-along with latency compensation, slow-down (0.5×/0.75×), line and A-B
  looping, and one-tap hand-off for lines sung back to back.
- **Words tap mode**: hold Space for each word (press = start, release =
  end) to time every word and line in a single pass.
- Word-by-word fine-tuning - by clicking, on a waveform timeline (drags
  snap to where sound starts in the audio), or automatically with
  **auto-align** (a speech model run against isolated vocals; best-effort,
  so give it a listen).
- **Syllable timing** for held words: `beau|ti|ful`.
- **Chinese, Japanese and Korean** in the `.cdg`, the video and the
  preview, timed character by character.
- **Copy a chorus's timing** onto its repeats in one go.

**Looks**
- Color presets and per-voice colors (Male/Female/Duet/Screaming/Backing,
  plus your own singer names), with readability warnings for the `.cdg`'s
  16-color palette.
- Overlapping **backing vocals** in their own lane.
- Background image or video, custom fonts, text outline/shadow, an outro
  card, and an optional intro lead-in so songs that start right away
  still get their title card and countdown.
- A live preview that can switch to the **exact** `.cdg` output.

**Exports** (any combination at once, or a batch of saved projects)
- `.cdg` (+ MP3+G `.zip`) for karaoke machines and KJ software, with a
  left-to-right wipe through each word.
- MP4 video in 16:9 or vertical 9:16, 720p to 4K.
- Instrumental and vocals-only audio (built-in AI vocal removal), with
  the option to keep the real voice in spoken parts.
- `.ass` karaoke subtitles, `.srt`, LRC and UltraStar (with the sung
  melody, heard in the song, for singing games).

**Just play**

- ▶ Just play: a simple karaoke player for songs you already have. Drag
  MP3+G zips, `.cdg` files or videos onto it and they play one after
  another on your TV, with key and tempo. No setup.

**Host mode** (beta, off until you turn it on)
- Run a karaoke night: a searchable library of your `.cdg`, MP3+G and
  karaoke video files, and your Abyssal projects and LRC/UltraStar files
  with no export step (network shares and NAS folders too), the singer
  rotation, and a singer screen for the TV that you lay out yourself,
  with your own pictures and slideshows.
- Key and tempo changes for any song, remembered per singer, and "Open in
  the editor" to fix a song's timing mid-show.
- Background music between singers, from music folders or by pausing and
  resuming Spotify, Apple Music or a browser (on a Mac, the Spotify app or Apple
  Music).
- A printable PDF songbook, or a searchable web page for the tables.
- Song requests from guests' phones: they scan a QR code, search or
  browse your songs by artist and get in line, end-to-end encrypted, through a free relay on
  your own Cloudflare account that the app sets up for you. With no
  internet, the app serves phones on its own Wi-Fi instead: still
  encrypted (on a plain `http` page), only phones with the room's link get in, other websites
  can't reach it, and it prefers your home network's address. Guests can
  also ask for songs you don't have yet, kept in a list for you (or sent
  to your own request page), and their phone tells them when you've
  added it; they can keep a list of favorite songs, and add a photo
  for the screen when they're up. Keep your regulars between nights,
  photos and stars included (on your computer only). Everyone who has
  sung is remembered by name, so the next time it comes up as you type,
  with the songs they sang and their keys. A guest whose name is taken
  chooses another on their phone.
- Your own phone as a remote for the show: pause, stop, next singer, the
  volumes, music, the line-up and the sound board, with big buttons. It's paired with a
  code shown only on the laptop and your OK there, and has a key of its
  own.
- An audience screen for a second TV (who's singing, who's next and how
  long until they're up), who's next scrolling along the bottom during
  songs, and a sound board (applause, air horn, drum roll and your own
  sounds, on F1 to F8).
- Settings for each venue you host at; sound settings that work with a
  mixer (music on its own output, mono, bass/middle/treble); recording
  each singer's song (off unless you turn it on).
- Bring in your regulars from OpenKJ or a spreadsheet, and back up or
  export your singers. A "Tip the KJ" code and phone button for your own
  tip page, and a private note of tips by night and venue.

The full walkthrough is in **[FEATURES.md](FEATURES.md)** (Host mode in
**[HOST_MODE.md](HOST_MODE.md)**), and the newest
changes are in **[CHANGELOG.md](CHANGELOG.md)**.

<details>
<summary>More screenshots</summary>

<!-- Two screenshots per row: add a new <tr> for each further pair. -->
<table>
  <tr>
    <td width="50%"><a href="assets/screenshots/export-dialog.png"><img src="assets/screenshots/export-dialog.png" alt="Export dialog"></a><br><sub>Export dialog</sub></td>
    <td width="50%"><a href="assets/screenshots/video-output.png"><img src="assets/screenshots/video-output.png" alt="MP4 video output"></a><br><sub>MP4 video output</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="assets/screenshots/auto-aligning.png"><img src="assets/screenshots/auto-aligning.png" alt="Auto-aligning lyrics to the vocals"></a><br><sub>Auto-aligning</sub></td>
    <td width="50%"><a href="assets/screenshots/exporting.png"><img src="assets/screenshots/exporting.png" alt="Export in progress"></a><br><sub>Exporting</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="assets/screenshots/demo3.webp"><img src="assets/screenshots/demo3.webp" alt="Highlight wipe w/ music video"></a><br><sub>Music video background</sub></td>
    <td width="50%"><a href="assets/screenshots/demo2.gif"><img src="assets/screenshots/demo2.gif" alt="Highlight wipe"></a><br><sub>Highlight wipe on Default preset</sub></td>
  </tr>
</table>

</details>

## Building from source

```bash
cargo build --release
cargo run --release
```

Needs Rust 1.95+ and, on Linux, a few system packages - see
**[docs/BUILDING.md](docs/BUILDING.md)**.

## Documentation

| Read this | For |
|---|---|
| [FEATURES.md](FEATURES.md) | Every feature, how to use it, and known limitations |
| [HOST_MODE.md](HOST_MODE.md) | Running a karaoke night: library, rotation, singer screen, music, songbook (beta) |
| [docs/INSTALLING.md](docs/INSTALLING.md) | Installing, first-launch warnings, verifying downloads |
| [docs/BUILDING.md](docs/BUILDING.md) | Building from source and running the tests |
| [BUILD_TROUBLESHOOTING.md](BUILD_TROUBLESHOOTING.md) | When `cargo build` fails |
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the code is organized and why |
| [docs/LEARN_THE_CODE.md](docs/LEARN_THE_CODE.md) | A code-level walkthrough of every file, and a way to learn Rust from a real app (also in the app's Codex) |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Conventions and how to propose changes |
| [SECURITY.md](SECURITY.md) | Attack surface, how Host mode's phone requests are protected, and reporting a vulnerability |
| [CHANGELOG.md](CHANGELOG.md) | What changed in each version |
| [DISCLAIMER.md](DISCLAIMER.md) | Your responsibility for the content you use |
| [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) | Bundled binaries, models and dependency licenses |

## License

[AGPL-3.0](LICENSE). Bundled third-party components keep their own
licenses - see [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

## Support the project

If Abyssal CDG Creator is useful to you, please consider
[supporting its development on Ko-fi](https://ko-fi.com/abyssaloath).
