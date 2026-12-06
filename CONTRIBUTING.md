# Contributing

Thanks for considering a contribution to Abyssal CDG Creator. This is a small,
focused desktop app, so the bar for a good change is usually "does it work, is it
tested where that's practical, and does it match the surrounding style" rather than
anything heavyweight.

## Getting set up

See [docs/BUILDING.md](docs/BUILDING.md) for toolchain/OS package requirements.
Short version:

```bash
cargo build --release
cargo test      # runs the whole pure-logic test suite, no display/audio needed
cargo run --release
```

If `cargo build` fails outright, check
[BUILD_TROUBLESHOOTING.md](BUILD_TROUBLESHOOTING.md) first - the most common cause is
an old Rust toolchain, not a bug in this project.

## Before opening a PR

- `cargo test` passes.
- `cargo fmt --all -- --check` and `cargo clippy --all-targets` are clean (CI runs
  both - the codebase currently has no clippy warnings, so please keep it that way).
- If you touched `cdg.rs`, `cdg_decode.rs`, `lyrics.rs`, `font.rs`, `export.rs`,
  `formats.rs`, `checks.rs`, `video.rs`, `timeline.rs`, `project.rs`, `prefs.rs`,
  `recent.rs`, `zipfile.rs`, `waveform.rs`, or
  `stft.rs`/`mdx.rs`/`ctc.rs`/`align.rs`/`vocals.rs`/`model_assets.rs`/`onnxrt.rs`/
  `ffmpeg_path.rs`, add or update a unit test alongside the change - these modules
  are pure logic with no GUI dependency, so there's no excuse not to. In `main.rs`,
  the widget/painting code (the timeline, the timing table, dialogs) and the
  undo/redo frame-diffing are verified by running the app, but its pure helpers are
  tested like any other module (`workflow_status`, `classify_status`,
  `color_warnings`, `line_statuses`, `run_batch_export`, ...) - when you add logic
  there, prefer a small pure function you can test over burying it in UI code.
  `ffmpeg`'s subprocess invocation, and `mdx.rs`'s/`align.rs`'s actual ONNX inference
  against the real (not committed) model files, aren't exercised in the default test
  suite - each has an `#[ignore]`d integration test against the real thing for exactly
  this: `real_model_smoke_test` in `vocals.rs`/`align.rs`,
  `command_produces_a_working_ffmpeg` in `ffmpeg_path.rs`. `vocals.rs` also has
  `keep_ranges_listening_check`, which writes a real song's instrumental with chosen
  sections' vocals kept, for judging the "keep original vocals" fades by ear (its doc
  comment shows how to run it).
