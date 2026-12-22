# Third-party licenses

Abyssal CDG Creator's own source code is licensed under the GNU Affero
General Public License v3.0 (see [`LICENSE`](LICENSE)). This file lists
the third-party software this project bundles, links against, or
downloads on the user's behalf, and the license each is under.

Every bundled/downloaded binary and model listed here was chosen
specifically to be compatible with unrestricted redistribution alongside
this project - none require a paid license, none are "nonfree"/patent-
encumbered in a way that would need a separate license from this project
or its users, and the one weak-copyleft component (LAME) is used exactly
the way its license anticipates (a shared library the app links against,
not code copied into this project's own source).

## Bundled binaries and models

These are fetched or built by the release workflow
(`.github/workflows/release.yml`) - most are bundled into every installer,
but a few (each noted explicitly below: the forced-alignment language
models, and the optional Kim Vocal 2 vocal-isolation model) are too large
to bundle and instead download on first use into a per-user cache
directory - see `ARCHITECTURE.md`'s "Bundled binaries and models" section
for exactly which is which and how each is located at runtime.

### ffmpeg

- **License:** GNU Lesser General Public License v2.1 or later (LGPL).
  This project builds `ffmpeg` from unmodified upstream source
  (`scripts/build-ffmpeg.sh`) with `--disable-gpl` and `--disable-nonfree`,
  which excludes every GPL-only or patent-restricted optional component
  (most notably libx264/libx265) - confirmed directly against the actual
  build's own `./configure` output ("License: LGPL version 2.1 or later"),
  not assumed from ffmpeg's defaults.
- **Source:** <https://ffmpeg.org> / <https://github.com/FFmpeg/FFmpeg>
- **Modifications:** none - built from an unmodified release tag with a
  restricted `./configure` flag set only.
- **Decoders:** Host mode plays karaoke videos through ffmpeg's own
  built-in LGPL decoders (H.264, H.265/HEVC, VP9, MPEG-4 and others) plus
  dav1d for AV1. Like openh264 below, H.264/HEVC decoding is a
  patent-licensing question separate from the copyright license; see
  [DISCLAIMER.md](DISCLAIMER.md).

### openh264 (linked into this project's ffmpeg build)

- **License:** BSD 2-Clause, for the source and for Cisco's own official
  binary redistribution.
- **Source:** <https://github.com/cisco/openh264>
- **Note on the patent-royalty coverage:** Cisco's AVC/H.264 patent
  license coverage (see
  <https://www.openh264.org/BINARY_LICENSE.txt>) applies only to Cisco's
  own separately-distributed binary, not a third party's recompiled copy -
  confirmed by reading that license text directly. This project's `ffmpeg`
  build links against openh264's headers/ABI at build time (a copy
  compiled and discarded during the build, never distributed - see
  `scripts/build-ffmpeg.sh`), but the actual `libopenh264` shared library
  bundled with the app is Cisco's own official binary for the exact same
  version (`ffmpeg_path.rs`), downloaded over HTTPS from
  <https://ciscobinary.openh264.org/> and checked against a pinned SHA-256
  hash before use - preserving that patent coverage, the same approach
  Firefox and Chromium use for the same reason.

### LAME (statically linked into this project's ffmpeg build, for MP3 encoding)

- **License:** GNU Library General Public License v2 (the LGPL's original
  name), confirmed directly against LAME's own `COPYING` file.
- **Source:** <https://lame.sourceforge.io>
- **Note:** MP3's own patents expired worldwide by 2017, so unlike H.264
  there's no separate patent-royalty question for MP3 encoding/decoding.

### dav1d (statically linked into this project's ffmpeg build, for AV1 decoding)

- **License:** BSD 2-Clause.
- **Source:** <https://code.videolan.org/videolan/dav1d> (v1.4.3, built
  unmodified by `scripts/build-ffmpeg.sh`).
- **Note:** AV1 is offered royalty-free by the Alliance for Open Media.

### SVT-AV1 (statically linked into this project's ffmpeg build, for AV1 encoding)

