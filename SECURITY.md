# Security policy

## Supported versions

Abyssal CDG Creator is pre-1.0 and has no long-term-supported releases yet - security
fixes are made against the latest version on the default branch. If you're not on the
latest release, please update and confirm the issue still reproduces before reporting.

## Reporting a vulnerability

Please **do not** open a public GitHub issue for a security vulnerability. Instead, use
GitHub's private vulnerability reporting for this repository: go to the **Security**
tab -> **Advisories** -> **Report a vulnerability**. That reaches maintainers directly
without publicly disclosing details before a fix is available.

Please include:
- What you found and why it's a security issue (not just a crash - see "what counts"
  below).
- Steps to reproduce, and, if applicable, a minimal sample file (audio/lyrics) that
  triggers it.
- The version/commit you tested against and your OS.

There's no formal SLA (this is a small, unfunded project), but reports will get a
best-effort response and credit in the fix's changelog entry, unless you'd prefer to
stay anonymous.

## Scope and threat model

Abyssal CDG Creator is a local, single-user desktop application. It has no telemetry
and no accounts, and it goes online only for the few things listed under "Network
access" in the design notes below, each of them something the user asked for or
switched on. Everything else
it does happens on the machine it's running on, on files the user explicitly chooses (via
a file-open/save dialog, dragging a file onto the window, or picking one from the
"Recent" list), plus a small, fixed-location autosave/recent-files/preferences store in the app's
own per-user data directory (see "Design notes" below). That significantly limits
what a "vulnerability" can mean here.

**In scope:**
- A malformed/malicious **audio file** (via `symphonia`/`rodio`), **lyrics file**
  (LRC/UltraStar/KOK, parsed by `formats.rs`), or **project file** (`.abyzl`, JSON
  parsed by `project.rs`) that causes memory corruption, or that achieves anything
  beyond a crash/panic of the app itself (e.g. arbitrary code execution, writing
  outside the user-chosen output path).
- Command injection via the `ffmpeg` subprocess (`video.rs`, and `vocals.rs` when
  writing a non-`.wav` stem) - e.g. a song title/artist, file path, or lyric content
  that escapes the intended argument boundaries. (As written, arguments are passed
  individually via `Command::arg`, not through a shell, so this shouldn't be
  reachable - but a regression here would be a real, in-scope report.)
- Anything in `model_assets.rs`'s model-download path, reused by `ffmpeg_path.rs` for
  openh264 (SSRF via a malicious URL, path traversal via the destination filename,
  TOCTOU on the temp-file rename, or - specific to openh264's `.bz2` download - a
  decompression-bomb/malformed-archive issue in the `bzip2-rs` decoder) - this is real
  network code in this app's own dependency tree (see the note below). Every download
  (openh264, both MDX vocal-isolation models, all 9 forced-alignment models, the
  Whisper model's 5 files for 📝 Write out the words) is over
  HTTPS and checked against a hash pinned in this app's own source right after
  downloading, before the file is ever loaded/`dlopen`'d - a mismatch deletes the file
  rather than caching it, so a compromised/MITM'd/tricked-CDN download can't silently
  get reused on a later run. A file already sitting in the bundled-resource or cache
  location is *not* re-hashed on every use (see `model_assets::resolve_model`'s own
  docs for why) - a still-in-scope report is one that shows this can be exploited
  despite that, e.g. by getting a bad file into the cache some other way. For vocal
  removal's model, `ffmpeg`, and openh264, this path is only a dev-build fallback (a
  packaged release bundles all three); for auto-align it's the *normal* path even in a
  packaged release, since the 9 alignment models (~1.2GB each) aren't bundled - only
  the language actually selected downloads, on first use - and the same for the
  Whisper model (~870MB, `write_out.rs`), only when 📝 Write out the words is first
  started (or 📂 Whole folder first needs to write a song's words out). `onnxrt.rs` (the ONNX
  Runtime library itself) and `ffmpeg_path.rs`'s `ffmpeg` binary specifically (as
  opposed to openh264) deliberately do *not* auto-download - see the note below.