- If your change affects `export.rs` (`.cdg`), `video.rs` (`.mp4`), `formats.rs`'s
  LRC/UltraStar/`.ass`/`.srt` export, the live preview (both its Video mode and its
  exact `.cdg` mode, which decodes `export.rs`'s real output via `cdg_decode.rs`), or
  the fine-tuning timeline in `main.rs`, make sure they still agree - see
  [ARCHITECTURE.md](ARCHITECTURE.md#data-flow) for why that matters and which shared
  functions in `lyrics.rs` are supposed to be the single source of truth for timing
  decisions. The timeline in particular is also a *writer*, not just a display - a
  drag needs to write back the same `LyricLine` fields (`start`, `sing_end_override`,
  `word_overrides`, `word_end_overrides`) that tapping and manual entry use, and go
  through the same overlap validation where applicable.
- Update [CHANGELOG.md](CHANGELOG.md) under `## [Unreleased]` (add that heading at the
  top if it doesn't exist yet).
- If you added, removed, or significantly changed what a module does, update
  [docs/LEARN_THE_CODE.md](docs/LEARN_THE_CODE.md) too - see "Keeping Learn the Code
  up to date" below for exactly what that means and how it reaches the in-app Codex.
- If you added, removed, or updated a Cargo dependency, regenerate the crate license
  list in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) (`cargo license
  --avoid-dev-deps --avoid-build-deps`, see that file for the exact invocation) and
  make sure nothing GPL/AGPL-only crept in - if it did, that's a real blocker, not just
  a doc update, since this project only bundles permissively-licensed dependencies. If
  you added a new *bundled binary/model* (not a Cargo dependency), add its own entry to
  that file's "Bundled binaries and models" section instead, with its license and
  source.

## Code style

- Follow the existing style in the file you're editing over any generic Rust style
  guide - this codebase leans on doc comments (`///`/`//!`) that explain *why*
  something is the way it is (a hidden constraint, a format quirk, a past bug), not
  *what* the code does line-by-line.
- Use a hyphen (`-` or `--`) instead of an em dash (`—`) in comments and docs.
- Don't add abstractions, config flags, or error handling for cases that can't happen
  in this codebase (e.g. no network calls, no untrusted multi-user input) - see the
  module docs for the assumptions each one already makes.
- Prefer a small, focused PR over a large one that bundles unrelated cleanup with a
  real fix/feature.

## Adding a new lyric-file format

`formats.rs` documents exactly why `.kbp` (KaraokeBuilder Studio) and "PowerKaraoke"
aren't implemented: this project would rather not guess at an unconfirmed grammar and
silently produce wrong timing. If you want to add support for either (or any other
format), the most useful thing you can attach to the PR is a real sample file (or a
link to the format's actual spec) to verify the parser against - a guess dressed up as
a parser is worse than no parser.

## Keeping `Learn the Code` up to date

[docs/LEARN_THE_CODE.md](docs/LEARN_THE_CODE.md) is a code-level, file-by-file guide to
how this app works, kept as **one file, two renderings** - it's both a normal Markdown
doc (readable on GitHub as-is) and, automatically, a set of chapters in the app's own
in-app Codex (`src/codex.rs`'s `all_articles()` splits it on `## ` headings into one
Codex article per chapter, under a "Learn the Code" category). There's no second copy
to update separately and no code change needed in `codex.rs` for a new chapter - adding
a `## Some New Chapter` heading to the file is enough for it to show up in the app the
next time it's built.

What this means for a real change:

- **Added, removed, or substantially changed a module?** Find (or add) that module's
  section - each one follows the same shape: purpose, key structs/enums/functions,
  what calls it and what it calls, and any non-obvious design decisions or gotchas.
  Keep that shape for consistency with the rest of the guide.
- **Changed a cross-module relationship** (a new dependency between files, a new
  shared type, a new background job)? Check the "How the Modules Talk" chapter's
  dependency graph and background-job pattern section - these are meant to reflect
  every real `use crate::...`/`crate::module::...` reference in the source, not a
  one-time snapshot.
- **Only use level-2 (`## `) headings for real chapter boundaries.** Anything inside a
  chapter - subsections, the per-file breakdowns - must use `### ` or deeper, never
  `## `, or it will silently split into its own separate Codex article instead of
  staying part of the chapter it belongs to (see `src/codex.rs`'s own tests for exactly
  how this split works, and its own doc comment for *why* it's done this way rather
  than keeping the whole guide as one long article).
- **Verify every specific claim against the real source before writing it down** -
  function/struct names, constants, call sites. A guide that's confidently wrong is
  worse than no guide; if you're not sure, say so in the text rather than guess.
- After editing, `cargo build && cargo test` (the embedded copy is checked by
  `codex.rs`'s own tests, which will fail if the file becomes unparseable) - there's
  nothing else to wire up.

## Reporting bugs

Open a GitHub issue with:
- What you did, what you expected, what happened instead.
- The `abyssal-cdg` version (or commit) and your OS.
- For a crash or a bad export: the exact lyrics/settings that trigger it, if you can
  narrow it down - CDG/video export bugs are much easier to fix from a repro than a
  description.

For a security vulnerability, please don't open a public issue - see
[SECURITY.md](SECURITY.md) instead.