- **License:** BSD 3-Clause Clear License, with the Alliance for Open
  Media Patent License 1.0.
- **Source:** <https://gitlab.com/AOMediaCodec/SVT-AV1> (v2.3.0, built
  unmodified by `scripts/build-ffmpeg.sh`).

### ONNX Runtime

- **License:** MIT.
- **Source:** <https://github.com/microsoft/onnxruntime>
- **Note:** loaded as a shared library at runtime (`ort`'s `load-dynamic`
  feature - see `onnxrt.rs`), built from unmodified upstream source only
  for the one target (macOS x86_64) that has no official prebuilt binary;
  every other target uses Microsoft's own official release binary
  unmodified.

### UVR-MDX-NET-Inst_HQ_3 (vocal separation model weights)

- **License:** MIT, per the Ultimate Vocal Remover GUI project's own
  README (<https://github.com/Anjok07/ultimatevocalremovergui>), which
  states explicitly: *"For all third-party application developers who wish
  to use our models, please honor the MIT license by providing credit to
  UVR and its developers."* This notice serves as that credit.
- **Source:** <https://github.com/TRvlvr/model_repo> (the model file
  itself); trained/published by the Ultimate Vocal Remover project
  (Anjok07 and contributors).
- **Note:** this project's own inference code (`mdx.rs`/`stft.rs`) is an
  independent, from-scratch Rust implementation of the MDX-Net
  architecture, verified bit-faithful against `audio-separator`'s
  (MIT-licensed) reference implementation by reading its source directly -
  see `mdx.rs`'s module docs.

### Kim Vocal 2 (optional alternative vocal-isolation model for auto-align)

- **License/source:** same as UVR-MDX-NET-Inst_HQ_3 above (MIT, same
  Ultimate Vocal Remover project, same `TRvlvr/model_repo` source) - this
  is just a second selectable model from the same project, not a
  different one needing its own separate credit.
