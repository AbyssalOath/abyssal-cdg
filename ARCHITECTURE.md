# Architecture

Abyssal CDG Creator is a single-binary desktop app: a GUI shell (`main.rs`) driving a
set of pure-logic modules that turn timed lyrics into a legacy `.cdg` file, a modern
`.mp4` video, and/or a portable `.lrc`/UltraStar `.txt` lyrics file. This doc describes
how the pieces fit together; see [FEATURES.md](FEATURES.md) for what the app
actually does from a user's perspective, or the README for a quick overview.

## Module map

```
main.rs      GUI (eframe/egui): loads audio, owns app state, wires buttons/shortcuts
             to the modules below, and hosts the live preview and the fine-tuning
             timeline widget. Also owns the undo/redo history (a per-frame diff of
             the undoable subset of app state - see "Undo/redo" below) and the
             drag-and-drop/recent-files/crash-recovery glue. The export
             pipeline itself is a free function, `run_export(ExportInputs,
             ExportOptions, ...)`, so a song can be exported from the open
             project or straight from a saved file (`run_batch_export`). Pure,
             tested helpers for the UI live here too: the step bar
             (`workflow_status`), status classification (`classify_status`),
             color readability (`color_warnings`), row status dots
             (`line_statuses`).
prefs.rs     Per-machine preferences (`preferences.json` next to the autosave):
             tap latency, the Tips toggle, the last export folder, UI size,
             Lines/Words tap mode, timeline onset snapping - things that
             follow the person, not the song.
checks.rs    The export dialog's pre-export checklist: pure checks over the lyric
             data (lines too long for a `.cdg` row, characters the `.cdg` font
             can't draw, double-tapped lines, crowded words, estimated word
             timing, lines past the song's end) returning warnings/notes with
             optional one-click fixes.
audio.rs     Audio decode/playback (rodio + symphonia) and the wall-clock
             play/pause/resume/seek state machine used for tap-to-time - which
             advances at the playback speed (0.5x/0.75x/1x), so taps always
             record real song time. `open_decoder` is the one place audio
             files are decoded (playback, waveform, auto-align, vocal
             removal): symphonia reading the file directly, because rodio
             0.19's own decoder crashes on `.m4a`/MP4 files.
waveform.rs  Decodes the loaded audio into coarse min/max peak buckets (background
             thread), drawn behind the timeline's bubbles as a visual aid for
             lining up a bubble against an actual vocal onset. The same decode
             pass runs `OnsetDetector` (band-limited spectral flux, 10 ms hop)
             to find onsets, which timeline drags snap a bubble's start to.
lyrics.rs    The data model: LyricLine (raw, user-entered - start, optional explicit
             end, per-word start/end overrides) and TimedLine (resolved
             start/end/sing_end window). Word-highlight timing, countdown-window
             math, timecode format/parse, and start/end overlap validation all live
             here, shared by every renderer and by main.rs's tap/timeline/manual-entry
             code paths - including Words tap mode's press/release logic
             (`WordCursor`, `word_tap_down`/`word_tap_up`). Also strips Genius-style `[Verse 1]`/`[Chorus]` section
             markers when parsing pasted lyrics. A line flagged `is_backing`
             (a second vocalist singing different lyrics over the lead) stays an
             ordinary entry in the line list - so re-parsing handles it like any
             other line - but is left out of the sequential, non-overlapping main
             track (resolve_timing_indexed) and resolved separately into the
             *backing track* (resolve_backing_track), where each line's window is
             independent and may overlap any main line. backing_display_windows
             decides when each backing line holds the single on-screen backing
             lane, shared by all three renderers. Per-"word" timing is really per
             *timing unit*: `timing_units` splits words further at the syllable
             mark (`beau|ti|ful`), `normalize_text` is the displayed text with the
             marks removed, and `word_char_spans` maps units into it. Also home to
             the timing edits that must stay all-or-nothing and overlap-checked:
             live taps (`apply_tap_start`/`apply_tap_end`), `shift_lines`,
             `split_line`, `copy_timing` and `copy_fine_tuning` (chorus copy) and `find_repeat`.
formats.rs   Import *and* export for LRC, UltraStar, and KOK lyric files, plus
             format auto-detection, and export-only `.srt` and karaoke `.ass`
             (`\kf` word wipes) subtitles. Import produces LyricLine values, same as
             manual paste + tap; export is the direct inverse, consuming the same
             `&[TimedLine]` the CDG/video renderers do.
project.rs   Save/load for `.abyzl` project files (JSON, via serde) - everything
             needed to resume a session (lyrics, timing, colors, audio path, video
             resolution). Also owns the crash-recovery autosave slot (a fixed
             filename in the OS's per-user data directory, via `eframe::storage_dir`).
ui_fonts.rs  The fonts of the app's own windows: egui's, then Noto Sans CJK for
             Chinese, Japanese and Korean, the preview's lyrics included.
font_fallback.rs  A lyric font with Noto Sans CJK behind it, as one ab_glyph font,
             for the video and the smooth .cdg text: CJK glyphs scaled to the
             lyric font's capitals and numbered as they're first used.
update.rs    The optional "a new version is out" notice: asks GitHub once a day if
             the user said yes, compares versions, builds the links itself.
lyrics_find.rs  🔎 Find the lyrics: searches LRCLIB by artist and title (only on
             Search), ranks by how close the length is to the audio, and hands
             the words (or LRC with times) to the editor.
whisper.rs   OpenAI's Whisper speech model through ONNX Runtime: the log-mel
             features, the token decoding, and long audio window by window
             with OpenAI's timestamp rules and repeat/silence guards.
write_out.rs 📝 Write out the words: separates the vocals, runs Whisper,
             starts each line where the voice comes in, hands LRC to the
             editor. The model's files, pinned and hashed.
hands_off.rs 📂 Whole folder: a background thread that does each song in a
             folder (vocals, lyrics from a file / LRCLIB / Whisper, whole-song
             alignment for lyrics without times, Auto-align, project, export)
             and keeps a list of what to check. Reuses main.rs's export and
             align helpers; the window reports and opens projects.
recent.rs    A small persisted "recently opened" list (separate for projects and
             audio), stored next to the autosave slot.
onboarding.rs  A tiny persisted "already shown" flag for one-time prompts -
             currently just the first-launch legal disclaimer (main.rs's
             `draw_disclaimer_modal`). Same small-JSON-file pattern as recent.rs;
             a missing or corrupt file just shows the disclaimer again.
codex.rs     The in-app documentation browser ("Codex", main.rs's `draw_codex`):
             renders this project's own root-level docs and the Learn the Code
             chapters, embedded into the binary with `include_str!` - so the
             in-app copy can't drift from the files, and there's no runtime
             path to resolve.
cdg.rs       Low-level CD+Graphics packet encoder - the 24-byte packet format, tile
             blocks, CLUT loads, and timing-by-packet-position. No knowledge of
             lyrics; just a byte-stream writer - but it keeps a shadow of what
             every tile shows and skips writes that wouldn't change anything,
             since every packet costs 1/300s of stream time.
cdg_decode.rs  A CD+G *decoder* with 5-second checkpoints, for the live preview's
             ".cdg (exact)" mode - it plays back the very bytes export.rs writes -
             and for Host mode's playback of third-party discs, so it also
             handles what this app never writes: scroll preset/copy with fine
             offsets, the transparent color, a solid border, and garbage packets.
cdg_import.rs  Reads line and word timing back out of an existing `.cdg` file
             (e.g. to redo a censored release uncensored without re-tapping it).
             A `.cdg` holds no text or timestamps, so `extract_timing` follows
             the highlight wipe instead - when each text pixel changes from the
             unsung to the sung color - groups those into lines and words, and
             `apply_timing` matches them to the user's own lyrics by word count.
             No OCR.
font.rs      Renders characters into CDG's 6x12 tile format (and 2x/3x/... scaled
             variants) from the `font8x8` bitmap font, narrowing its glyphs to
             5 pixels so a blank column separates letters, and falling back (Latin-1 set, hand-drawn
             glyphs, plain stand-ins for curly quotes/dashes/accents) for
             characters the basic set lacks.
cdg_text.rs  The `.cdg`'s optional smooth font (`CdgFont`): rasterizes a line with
             ab_glyph into 1-bit 6x12 tiles (the palette has no spare colors),
             as big as its band allows, words never sharing a tile column (the
             wipe's step). Used for 2-row bands; 1-row rows keep font.rs unless
             it can't draw their letters.
fonts.rs     System font listing and loading (via `font-kit`) for the optional
             custom lyric font. Applies to the video export (video.rs) and the
             live preview only - the `.cdg` uses font.rs's pixel font or one of
             cdg_text.rs's few bundled fonts checked to stay readable that small.
zipfile.rs   A minimal PKZIP writer (on flate2/crc32fast) for the MP3+G `.zip`
             export.
export.rs    The ".cdg renderer": lays out lines/words/countdown dots on the CDG
             canvas using cdg.rs + font.rs, driven by lyrics.rs's timing. Also owns
             the "paired audio" helper (copying the loaded audio next to a
             `.cdg`/`.lrc`/UltraStar file under a matching base filename) and
             the outro card's timing (`outro_window`), shared by every renderer. The
             backing track draws on its own row (BACKING_ROW) from a pre-computed,
             time-sorted schedule (BackingLane) that every forward step of the main
             loop flushes first, since CdgWriter::advance_to is
             monotonic-only-forward and backing lines start/end independently of
             the main lines. Each word wipes left to right one tile column at a
             time across its sung window (`unit_wipe_columns`) - half a letter
             per step at 2x - rather than changing color all at once.
             `CdgLayout` picks classic (current line + preview) or a 3/4-line
             page (`PageGeometry` slots, rolling refill as lines finish, new
             page after each countdown break); slot refills ride the
             BackingLane as low-priority `background` tile writes, sent in
             place of filler packets so they never delay a wipe.
             `wrap_for_cdg` first splits main lines over 48 chars at their
             middle word into consecutive lines pinned to the original's
             per-unit timing (countdown suppressed between the pieces).
video.rs     The "video renderer": an independent RGB24 frame renderer (via
             `ab_glyph` for anti-aliased text) piped into an `ffmpeg` subprocess
             (this project's own bundled LGPL build, not a system install - see
             ffmpeg_path.rs), driven by the *same* lyrics.rs timing as export.rs.
             The backing track draws in its own fixed lane near the bottom of the
             frame (BACKING_LANE_Y), smaller, with its own wipe - the live preview
             mirrors it. `VideoStyle` (16:9 or 9:16, lyric size, outline/shadow,
             audio fade) is saved per project; sizes scale from the frame's short
             side so both shapes read the same. A background video shorter than
             the song is decoded again from where its fade-in ends
             (`measure_fade_in`), so its repeats don't go dark.
readability.rs  Would a lyric color be hard to read over the background video?
             Samples the video once a second (`sample_background_video`) and
             checks contrast over the lyric and backing rows while each is on.
cancel.rs    Export cancel: the flag passed down through export, video and
             vocal separation, and the `Cancelled` error each step returns.
ffmpeg_path.rs  Locates the bundled ffmpeg binary and the openh264 shared
             library its H.264 encoder needs (two different sourcing stories -
             see the "Bundled binaries and models" section below), the same
             bundled-resource-or-cache pattern model_assets.rs/onnxrt.rs use.
timeline.rs  Pure time<->pixel mapping, zoom/drag bounds, and drag-mode
             classification for the fine-tuning timeline (plus onset snapping,
             `DragSession::resolve_snapped`) - no egui dependency, so
             it's unit-tested directly; main.rs owns the actual widget/painting/
             interaction glue built on top of it.
vocals.rs    Runs an MDX-Net separation model natively (via `ort`/ONNX Runtime -
             see mdx.rs/stft.rs) to produce instrumental and vocals stems from
             the loaded audio. `load_separator` (the "Instrumental audio"/
             "Vocals audio" export checkboxes and the video export's "Remove
             vocals" checkbox) always uses `MdxModel::InstHq3`; auto-align's own
             internal vocal isolation (`separate_vocals_to_temp_wav`, called
             from main.rs's `start_word_alignment`) takes an explicit
             `MdxModel` instead, selectable via its own "Vocal model" dropdown
             - see mdx.rs's `MdxModel` docs for why this is a real trade-off,
             not a strict upgrade, and why it's scoped to auto-align only.
             Nothing to install separately - `MdxModel::InstHq3`'s model ships
             bundled with the app; other models download on first use (see
             model_assets.rs). Also owns "keep original vocals": `KeepRanges`
             (pads, sorts and merges the kept sections) and `mix_keep_ranges`
             (the instrumental with the vocals faded back in over them).
mdx.rs       The MDX-Net separation algorithm itself: chunked overlap-add,
             STFT->model->ISTFT per chunk, the derived-stem-by-subtraction
             formula - a bit-faithful port of `audio-separator`'s reference
             implementation, not a from-scratch reimplementation of "an"
             MDX-Net. `MdxModel` holds each selectable model's own verified
             parameters (dim_f/n_fft/segment_size/compensate, sourced the same
             way as the rest - see this file's own module docs) and which stem
             it outputs directly vs. derives by subtraction - `InstHq3`
             outputs Instrumental directly; `KimVocal2` outputs Vocals
             directly instead, flipping which array `separate()` assigns
             which way.
melody.rs    The sung melody for UltraStar files: YIN pitch tracking of the
             separated vocals every 10 ms (only inside lines), stray
             readings dropped or moved by an octave, the song's tuning
             measured; then each timing unit's notes (its median pitch, or
             several where the voice moves and stays), octave slips fixed
             against neighbouring notes, quiet units given a neighbour's
             note, nearly pitchless lines made freestyle.
stft.rs      Short-time Fourier transform matching PyTorch's `torch.stft`/
             `torch.istft` conventions exactly (reflect-padding, windowed
             overlap-add with NOLA normalization) - mdx.rs's building block.
model_assets.rs  Locates a bundled ONNX model file next to the installed app
             (falling back to a per-user cache directory, downloading into it if
             needed - a dev-build convenience for the separation model, but
             auto-align's language models always use this path, bundled release
             or not - see align.rs).
onnxrt.rs    Locates and loads the ONNX Runtime shared library itself (not a
             model file) that both vocals.rs/mdx.rs and align.rs/ctc.rs need,
             via `ort`'s `load-dynamic` feature - the same bundled-or-cached
             resolution model_assets.rs uses for model files, generalized to a
             library instead. Exists specifically because ONNX Runtime doesn't
             publish a prebuilt binary for macOS x86_64 at all (see the release
             workflow) - every platform goes through this one runtime-loading
             path rather than 3 platforms doing build-time linking
             (`download-binaries`) and macOS x86_64 alone doing something
             different.
align.rs     Runs a wav2vec2-CTC speech model natively (via `ort`, same as
             vocals.rs) once per already-timed line, restricted to that line's own
             tapped window, to fill in real word-level timing via forced alignment
             - "✨ Auto-align words". main.rs's `start_word_alignment` isolates
             vocals first (`vocals::separate_vocals_to_temp_wav`) and aligns
             against that stem instead of the full mix - the CTC model tracks
             singing more reliably without instrumentation underneath it - falling
             back to the original mixed audio if separation itself fails, rather
             than failing the whole run over what's an accuracy improvement, not a
             hard requirement. The model isn't bundled (each language is ~1.2GB) -
             downloaded/cached via model_assets.rs on first use instead.
ctc.rs       The CTC forced-alignment trellis algorithm and vocab/tokenization
             logic behind align.rs - kept separate so it's unit-tested with
             synthetic emission matrices, no ONNX model needed.
host/        Host mode (beta) - running a karaoke night. Behind the `host`
             Cargo feature (on by default; `--no-default-features` builds the
             editor alone) and opt-in at runtime: nothing in it runs, no thread
             or file watch, until the user turns it on. User guide: HOST_MODE.md.
  mod.rs       `HostState`: the on/off prompt, the Host screen, the windows.
  library.rs   Walks a folder into songs (video, `.cdg` + audio, MP3+G zip, or
               else an `.abyzl` project or `.lrc`/UltraStar + audio) and skipped
               entries; per-directory mtimes for quick rescans.
  naming.rs    File name -> artist / title / disc ID (pure; big table of tests).
  worker.rs    The library thread: scans, `notify` file watching (set up on its
               own thread - it walks the whole tree), periodic quick rescans,
               an hourly deep rescan; publishes an `Arc<LibraryIndex>`, with
               duplicates marked (`mark_copies`: the copy guests see).
  cache.rs     The remembered library (`host-library-cache.json`), so a big or
               network library shows at once and only changed folders are read.
  netfs.rs     Is this folder on a network share? (mountinfo / mount / UNC).
  store.rs     Stable song numbers and hand-fixed names (`host-library.json`).
  search.rs    Normalized search keys and query matching.
  ui.rs        The library view and Host settings' folder list.
  to_editor.rs "Open in the editor": a song's project (same name beside it, or
               a recent one with the same artist/title), or its `.cdg` + audio.
  rotation.rs  The singer rotation (pure): five styles, turns, away, history,
               duets (a partner on someone else's entry).
  showfile.rs  Saves tonight's show (`show.json`) after every change.
  loudness.rs  Even volumes: measures each song and background track as it
               loads (BS.1770), and keeps what the host set for single songs, by song number.
  limiter.rs   Eases down the peaks of a song turned up past them, as it
               plays.
  sound.rs     Mono and the songs' bass/middle/treble (three biquads), as a
               wrapper every sound the player plays goes through, reading
               shared settings so changes are heard at once.
  loud_report.rs The loudness report: measures many songs in the
               background and sums up what leveling does to them.
  player.rs    Plays a song: CD+G via cdg_decode.rs (zips via zipread.rs) or
               video through the bundled ffmpeg, audio through rodio; key and
               tempo changes swapped in mid-song. A stopped song's sound
               fades on its own (`Fading`), and the next one waits for it.
               Projects and lyrics files
               are rendered to CD+G by `render_for_host` in main.rs (the same
               steps as an export's CD+G, lead-in included).
  reactions.rs Cheers from phones: floating up the sides of the singer screen
               (clear of the lyrics and QR codes), and the crowd's card.
  shortcuts.rs Keyboard shortcuts for running the show (night.rs acts on them).
  tap_test.rs  The tap-along test that measures the screen delay (how late
               Bluetooth speakers play): its clicks and the sums.
  keyshift.rs  Key change and tempo: a phase vocoder (identity phase locking)
               plus a windowed-sinc resampler, over the song's whole audio on
               a background thread. Remembered per singer and song in rotation.rs.
  display.rs   The singer screen window (lyrics, "Up next", countdown) and the
               QR code cards in their corner (size, brightness).
  celebrate.rs Birthdays and first-timers: the ribbon and confetti on their
               "Up next" screen.
  wheel.rs     Pick someone at random: the spin (winner decided first, then
               eased onto it), the wheel or the reel, and the tick sound made
               to match it.
  pick_ui.rs   The Pick window and its top-bar button; the second spin, for a
               song (chosen in night.rs), and adding it to their queue.
  night.rs     The operator's controls tying rotation, player and display
               together: auto-advance and the hold, the singer screen's
               settings (fullscreen, remembered position); background-music
               fades; matching song requests to new songs.
  look.rs      The host's own singer screen: picture, title and scrolling line
               while nobody's up, labels during songs, the margin, and their
               settings tab. Also the line of who's coming up during songs
               (`ticker`, drawn in `display::ticker_band`, the song fitted
               above it).
  collage.rs   The host's own pictures on the singer screen: our copies of
               them, where each goes (shares of the screen), and moving and
               sizing them on the settings' preview.
  slides.rs    Draws a picture spot: one picture, or a slideshow's fades, timed
               by the clock so the TV and the previews agree.
  layout.rs    Where the title, sign-up line and music line go: how far each
               is from its usual place, laid out for the screen and the
               preview alike.
  screen_window.rs The singer screen as a window of its own (an egui deferred
               viewport that draws itself, so it keeps playing when the main
               window is covered), sharing its state with night.rs; CD+G
               upscaling. `Chrome`: what any of our screen windows has
               (fullscreen, double-click, keys, where it is).
  tips.rs      The host's note of tips (host-tips.json): amounts in
               cents, by night (from 6 am) and venue. tips_ui.rs: its
               window. The tip link itself is PhonePrefs.tip_link: a QR
               card in Night::owned_codes, and ToPhone::Rotation's
               tip_link/tip_label for the phones' button.
  recorder.rs  Recording performances: the sound input (cpal, through
               rodio) stays open while recording is on; a writer thread
               writes a WAV per song (header flushed every 5 s), then an
               MP3 through the app's ffmpeg. Night::record_tick follows
               the song (Current::started is the take's key).
               recording_ui.rs: its settings tab and transport part.
  soundboard.rs The sound board: pads and their settings (HostSettings,
               not per venue), the built-in sounds made from sines and
               noise (nothing to license), the host's own sounds copied to
               host-sounds/. soundboard_ui.rs: its window. Played by
               Player::pad_play (any number at once, over everything).
  audience.rs  The audience screen: its own settings (in each venue's
               ScreenPrefs), layout and drawing, its window (a deferred
               viewport like the singer screen's) and the night's handle on
               it. audience_ui.rs: its settings tab.
  music.rs     Background music from folders (shuffle, fade, own thread).
  mediactl.rs  Background music from the user's own app: pause/resume/volume
               through MPRIS + PulseAudio/PipeWire (Linux), SMTC + WASAPI
               (Windows), or AppleScript for Spotify/Music (macOS).
  songbook.rs  The songbook window, PDF and HTML output.
  pdf.rs       A small PDF writer (embedded DejaVu, Type0/Identity-H, flate;
               the characters used from Noto Sans CJK, cut out by `subsetter`).
  zipread.rs   A minimal zip reader for MP3+G zips.
  settings.rs  `host.json`, and "Turn off and remove Host data". Venues: the
               settings in use are `player`/`music`/`screen`/`phones`, and
               `venues[venue]` keeps a copy (`keep_venue` on every save);
               switching copies the other way. Pictures any venue shows
               are kept, the rest tidied away (`look::tidy`, `collage::tidy`).
  venues_ui.rs The venue bar at the top of Host settings.
  Phone requests (guests' phones -> a relay on the internet -> the desktop;
  the relay and the phone page are in `relay/`, see relay/README.md):
  protocol.rs  The versioned messages: the relay's envelope and the encrypted
               app protocol inside it; name and text cleanup, and checking the
               host's own request page address.
  e2e.rs       Room secret/key, room ID (hash of the secret), AES-256-GCM
               sealing with room + direction as associated data.
  relay.rs     `RelayLink`: the WebSocket to the relay on its own thread
               (tungstenite + rustls), reconnect with backoff, status;
               `test_relay` for "Test connection".
  local.rs     Local-only mode: `LocalServer` is the relay, on the local
               network (the phone page plus phones' WebSockets, one thread
               per connection; the page seals with `gcm.js`, as it has no
               Web Crypto there); this computer's addresses and
               the Wi-Fi QR code's text.
  phones.rs    `RoomLogic` (pure: guests, approval, rate limits, requests ->
               rotation changes, duet invitations and their answers, the song list for phones) and `Phones`
               (the open room over a relay or the local server,
               `host-phones.json`, switching to local mode and back).
  remote.rs    The KJ's phone as a remote (pure): one-time pairing key, the
               KJ's OK, the remote's own key, a challenge per connection and
               rising numbers against copied messages.
  remote_ui.rs Its line in the Phones window, the remote code's window and
               the "Allow it?" question.
  just_play.rs ▶ Just play: the simple player (no Host mode needed). Which
               song a dropped file belongs to (`song_for`, `songs_from`),
               the playlist (`Playlist`, pure), and its screen, with its own
               `Player` and singer screen window; `just-play.json`.
  opened.rs    Files the system opens while the app runs: the second copy's
               hand-off to the first (lock file, 127.0.0.1 port, password),
               and on a Mac `application:openURLs:` added to winit's app
               delegate. One queue the app empties every frame.
  file_types.rs Double-click to play: linking `.cdg` (and Open with for zips
               and videos) to the app, for this user, only when asked;
               Windows `reg.exe` commands and Linux files (pure, tested).
  names.rs     Names for guests whose name is taken: ideas, "(new phone)",
               and numbers for phone pages from before 0.5.3 (pure).
  phones_ui.rs The Phones window, its top-bar button and Host settings' Phones
               tab (relay choice, Cloudflare setup, local-only mode, the
               Wi-Fi code).
  cloudflare.rs One-click relay on the host's own Cloudflare account: uploads
               `relay/` (built in with include_str!) through the API; token in
               the OS password store (`keyring`).
  qr.rs        The join QR code as an egui image.
  asks.rs      Songs guests asked for that aren't in the library
               (`host-requests.json`), matching them to songs added later,
               and their CSV export.
  asks_ui.rs   The Song requests window and its top-bar button.
  recap.rs     The night's recap, worked out from the show's history, and the
               recaps of past nights (`host-nights/`).
  recap_ui.rs  The Recap window, and its picture as a PNG (egui's own drawing,
               filled in off screen).
  popular.rs   How often each song was sung, over all nights (counted from
               the recaps; nothing of its own is saved).
  people.rs    Singers remembered between nights (`host-people.json`), and
               which known names fit what's typed.
  people_ui.rs The singer's name box with those names under it, and the
               Known singers window (with bringing in and exporting).
  bring_in.rs  Singers from elsewhere: OpenKJ's regular-singer export
               (JSON; the older XML), a CSV, or our backup (people +
               kept recaps) read into Persons for People::bring_in; and
               the backup, CSV and OpenKJ files written.
  photos.rs    Guests' photos (checked and re-encoded with size limits,
               saved in `host-photos/`) and regulars (`host-regulars.json`),
               kept when the host closes a room.
```