- Path traversal via a shared `.abyzl` project file's `title` field (or its audio
  file's name), which auto-fills the export base filename with no validation of its
  own - `main.rs`'s `sanitize_export_base_name` reduces it to `Path::file_name()`
  (discarding any traversal sequence or absolute-path override) before it's used to
  build any export output path, the names of the entries inside an MP3+G `.zip`, or a
  **batch export**'s per-song file names (`default_export_base_name`). Batch export
  reads each chosen project file directly, without loading it into the app, so a
  malicious project in a batch is the same surface as opening it. A report showing a
  way around that reduction is in scope.
- Injection into the generated `.ass` subtitles: lyric/title text is escaped
  (`formats.rs`'s `ass_escape` - `{`, `}` and `\` replaced) so it can't open an
  override block or escape sequence in a player that renders the file. A way to get
  styling or script tags through from lyrics is in scope.
- Path handling bugs that write or read outside of what the user selected (in a file
  dialog, dropped onto the window, or picked from the "Recent" list), including the
  throwaway temp files `vocals.rs`/`main.rs` create (under the OS temp dir, named with
  just the current process ID - e.g. `abyssal-cdg-align-vocals-<pid>.wav`,
  `abyssal-cdg-instrumental-<pid>.wav` - not a per-call-unique name, so two sequential
  calls in the same process reuse the same path; each is removed after use and this
  app never makes concurrent calls that could collide on one, so it's not a real
  vulnerability, just worth knowing if you add a new one of these), the per-user cache
  directories `model_assets.rs`/`ffmpeg_path.rs` download into, and the app's own
  per-user data directory (`eframe::storage_dir`) used for the crash-recovery autosave
  and the recent-files list.
- Anything in `mdx.rs`/`stft.rs`/`ctc.rs` that could turn a malformed/adversarial
  audio file (or, for `ctc.rs`, adversarial lyric text) into memory corruption
  (buffer over-/under-read in the manual chunking/indexing/trellis math) - this is
  hand-written DSP/DP code processing untrusted input, not a mature upstream library,
  so it carries real risk a thin wrapper around one wouldn't.

- **Host mode (beta)**, when the user has turned it on. Its library reads every file
  in the folders the user added - which for a karaoke collection means many files
  from third parties - so in scope are: a `.cdg` (`cdg_decode.rs` - every packet value
  is clamped, and a garbage-packet test checks it never panics), an MP3+G `.zip`
  (`host/zipread.rs`, a hand-written reader: entries are only ever extracted into
  memory, never to disk, with a size cap, so entry names can't traverse anywhere), or
  a file name (`host/naming.rs`) that achieves more than a crash. Host mode only reads
  library and music folders; anything that makes it write, rename or delete in them
  is in scope. The songbook's web page escapes every song name (`songbook.rs`'s
  `html()`), so script injection through a file name is in scope too. Its only
  outgoing connections are local: to the user's music app through the OS media
  controls (D-Bus/MPRIS and PulseAudio on Linux, the System Media Transport Controls
  and WASAPI on Windows, AppleScript to Spotify and Music on macOS - fixed scripts,
  never built from file or track names), only when the user picks "My music app".
- **Host mode phone requests**, when the host opens a phone room (`host/phones.rs`,
  `host/relay.rs`, `host/local.rs`, `host/e2e.rs`, `host/protocol.rs`,
  `host/cloudflare.rs`, `host/photos.rs`, and the relay and phone page in `relay/`). Guests' phones
  reach the desktop through a relay (a Cloudflare Worker) over the internet, or, in
  local-only mode, through a small server in the app itself on the local network.
  The design and what's in scope:
  - *End-to-end encryption.* Every message between the desktop and the phones is
    sealed with AES-256-GCM under a 256-bit room key that travels only in the QR
    link's `#` fragment, which browsers don't send to servers. Associated data binds
    each message to its room and direction (`"<room>|h"` / `"<room>|g"`), so a
    message can't be replayed into another room or reflected back. A way for the
    relay, or anyone on the network, to read or forge messages without the key is in
    scope.
  - *Room ownership.* The room ID is a hash of a secret only the desktop holds, and
    the desktop proves it when connecting, so nobody else can host (or take over) a
    room. A way around that is in scope.
  - *Guests vs. each other.* The relay assigns each phone connection its ID; a
    returning guest proves who they are with a random token the desktop stores only
    as a SHA-256 hash. A phone without the token that types a guest's name (that
    guest's phone being offline) only waits; the host letting it in moves that
    guest to the new phone's token, so the old token stops working. A phone that can act as, read the messages of, or remove
    another guest, or reach anything but its own songs (no other guests' songs, no
    file paths, no host controls) is in scope. So is a name or song field that
    injects markup or script into the phone page or the desktop: the page sets all
    text with `textContent` under a strict Content-Security-Policy, and the desktop
    strips control and invisible/bidi characters from names and from requests for
    songs that aren't in the library (which are also length-limited, and kept to
    1,000). The host's own request page and tip page are the only links the
    desktop sends phones: each must be an `http`/`https` address with no spaces
    or HTML characters, is checked again on the phone, and opens in a new tab
    with `noopener`. The tip button's words are set as text, cut to 30
    characters.
  - *Guests' names and earlier songs.* A guest who changes their name, or types a
    known singer's, gets nothing of that person's until the host says it's them: not
    their songs from other nights, their favorites or their photo. A phone can tell
    from the button offered that someone with the name it typed has sung there
    before, and nothing more. A way around the host's answer is in scope.
  - *Guests' photos.* A photo from a phone is untrusted input: the desktop takes
    only a JPEG of at most 8 KB and at most 1024 pixels a side, decodes it with
    memory limits (`host/photos.rs`) and keeps only its own freshly encoded
    160-pixel copy, so nothing else the file held (metadata, extra data) is kept
    or shown. Only admitted guests can send one, at most a few at a time, and
    the host can remove any photo and stop that guest sending another. Photos
    are stored in the Host data folder and deleted with the guest, unless the
    host keeps them as regulars. A photo that makes the decoder crash or hang,
    or that gets shown or saved without that re-encoding, is in scope.
  - *The song requests export.* Guests type the songs in the **📝 Requests** list,
    and the host can export it as `.csv`. Fields starting with `=`, `+`, `-`, `@`,
    a tab or a carriage return get a leading `'`, so a spreadsheet shows them as text
    rather than running a formula. A guest's text that runs as a formula when the
    export is opened is in scope.
  - *Abuse limits.* Per-guest rate limits on the desktop (messages, song requests,
    requests for songs not in the library, photos, song-list downloads, at most 300 favorite songs each), size, guest-count and per-IP limits on the relay, and
    deduplication of retried requests. A way for one phone to make the desktop
    unusable during a show is in scope.
  - *Accepted by design, not vulnerabilities:* **anyone holding the QR code or link
    can join** (including from a photo of it); the host can require approval, remove
    guests and close the room, which makes a new key. All guests share one room key,
    so a guest could decrypt broadcasts meant for everyone (the line-up's names, the
    song list), which they can see anyway. The relay sees IP addresses, message
    sizes and timing. **The relay serves the phone page's code**, so whoever operates
    the relay could serve a modified page; that's why the default is a relay on the
    host's own Cloudflare account, deployed by the app from the code in this
    repository, and why the relay's code is public.
  - *The KJ's remote* (`host/remote.rs`, `relay/src/phone/remote.js`, 0.5.5). The
    KJ's own phone can control the show, so it never uses the guests' shared key.
    The remote code (only on the laptop, never on the singer screen) carries a
    one-time pairing key: the first phone to use it uses it up, and it stops
    working after 5 minutes. The laptop then asks the KJ to allow that phone (it
    shows what the phone says it is); only then is the phone sent the remote's own
    random key, sealed with the pairing key. On each connection the phone says
    hello and gets a random challenge; every command carries it and a rising
    number, so a sealed message copied off the network and sent again, on that
    connection or another, is refused. One remote at a time; **Disconnect** ends
    its key, as do a new night and closing Abyssal, unless the KJ ticks **Remember
    my phone** (then the key is saved in `host-phones.json`, like the room's key). A
    way to control the show without the KJ's OK, to keep control after Disconnect,
    or to turn a guest's phone or the relay into a remote is in scope. *Accepted by
    design:* anyone who sees the remote code first can make the laptop ask (the KJ
    says no, and makes a new one); the phone's own description ("iPhone") is only
    what it says; a remembered phone that's lost stays the remote until the KJ
    presses Disconnect.
  - *The Cloudflare token* (for the one-click relay) is kept only in the OS password
    store (`keyring`), sent only to `api.cloudflare.com`, and deleted by "Forget" or
    "Turn off and remove Host data". A way to make the app send it anywhere else, or
    write it to a file, is in scope.
  - *Local-only mode* (`host/local.rs`). The app listens on one port of the local
    network address the host picked (only while a local room is open), and answers
    `GET` for a fixed set of paths: the phone page and its files (built into the app,
    never read from disk) and the WebSocket for the open room. Everything else is a
    404. Messages are sealed with the room key as through a relay (the key is in the
    link after `#`, which browsers never send). The page is plain `http://`, where
    browsers don't offer Web Crypto, so there it seals with a bundled copy of
    noble-ciphers' AES-GCM (`relay/src/phone/gcm.js`, served at `/p/gcm.js`). Until
    0.5.5 this mode wasn't encrypted; a link from then (`#local` with no key) only
    shows "out of date" and tells the app (`GET /r/<room>/old-code`). The room ID in the link (22 characters derived from a
    256-bit secret) is what admits a phone (compared in constant time), every request
    must name the server by its own address and port in `Host` (so a website that
    points its own name at the computer, DNS rebinding, gets nothing), and the
    WebSocket must come from the page's own origin. The automatic address choice
    prefers a private network address, and the settings warn if the address in use
    is a public one. The desktop accepts no unencrypted messages, in either mode. A way
    to reach the room, the guests or anything else on the computer without the link,
    to read or forge messages by watching the Wi-Fi, or to make the server read files
    or serve anything beyond its fixed responses, is in scope. *Accepted by design:*
    the page itself arrives over plain `http://`, so someone who can **change** the
    Wi-Fi's traffic (not just watch it), for example by ARP spoofing, could serve a
    changed page that reads the key. Only `https` prevents that, and a home network
    address has no certificate that phones would accept without a warning. Someone
    watching the traffic can also see the room ID and which phones connect; the app
    says so where local mode is chosen.

**Out of scope (please still file a normal bug report for these, just not as a
security issue):**
- A malformed file causing a plain crash/panic with no further consequence - this is a
  local single-user app, so a self-inflicted DoS (open a bad file, app closes) isn't
  treated as a security vulnerability, though it's still a bug worth fixing.
- Issues in `ffmpeg`, `libopenh264`, or LAME themselves - `ffmpeg` is this project's own
  custom build (`scripts/build-ffmpeg.sh`) but from unmodified upstream source, and
  `libopenh264`/the bundled/downloaded ONNX models are fixed, pinned binaries this
  project ships or fetches from a fixed URL, not something it executes as code beyond
  ordinary codec/inference use - or in decoder/runtime crates (`symphonia`, `ort`)
  upstream of this project - report those to the respective upstream project. If you're
  not sure whether a given crash is in this project's code or a dependency, report it
  here anyway and let a maintainer sort out where it belongs.
- The exported `.cdg`/`.mp4`/`.lrc`/UltraStar `.txt` files themselves being
  "insecure" in some way once handed to third-party playback software - this
  project's responsibility ends at producing a spec-conformant file.

## Design notes relevant to security

- **Network access in this app's own code**: this project's own dependency tree
  includes an HTTP client (`ureq`), used in the app's own code by
  `model_assets.rs`'s `download_to_file` (the shared downloader, also used by
  `ffmpeg_path.rs` for openh264 - see below) - always to a fixed, hardcoded URL, never
  a user-supplied one. For `MdxModel::InstHq3` (the model `vocals.rs`'s
  `load_separator` always uses for the export checkboxes/video's "Remove vocals") and
  openh264, this only runs as a dev-build fallback - a packaged release bundles both
  (fetched/built by CI before packaging - see `.github/workflows/release.yml`), so a
  normal install never triggers a download for either. Auto-align's 9 language models
  are too large to bundle the same way (~1.2GB each vs. InstHq3's ~65MB), so for
  those, downloading on first use *is* the normal packaged-release behavior, not just
  a dev fallback - the first time a given language is used, expect a real, visible
  network request. `MdxModel::KimVocal2` (auto-align's own selectable alternative
  vocal-isolation model, ~65MB - see mdx.rs's `MdxModel` docs) behaves the same way as
  the language models, not InstHq3: it downloads on first use in every build,
  packaged or not, only if a user actually picks it from auto-align's "Vocal model"
  dropdown. The Whisper model for **📝 Write out the words** (`write_out.rs`: 5 files
  from `huggingface.co/onnx-community/whisper-large-v3-turbo`, the URL pinned to one
  commit, ~870MB) is the same again: downloaded the first time someone presses Start
  in that window, never otherwise. Its two `.json` files (settings and word list) are
  read as data only. Either way, downloads land in a per-user cache directory and are
  reused after that. Every one of these URLs is HTTPS, and every downloaded file
  (openh264, all 11 ML models and the Whisper model's 5 files) is checked against a SHA-256 hash pinned in this app's own
  source (`model_assets::verify_sha256`) before it's trusted - a mismatch deletes the
  file instead of caching it. The one exception to "fixed URLs only" is Host mode's
  phone requests (off until the host opens a phone room; see Scope above): a
  WebSocket (`tungstenite` with rustls) to the relay the host chose, a "Test
  connection" request to that relay's `/health`, and, for the one-click relay, HTTPS
  calls to `api.cloudflare.com` with the host's token. In local-only mode the app
  instead accepts connections on the local network (the only time it listens for
  any), and makes none to the internet. Separately, there is the **update notice**
  (`update.rs`), off until the user says yes: about once a day, or on "Check now",
  one HTTPS `GET` to `api.github.com` for this project's latest release. It sends no
  version, ID or other data. Only the version number (digits only) and
  whether the expected file name is there are used from the answer; the links it opens
  in the browser are built in the app, never taken from the answer, and nothing is
  downloaded or run by the app. And **🔎 Find the lyrics** (`lyrics_find.rs`),
  only when the user presses Search: one HTTPS `GET` to `lrclib.net` (two when
  the first finds nothing) with the artist and title they typed, and a
  `User-Agent` with the app's name, version and project page, as LRCLIB asks
  apps to. Nothing else about the user or their files. The answer (at most 4
  MB) is read as JSON, shown as text, and only put in the lyrics when the
  user picks it; a "too many requests" answer is obeyed (the button waits as
  long as LRCLIB says). **📂 Whole folder** (`hands_off.rs`) does the same
  search for each song without lyrics beside it, only if its "Look them up
  online" box is ticked, with the artist and title from the song's file
  name; it waits half a second between songs and obeys "too many requests"
  once before giving up on that song. If a future change adds
  network access anywhere else, it should be called out
  explicitly in the changelog and this file updated accordingly.
- The ONNX Runtime shared library itself (distinct from either ML model file) is
  loaded via `ort`'s `load-dynamic` feature (`onnxrt.rs`), not linked in at build
  time - deliberately, since ONNX Runtime publishes no prebuilt binary at all for one
  of this app's four release targets (macOS x86_64), so that target's release build
  needs a from-source build instead of a normal download-and-link. Unlike the model
  files, `onnxrt.rs` does *not* auto-download a fallback copy for a dev build missing
  one - it comes packed inside a multi-file archive rather than being one file on its
  own, so a dev build with none bundled just fails with a clear error containing exact
  manual setup instructions (the official archive URL to fetch, or - for macOS
  x86_64, which has no official archive - a pointer to the release workflow's
  from-source build job) rather than silently fetching and unpacking an archive.
- **📂 Open folder** (after an export) launches the system file manager -
  `explorer` / `open` / `xdg-open`, via `Command::arg` with no shell - on the export
  folder the user chose, and nothing else.
- `ffmpeg` is invoked as a subprocess with a fixed, hardcoded argument list plus a
  handful of typed values (paths, an enum-selected resolution, an integer fps) passed
  as individual `Command::arg`s - never interpolated into a shell string. Keep it that
  way; if you add a new argument, add it as its own `.arg(...)` call. `ffmpeg` itself
  is a binary this project builds from source and bundles (`ffmpeg_path.rs`), not a
  system install anymore - see "Bundled binaries and models" in ARCHITECTURE.md for
  the LGPL-only/openh264/LAME configuration. Host mode runs it on library and project
  files with `-protocol_whitelist file` before the input, so a playlist among
  downloaded files (or named as a project's audio) can't make it fetch anything from
  the network.
- Vocal removal (`vocals.rs`/`mdx.rs`) and auto-align (`align.rs`/`ctc.rs`) both run
  their ONNX model in-process via `ort` (ONNX Runtime) - no subprocess, no separately
  installed tool for either. Neither shells out to Python/`audio-separator`/`aeneas`
  anymore.
- File I/O is mostly user-directed: audio/lyrics/project files are opened, and
  `.cdg`/MP3+G `.zip`/`.mp4`/instrumental audio/vocals audio/`.lrc`/UltraStar
  `.txt`/`.ass`/`.srt`/`.abyzl` project files are saved, through `rfd`'s native file dialogs, a file dropped onto
  the window, or a path picked from the "Recent" list (itself built only from paths
  the user previously opened through one of those routes). The paths this app takes
  on its own initiative are the crash-recovery autosave and the recent-files list
  (written to a fixed location in the OS's own per-user application-data directory,
  `eframe::storage_dir` - the same mechanism `eframe` already uses for
  window-position persistence) and the model/binary cache directories
  `model_assets.rs`/`ffmpeg_path.rs` download into (always for auto-align's language
  models and `MdxModel::KimVocal2`; a dev-build-only fallback for `MdxModel::InstHq3`,
  ffmpeg, and openh264) - never a location the user didn't implicitly consent to just
  by running the app. This
  is in addition to the throwaway temp files/directories `video.rs`/`vocals.rs` create
  for an in-progress operation and delete afterward.
- **Opening karaoke files from the system** (▶ Just play, `host/opened.rs` and
  `host/file_types.rs`). A file double-clicked while Abyssal is already open
  starts a second copy, which hands the file to the first and quits. The first
  listens for that on `127.0.0.1` only (never the network), on a port the system
  picks, and accepts a hand-off only with a random 256-bit password it writes,
  with the port, to `instance.json` in the app's data folder, readable only by
  this user (mode 600 on Linux and Macs; Windows keeps a user's app data folder
  theirs). A hand-off can only add songs to the player's list, which the player
  then reads as any dropped file; it can't run anything. Linking file types to
  Abyssal happens only when the user says yes, for this user only, and **Stop**
  takes it back: on Windows `reg.exe` writes keys under
  `HKEY_CURRENT_USER\Software\Classes` (`.cdg` becomes Abyssal's only if no
  other app has it; zips and videos only get Open with); on Linux it writes a
  `.desktop` file and a `.cdg` file type under `~/.local/share`, and one line in
  `~/.config/mimeapps.list`. On a Mac, the app's `Info.plist` lists the types,
  and the system tells the running app about opened files itself.
- **Release artifact integrity**: every GitHub release publishes a `SHA256SUMS.txt`
  (generated by `.github/workflows/release.yml`'s `release` job) alongside the
  installers, so a download can be verified against what was actually built. This is
  *not* code signing - it proves a download matches this project's own build, not who
  built it - and this project has neither a paid Windows code-signing certificate nor
  a paid Apple Developer ID/notarization, so Windows SmartScreen and macOS Gatekeeper
  will both warn on a fresh install regardless. Every action `release.yml`/`ci.yml`
  runs is pinned to a specific commit SHA (not a mutable version tag), so a compromised
  or retargeted upstream Action tag can't silently change what CI executes.