- Downloaded/cached on first use only if selected via auto-align's own
  "Vocal model" dropdown (see `mdx.rs`'s `MdxModel::KimVocal2`) - not
  bundled in the installer, and not used by the "Instrumental audio"/
  "Vocals audio" export checkboxes or video export's "Remove vocals",
  which always use Inst HQ 3.

### Forced-alignment models (auto-align, 9 languages)

- **License:** Apache License 2.0, for every one of the 9 bundled
  languages' base checkpoints.
- **Base model sources:**
  - English: `jonatasgrosman/wav2vec2-large-xlsr-53-english`
  - Spanish/French/German/Italian/Portuguese/Japanese/Chinese:
    `jonatasgrosman/wav2vec2-large-xlsr-53-<language>`
  - Korean: `kresnik/wav2vec2-large-xlsr-korean`
    (all on <https://huggingface.co>)
- **ONNX conversion sources** (same weights, re-exported to ONNX format -
  verified byte-for-byte against each base model's own vocabulary before
  use, not merely trusted - see `align.rs`'s module docs for how):
  - English: `Xenova/wav2vec2-large-xlsr-53-english`
  - The other 8 languages: `FinDIT-Studio/wav2vec2-large-xlsr-53-<language>-onnx`
- **Note:** `MMS_FA`/`facebook/mms-1b-all`, a much broader multilingual
  alignment model, was deliberately **not** used - it's licensed
  CC-BY-NC-4.0 (non-commercial only), incompatible with unrestricted
  redistribution.

### Whisper large-v3-turbo (📝 Write out the words)

- **License:** MIT (OpenAI's `openai/whisper-large-v3-turbo`).
- **ONNX conversion source:** `onnx-community/whisper-large-v3-turbo` on
  <https://huggingface.co> (the same weights, re-exported to ONNX and
  compressed: a 4-bit encoder, an 8-bit decoder), pinned to one commit.
- Downloaded and cached on first use only (about 870MB), when someone starts
  📝 Write out the words; not bundled in the installer.

## Rust crate dependencies

Every crate this project depends on (transitively, `--avoid-dev-deps
--avoid-build-deps`) is permissively licensed - MIT, Apache-2.0, 0BSD,
BSD-2/3-Clause, Zlib, ISC, BSL-1.0, NCSA, OFL-1.1, the Ubuntu Font
License, Unicode-3.0, or CDLA-Permissive-2.0 (all compatible with
unrestricted redistribution), plus MPL-2.0 for the `symphonia` family
(weak copyleft at the *file* level - using it as an unmodified library
dependency, as this project does, doesn't extend any obligation to this
project's own source). No dependency in the tree is GPL/AGPL-only or
otherwise restrictively licensed; the dependencies offering a GPL-family
license as an option - `r-efi` (LGPL-2.1+) and `self_cell` (GPL-2.0) -
offer it alongside MIT/Apache-2.0 alternatives, so no (L)GPL obligation is
actually incurred.

This list was generated with [`cargo-license`](https://crates.io/crates/cargo-license)
(`cargo license --avoid-dev-deps --avoid-build-deps`) and reflects
`Cargo.lock` at the time it was last regenerated - re-run that command
after a dependency update to check for changes, rather than trusting this
file to stay current on its own.

<!-- Regenerate below with: cargo license --avoid-dev-deps --avoid-build-deps -->

```
(Apache-2.0 OR MIT) AND BSD-3-Clause (1): encoding_rs
(Apache-2.0 OR MIT) AND NCSA (1): libfuzzer-sys
(Apache-2.0 OR MIT) AND OFL-1.1 AND Ubuntu-font-1.0 (1): epaint_default_fonts (egui's
    default fonts crate embeds fallback fonts under OFL-1.1/the Ubuntu Font License,
    plus, via the "monochrome_emoji_fonts" feature, Noto Emoji (OFL-1.1) and
    emoji-icon-font (MIT) for UI icons - same permissive font-license family already
    used for this project's own bundled fonts, see "Bundled binaries and models" above)
(Apache-2.0 OR MIT) AND Unicode-3.0 (2): unicode-ident, unicode-properties
0BSD OR Apache-2.0 (1): audio-codec-algorithms
0BSD OR Apache-2.0 OR MIT (1): adler2
Apache-2.0 (15): ab_glyph, ab_glyph_rasterizer, codespan-reporting, cpal, gethostname, glutin, glutin_egl_sys, glutin_glx_sys, glutin_wgl_sys, hound, oboe, oboe-sys, owned_ttf_parser, unicode-general-category, winit
Apache-2.0 AND ISC (1): ring
Apache-2.0 AND MIT (1): dpi
Apache-2.0 OR Apache-2.0 WITH LLVM-exception OR MIT (7): linux-raw-sys, linux-raw-sys, rustix, rustix, wasi, wasip2, wit-bindgen
Apache-2.0 OR BSD-2-Clause OR MIT (3): mach2, zerocopy, zerocopy-derive
Apache-2.0 OR BSD-3-Clause (2): moxcms, pxfm
Apache-2.0 OR BSD-3-Clause OR MIT (2): num_enum, num_enum_derive
Apache-2.0 OR CC0-1.0 (1): imgref
Apache-2.0 OR GPL-2.0 (1): self_cell
Apache-2.0 OR ISC OR MIT (1): rustls
Apache-2.0 OR LGPL-2.1-or-later OR MIT (2): r-efi, r-efi
Apache-2.0 OR MIT (380): (see `cargo license` for the full list - too long to usefully inline; includes chrono, ort, subsetter, ndarray, rustfft, realfft, rubato, hound, bzip2-rs, ureq, dirs, unicode-normalization, serde, egui_commonmark, egui_extras, sha2, flate2, crc32fast, aes-gcm, base64, getrandom, keyring, tungstenite, zbus, and most of the rest of this project's direct dependencies)
Apache-2.0 OR MIT OR Zlib (19): bytemuck, bytemuck_derive, cursor-icon, dispatch2, glow, miniz_oxide, objc2-app-kit, objc2-core-foundation, objc2-core-graphics, objc2-core-services, objc2-io-surface, objc2-ui-kit, raw-window-handle, tinyvec, visibility, xkeysym, zune-core, zune-inflate, zune-jpeg
BSD-2-Clause (3): av1-grain, rav1e, v_frame
BSD-3-Clause (5): avif-serialize, exr, lebe, ravif, subtle
BSD-3-Clause OR MIT (1): if-addrs
BSL-1.0 (2): clipboard-win, error-code
CC0-1.0 (1): notify (public-domain dedication - no conditions)
CDLA-Permissive-2.0 (2): webpki-roots, webpki-roots
ISC (6): inotify, inotify-sys, libloading, libloading, rustls-webpki, untrusted
MIT (133): (see `cargo license` for the full list - includes rfd, notify-debouncer-full, font8x8, realfft, tracing, pulldown-cmark, mime_guess2, qrcodegen, and most GUI/windowing-adjacent crates)
MIT OR Unlicense (7): aho-corasick, byteorder, byteorder-lite, memchr, same-file, walkdir, winapi-util
MPL-2.0 (18): dwrote, option-ext, symphonia, symphonia-bundle-flac, symphonia-bundle-mp3, symphonia-codec-aac, symphonia-codec-adpcm, symphonia-codec-alac, symphonia-codec-pcm, symphonia-codec-vorbis, symphonia-core, symphonia-format-caf, symphonia-format-isomp4, symphonia-format-mkv, symphonia-format-ogg, symphonia-format-riff, symphonia-metadata, symphonia-utils-xiph
Unicode-3.0 (18): icu_collections, icu_locale_core, icu_normalizer, icu_normalizer_data, icu_properties, icu_properties_data, icu_provider, litemap, potential_utf, tinystr, writeable, yoke, yoke-derive, zerofrom, zerofrom-derive, zerotrie, zerovec, zerovec-derive
Zlib (3): foldhash, foldhash, slotmap
```

The DejaVu Sans / DejaVu Sans Bold fonts bundled for video export (and
embedded whole in the songbook PDFs Host mode saves) are under the
permissive Bitstream Vera license - see
`assets/fonts/dejavu/DEJAVU-LICENSE.txt`. The PDFs embed the font files
unmodified, and each file carries its own copyright, trademark and
permission notices (in its name table), so the license's "notices travel
with every copy" condition is met.

Two more fonts are bundled as selectable lyric-text fonts (see `fonts.rs`'s
`BUNDLED_FONTS`) - both under the permissive SIL Open Font License 1.1,
which allows commercial use, redistribution, and embedding freely (the
same license class as DejaVu's own Bitstream Vera above):
- **Creepster** - Copyright 2011 Font Diner, Inc. - see
  `assets/fonts/creepster/OFL.txt`.
- **Nosifer** - Copyright 2011 Typomondo - see
  `assets/fonts/nosifer/OFL.txt`. Used as the "Abyssal" color preset's own
  default font.

**noble-ciphers** (its AES-GCM, `relay/src/phone/gcm.js`) encrypts on the
phone page in Wi-Fi only mode, where browsers offer no Web Crypto. Version
2.5.0, unchanged, bundled into one file. MIT License, Copyright (c) 2022
Paul Miller (https://paulmillr.com) and (c) 2016 Thomas Pornin; the license
is at the top of that file.

**Noto Sans CJK SC** draws Chinese, Japanese and Korean in the app's own
windows, in the songbook PDFs (where only the characters used are
embedded), and in the `.cdg` and video exports (drawn into the picture). SIL Open Font License 1.1, Copyright 2014-2021 Adobe; Noto is a
trademark of Google Inc. - see `assets/fonts/noto-cjk/OFL.txt`. The font
file is unmodified (Sans 2.004, from github.com/notofonts/noto-cjk).

An earlier "Bloodlust" font (Iconian Fonts) was considered for this exact
spot and dropped before ever being released - its own license is
non-commercial-use-only, which doesn't fit this project's bundled-font bar
(everything baked into the compiled binary needs a license that's fine
with commercial use/redistribution, since this app itself is - see
`CONTRIBUTING.md`'s "only bundles permissively-licensed dependencies").