## Data flow

1. The user pastes lyrics or loads a file (`formats.rs` auto-detects LRC/UltraStar/KOK
   vs. plain text) -> a `Vec<LyricLine>`. Each line has raw text, an optional `start`
   time, an optional explicit `sing_end_override`, a `Singer`, and per-word
   `word_overrides`/`word_end_overrides` (start and end, independently).
2. The user can fill in `start`/`sing_end_override` three ways, all converging on the
   same fields so they stay interchangeable: tapping along with playback (`main.rs`
   fills them in from `AudioPlayer::position()`, alternating start then end per line -
   see `TapPhase` - or, in Words tap mode, from one held key per word: press = word
   start, release = word end, with the line's start/end taken from its first/last
   word), dragging a bubble/edge on the fine-tuning timeline (`timeline.rs`'s
   drag math resolves to a `(start, end)` pair main.rs writes back), or typing a
   `MM:SS.CC` timecode directly into the timing table. All three routes validate
   through `lyrics::check_start_change`/`check_end_change` first (a start/end can't
   cross a neighboring line's *explicitly set* time), and the timeline's own drag
   bounds separately prevent an in-progress drag from producing an invalid value at
   all rather than rejecting it after the fact. Correcting a value this way also
   triggers `KaraokeApp::audition_seek`, rewinding playback a couple seconds before
   the edited point for immediate audible feedback.

   `word_overrides`/`word_end_overrides` (the *word*-level equivalent) fill in
   similarly - Words tap mode, clicking a word in the fine-tune panel, dragging a
   word bubble on the timeline (optionally snapped to an audio onset), or
   `align.rs`'s forced alignment, which sets every word in an
   already-timed line at once from real audio analysis instead of one click/drag per
   word. All of these write the exact same two fields, so which route produced a
   given word's timing is not itself tracked anywhere.
3. At export/preview time, `lyrics::resolve_timing` turns `Vec<LyricLine>` into
   `Vec<TimedLine>`: it sorts by `start`, chains each line's `end` to the next line's
   `start` (or to the audio's total duration for the last line), and derives each
   line's `sing_end` from `sing_end_override` if set, else an estimate from word count.
4. `lyrics::word_timings` spreads word-highlight times across `[start, sing_end)`,
   proportional to character count, unless a word has a manual start/end override -
   an override can open a gap (the wipe holds at that word until the next one starts)
   but never a hard wall against overlapping the *next* word's territory, since
   `current_line_wipe_fraction` always hands off at the next word's own start
   regardless of what an earlier word's end says.
5. `export::render_cdg` and `video::render_video` both consume the same
   `&[TimedLine]` and the same `word_timings`/`countdown_window`/`blank_sung_lines`/
   `hide_upcoming_lines` helpers, so a `.cdg` export and an `.mp4` export of the same
   song always agree on *when* things happen - they only differ in *how* they're drawn
   (CDG's fixed 300x216 tile canvas vs. an arbitrary-resolution RGB frame buffer).
6. `main.rs`'s live preview is a *third* consumer of the same `TimedLine`/`word_timings`/
   `countdown_window` data (using `video.rs`'s multi-line block grouping, not the CDG
   layout - see FEATURES.md's "Live preview vs. the exported file" section). The
   fine-tuning timeline is a *fourth* consumer, plus a *producer*: it reads the
   resolved timing to position bubbles, and writes back into the same `LyricLine`
   fields when a bubble is dragged - see `TimelineDrag`/`DragSession` in `main.rs`/
   `timeline.rs`.

Because steps 3-4 (the timing math) are shared by all three renderers, a fix or a change
to "how long is a countdown gap" or "how are word times estimated" only needs to happen
in `lyrics.rs` once. `lyrics::countdown_window_between` is a concrete example: it's the
one function that decides whether a "get ready" gap (either between two lines, or
between the title card and the first line) is long enough to show the countdown, and
`export.rs`, `video.rs`, and the live preview all call it rather than each
re-implementing the threshold check.

## Project files, autosave, and undo/redo

`project::ProjectFile` is a serde-serializable snapshot of everything needed to
resume a session: `lyrics_raw`, `lines: Vec<LyricLine>`, `title`/`artist`, colors
(as plain `RgbColor`, not `egui::Color32` - `project.rs` doesn't depend on egui),
video resolution, and the loaded audio's path. `KaraokeApp::to_project_file`/
`apply_project_file` are the only two places that convert between this and live
app state, so "Save Project", "Load Project…", crash recovery, and the periodic
autosave all funnel through the same two functions rather than each having their
own serialization logic. The crash-recovery autosave (`project::write_autosave`/
`read_autosave`/`clear_autosave`) reuses the exact same `ProjectFile`, written to a
fixed filename in the OS's per-user data directory (`eframe::storage_dir`) instead
of a user-chosen path - `main.rs` compares the live state against
`last_saved_snapshot` (`has_unsaved_changes`) to decide whether that autosave
should survive a clean exit.

Undo/redo (`KaraokeApp::undo_stack`/`redo_stack`, both `VecDeque<UndoSnapshot>`)
takes a different approach from typical command-pattern undo: rather than every
tap/drag/nudge/parse call site explicitly pushing an undo step, `track_undo_history`
runs once per frame (at the end of `ui()`, eframe's per-frame `App` method) and diffs the current
`UndoSnapshot` (lyrics text, lines, title, artist - a narrower subset than
`ProjectFile`, deliberately excluding colors/resolution) against what was
observed last frame. A continuous gesture (a timeline drag, or any focused text
field, or a line partway through Words tap mode) is tracked via a `gesture_active` flag so a whole drag or typing session
collapses into one undo step instead of one per frame/keystroke, only finalized
once the gesture ends. This means no individual mutation site in `main.rs` needs
to know undo/redo exists at all - a new way to edit `self.lines` gets undo support
for free, as long as it doesn't need special coalescing behavior of its own.
`apply_project_file` clears both stacks, since undoing into a *different* loaded
project's content would be nonsensical.

## The two export pipelines

- **`.cdg`** (`export.rs` + `cdg.rs` + `font.rs`) is a byte-stream builder: it writes
  packets in order, and *time* is represented purely by *how many packets* precede a
  given instruction (300 packets/sec, no separate timestamp field exists in the
  format). `CdgWriter::advance_to`/`pad_until` are the only ways time moves forward in
  this model - they never go backwards, so draw calls can be issued slightly out of
  strict chronological order without corrupting the stream, as long as each call's
  target time is monotonically non-decreasing overall.
  Because drawing itself takes stream time (one tile per packet), each line change is
  planned first - `band_writes` diffs the new line against what's on screen - and
  started `writes / 300` seconds *before* the line's start, so it's fully drawn on
  time; the live preview's ".cdg (exact)" mode decodes this same stream
  (`cdg_decode.rs`) rather than approximating it.
- **`.mp4`** (`video.rs`) is a frame-by-frame renderer: for each output frame, it asks
  "what does the screen look like at time `t`?" and renders that from scratch into an
  RGB24 buffer, which it pipes to an `ffmpeg` subprocess over stdin (muxed with the
  loaded audio file, since CDG/raw video have no audio track of their own). This model
  has no "advance" step; each frame is independent, computed straight from `t` and the
  `TimedLine` list.

Subtitles (`.ass`/`.srt`) and LRC/UltraStar (`formats.rs`) are text exporters over the
same `TimedLine`s. All of them run from one function, `main.rs`'s `run_export`, on a
background thread - for the open project, or for each file in a batch export.

Every vocals-removed output (instrumental, MP3+G zip, video "Remove vocals") shares one
separation pass and then one "keep original vocals" mix: `lyrics::keep_vocal_sections`
gathers the flagged lines' `[start, sing_end)` (`LyricLine::keep_vocals`) and the
project's free-form `KeepSection`s, from the *already lead-in-shifted* inputs, and
`vocals::mix_keep_ranges` adds the vocals stem back over them. With `MdxModel::InstHq3`
the vocals stem is mix minus instrumental, so a kept section is the original mix
exactly. The "Vocals audio" export stays the raw stem.

These are fundamentally different rendering strategies (packet-position-based vs.
frame-based), which is why they're separate modules rather than one renderer with two
output formats - but both are *fed* by the same timing data, per the section above.

## Threading

The GUI runs on the main thread (`eframe`'s event loop). Every long-running
operation follows the same shape: a background thread reports progress through an
`Arc<AtomicU32>` (0..=1000, tenths of a percent) and its final result through an
`Arc<Mutex<Option<T>>>`, both polled from `ui()` each frame by a `poll_*`
method that applies the result to `self` once it's ready and returns `true` while
still in progress (so the caller knows to keep calling `ctx.request_repaint()`).

- **Combined export** (`KaraokeApp::start_combined_export` /
  `CombinedExportHandle` / `poll_combined_export`) is *one* background thread
  covering any mix of `.cdg`, `.lrc`, UltraStar `.txt`, `.mp4`, and instrumental
  audio - not one thread per output. It reports a single overall progress
  fraction across equal-weighted phases (one per selected output), collecting a
  `Vec<ExportOutcome>` so each output succeeds or fails independently (one output
  failing doesn't stop the others). When "Remove vocals" is checked for a video
  export, separation runs *inside* this same thread first (into a throwaway temp
  WAV) before `video::render_video` is called with that file instead of the
  original audio; if both instrumental export and "Remove vocals" are requested
  together, separation runs once and both outputs reuse it
  (`shared_instrumental`). Audio pairing (copying the loaded audio next to
  whichever of `.cdg`/`.lrc`/UltraStar actually got written) also happens inside
  this thread, once, regardless of how many of those three were selected
  together.
- **Waveform extraction** (`start_waveform_job` / `WaveformJob` /
  `poll_waveform_job`) decodes the loaded audio into peaks on its own background
  thread whenever a new file is loaded (manually, via drag-and-drop, or via
  project load/recovery), finding onsets for timeline snapping in the same pass.
- **Auto-align** (`start_word_alignment` / `AlignJob` / `poll_align_job`) runs
  entirely on a single background thread, in two phases against one shared
  progress value (0-500 = separation, 500-1000 = alignment): first isolates
  vocals into a temp WAV (`vocals::separate_vocals_to_temp_wav`, falling back to
  the original audio if that fails), then loads one `align::Aligner` against
  whichever audio was chosen (decodes it and loads the selected language's model
  once) and calls `align_line` per already-timed multi-word line, sequentially,
  updating progress after each line, before deleting the temp file. A
  whole-job-level failure (model failed to load/download) short-circuits before
  attempting any line; a per-line failure doesn't stop the rest.

Audio playback itself runs on `rodio`'s own output thread; `AudioPlayer` only
tracks a wall-clock position (`PlaybackClock`) on the main thread, deliberately
decoupled from the audio device so it can be unit-tested without real hardware.

## Bundled binaries and models (no external subprocess dependencies left)

Every feature that used to require a separate command-line install now runs
against something this project builds or fetches itself:

- **`ffmpeg`** (`video.rs`/`vocals.rs`, located via `ffmpeg_path.rs`) - required
  for `.mp4` video export (frames piped to it over stdin as raw RGB24, muxed
  with the loaded audio file) and for a non-`.wav` stem (`.mp3`) in vocal
  removal. No longer a system-installed dependency in a packaged build: this
  project compiles its own `ffmpeg` from source (`scripts/build-ffmpeg.sh`,
  run by the release workflow), `--disable-gpl` (LGPL v2.1-or-later only, no
  x264/x265), with H.264 via [openh264](https://github.com/cisco/openh264)
  (BSD) and MP3 via [LAME](https://lame.sourceforge.io) (LGPL; MP3's patents
  expired in 2017, so no separate patent question there, unlike H.264). A
  `cargo run` dev build without one bundled falls back to a system-installed
  `ffmpeg` on PATH - the only one of this project's bundled binaries that
  falls back to a system copy rather than downloading/erroring, since a
  system `ffmpeg` almost certainly already has its own H.264 encoder.
- **`libopenh264`** (also via `ffmpeg_path.rs`) - the shared library this
  app's `ffmpeg` build loads for H.264 encoding, and deliberately *not* a
  copy this project compiles itself: Cisco's patent-royalty coverage for
  OpenH264 (the reason it avoids H.264's usual per-encoder patent licensing
  cost) applies only to *Cisco's own* separately-distributed binary -
  confirmed directly against openh264's own `BINARY_LICENSE.txt`, not
  assumed. So `ffmpeg` links against openh264's headers/ABI at build time
  (a copy `scripts/build-ffmpeg.sh` compiles and discards, never
  distributed), but the actual bundled/downloaded runtime library is
  Cisco's official binary for that exact version - the same approach
  Firefox/Chromium use for the same reason. Fetched over HTTPS and checked
  against a SHA-256 hash pinned in `ffmpeg_path.rs` before use - both at
  runtime (a dev build's own fallback) and in the release workflow itself,
  since that same download becomes part of every shipped installer.
  Getting the two builds' ABI to
  actually agree took real, verified work: openh264's own build bakes a
  *versioned* library name into what it produces (e.g. `libopenh264.so.8`,
  or an absolute `/build/path/libopenh264.8.dylib` on macOS) which won't
  match a generically-named downloaded file, so `scripts/build-ffmpeg.sh`
  overrides that to a simple, fixed name (verified on Linux with `readelf`
  and a full build+link+run+encode test against Cisco's real binary
  swapped in; macOS uses `install_name_tool` to the same end, unverified
  outside this project's own CI - see the script's comments).
- **Vocal removal** (`vocals.rs`/`mdx.rs`) and **auto-align**
  (`align.rs`/`ctc.rs`) used to shell out to the `audio-separator` Python CLI
  and `aeneas` (which itself needed eSpeak/eSpeak-NG and `ffmpeg`)
  respectively. Both now run their model natively via `ort` (ONNX Runtime
  bindings) - no subprocess, no separate install. The difference between
  them is bundling: `MdxModel::InstHq3` (the only model `vocals.rs`'s
  `load_separator` ever uses, for the export checkboxes/video's "Remove
  vocals") ships bundled, ~65MB, inside every installer (see
  `model_assets.rs`); `MdxModel::KimVocal2` (selectable only for
  auto-align's own internal vocal isolation, ~65MB too) and auto-align's
  own language models (~1.2GB *each*, one per language) both instead
  download on first use into a local cache, the same shape - so only what
  a given run actually needs ever leaves the installer's fixed size. Every
  one of these downloads (bundled or on-first-use) is checked against a
  SHA-256 hash pinned in `mdx.rs`/`align.rs` before it's ever loaded into
  ONNX Runtime (`model_assets::resolve_model` - see SECURITY.md).
- **The ONNX Runtime shared library itself** (`onnxrt.rs`) - a separate
  concern from either ML model file, needed by both of the features above.
  Loaded via `ort`'s `load-dynamic` feature rather than linked in at build
  time (`download-binaries`), specifically because ONNX Runtime publishes no
  prebuilt binary at all for one of this app's four release targets (macOS
  x86_64 - dropped upstream between versions 1.23 and 1.25). Rather than
  build that one target from source while the other three link a downloaded
  binary in normally, all four use the same runtime-loading path: a shared
  library bundled next to the installed app (built from source by the
  release workflow for macOS x86_64, downloaded from ONNX Runtime's own
  releases for the other three), or, in a dev build, the same per-user cache
  directory the ML model weights fall back to.

None of `ffmpeg`, `libopenh264`, either ONNX model, or the ONNX Runtime
library itself is a build-time dependency (`cargo build`/`cargo test` need
none of them) - all are only checked/fetched/loaded at runtime, right before
the feature that needs them actually runs, the same shape throughout: try
loading/locating what's needed, and if that fails, return a clear, actionable
error rather than a raw failure or a silent one later. This is also why
`cargo build`/`cargo test` make no network requests at all anymore - the
prior `ort` `download-binaries` approach did, on every build.

## Testing strategy

`cdg.rs`, `cdg_decode.rs`, `font.rs`, `lyrics.rs`, `formats.rs`, `checks.rs`,
`export.rs`, `video.rs`, `timeline.rs`, `project.rs`, `prefs.rs`, `recent.rs`,
`zipfile.rs`, `waveform.rs`, `align.rs`, `ctc.rs`, `stft.rs`, `mdx.rs`, and
`ffmpeg_path.rs` have no GUI dependency and are unit-tested directly (`cargo test`, no
display or audio device required). `audio.rs`'s `PlaybackClock` (the play/pause/resume/seek math) is
tested the same way, decoupled from the real `rodio`/`symphonia` calls it wraps.
`stft.rs`'s forward/inverse transform is verified by round-trip reconstruction tests
(`ISTFT(STFT(x)) ≈ x`, within floating-point tolerance) against both a sine wave and
pseudo-random noise, at MDX-Net's actual `n_fft`/`hop_length` - this is what gives
confidence the reflect-padding/windowing/NOLA-normalization convention actually matches
PyTorch's, not just that it compiles. `mdx.rs`'s per-model parameters (each
selectable `MdxModel`'s own `n_fft`/`dim_f`/`segment_size`/`compensate`) are checked
directly against the values verified against each model's own data (see `mdx.rs`'s
own module docs for how). `ctc.rs`'s forced-alignment trellis/backtrack is
verified against hand-computable synthetic emission matrices with an unambiguous correct
answer (not just "it runs") - this is what caught a real tie-breaking bug during
development (the backtrack initially preferred the wrong side of a near-tie, silently
shifting every word boundary later than it should be). `align.rs`'s bundled vocab files
are checked for internal consistency (every language parses, has a distinct blank and
word-delimiter token). Neither `ffmpeg`'s subprocess invocation nor either ML feature's
actual ONNX inference (which needs the real, multi-tens-of-MB to multi-GB model files,
not committed to the repo - see `model_assets.rs`) is exercised in the default test
suite - all are meant to be verified manually (`align.rs` and `vocals.rs` each have an
`#[ignore]`d real-model integration test for this, `real_model_smoke_test`, and
`ffmpeg_path.rs` has an equivalent one against a real bundled/cached ffmpeg,
`command_produces_a_working_ffmpeg` - see each test's own doc comment for how to run it).
`project.rs`/`recent.rs`'s tests use their own throwaway app id/temp directories so they
never touch a real run's actual autosave or recent-files slot. `waveform.rs`'s actual
audio decoding isn't exercised either (same reasoning - it needs a real file), just the
pure peak-lookup math. The `.cdg` exporter is checked end to end by decoding its
output (`cdg_decode.rs`) - for example that every line is fully drawn by its start
time, and that syllable marks are never drawn. In `main.rs`, the pure helpers are
unit-tested (the step bar, status classification, color readability, row statuses,
batch export writing real files); the widget/painting code (timeline, timing table,
dialogs) and the undo/redo frame-diffing are verified manually by running the app.
