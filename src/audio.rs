//! Audio loading + playback, used both to know the song's total length and
//! to let the user "tap along" to set lyric line timestamps while it plays,
//! and to seek to any position for fixing timing mistakes without having
//! to replay the whole song from the start.

use anyhow::{anyhow, Context, Result};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder as CodecDecoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::formats::{FormatOptions, FormatReader, Track};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Probe a media file for its duration in seconds, without decoding the
/// whole thing. Returns `None` if the container doesn't report a frame
/// count (rare, but some streamed/odd files omit it).
pub fn probe_duration_secs(path: &Path) -> Result<Option<f64>> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;
    let format = probed.format;
    let track =
        audio_track(format.as_ref()).ok_or_else(|| anyhow!("no audio track found in file"))?;

    let params = &track.codec_params;
    Ok(match (params.n_frames, params.time_base) {
        (Some(n_frames), Some(tb)) => {
            let t = tb.calc_time(n_frames);
            Some(t.seconds as f64 + t.frac)
        }
        _ => None,
    })
}

/// The track to play: the first one with a real codec and a sample rate.
/// Not simply `default_track()` - in a video file (or an `.m4a` carrying a
/// cover-art video stream) the default track is usually the video.
fn audio_track(format: &dyn FormatReader) -> Option<&Track> {
    format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .or_else(|| format.default_track())
}

/// Consecutive undecodable packets tolerated before giving up - the same
/// limit rodio's own decoder uses (one bad packet is normal in some files).
const MAX_DECODE_RETRIES: usize = 3;

/// Opens `path` for decoding as a rodio [`Source`] of interleaved `i16`
/// samples - a stand-in for `rodio::Decoder::new(BufReader<File>)`, which
/// every decode path in this app used to call.
///
/// Why not rodio's own decoder: rodio 0.19 wraps the reader in a source that
/// claims to be seekable but can't report its length, and symphonia's MP4
/// reader needs the length whenever the source says it's seekable. So every
/// `.m4a` (and `.mp4`) failed with a seek error during setup - which rodio
/// treats as impossible and *panics* on (`unreachable!` in
/// rodio-0.19.0/src/decoder/symphonia.rs), crashing the app. Here symphonia
/// reads the `File` directly, which does know its length.
///
/// Otherwise this mirrors rodio's decoder on purpose, so playback, the
/// waveform and tap timing behave exactly as before for every other format:
/// same symphonia probe with gapless trimming on, same `i16` samples, same
/// decode-error tolerance, stops at the first read error (end of file).
pub fn open_decoder(path: &Path) -> Result<FileDecoder> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let ext = path.extension().and_then(|e| e.to_str());
    open_source(Box::new(file), ext, &path.display().to_string())
}

/// [`open_decoder`] for audio already in memory (e.g. extracted from an
/// MP3+G zip). `ext` is the file type hint ("mp3", "ogg", ...).
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub fn open_decoder_bytes(bytes: Vec<u8>, ext: &str, label: &str) -> Result<FileDecoder> {
    open_source(Box::new(std::io::Cursor::new(bytes)), Some(ext), label)
}

fn open_source(
    source: Box<dyn symphonia::core::io::MediaSource>,
    ext: Option<&str>,
    label: &str,
) -> Result<FileDecoder> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = ext {
        hint.with_extension(ext);
    }
    let format_opts = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &format_opts, &MetadataOptions::default())
        .with_context(|| format!("failed to decode {}: unrecognized format", label))?;
    let format = probed.format;
    let track = audio_track(format.as_ref())
        .ok_or_else(|| anyhow!("failed to decode {}: no audio track", label))?;
    let track_id = track.id;
    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .with_context(|| format!("failed to decode {}: unsupported codec", label))?;
    let total_duration = match (track.codec_params.time_base, track.codec_params.n_frames) {
        (Some(tb), Some(n)) => {
            let t = tb.calc_time(n);
            Some(Duration::from_secs_f64(t.seconds as f64 + t.frac))
        }
        _ => None,
    };
    let mut dec = FileDecoder {
        format,
        decoder,
        track_id,
        buffer: None,
        offset: 0,
        spec: None,
        total_duration,
    };
    // Decode the first packet now, so channels/sample rate are known up
    // front (as with rodio's decoder) and an undecodable file fails here
    // with an error instead of as silent, empty audio.
    if !dec.refill() {
        return Err(anyhow!(
            "failed to decode {}: no audio could be decoded",
            label
        ));
    }
    Ok(dec)
}

/// A decoding audio file - see [`open_decoder`].
pub struct FileDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn CodecDecoder>,
    track_id: u32,
    buffer: Option<SampleBuffer<i16>>,
    /// Next sample to hand out from `buffer`.
    offset: usize,
    spec: Option<SignalSpec>,
    total_duration: Option<Duration>,
}

impl FileDecoder {
    /// Decodes the next packet of our track into `buffer`. Packets of other
    /// tracks (video, cover art) are skipped; up to `MAX_DECODE_RETRIES`
    /// consecutive bad packets are skipped too. `false` at the end of the
    /// file, or on a read error or too many bad packets.
    fn refill(&mut self) -> bool {
        let mut errors = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => return false,
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    if decoded.frames() == 0 {
                        continue;
                    }
                    let spec = *decoded.spec();
                    let mut buf = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
                    buf.copy_interleaved_ref(decoded);
                    self.spec = Some(spec);
                    self.buffer = Some(buf);
                    self.offset = 0;
                    return true;
                }
                Err(symphonia::core::errors::Error::DecodeError(_)) => {
                    errors += 1;
                    if errors > MAX_DECODE_RETRIES {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
}

impl Iterator for FileDecoder {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        let exhausted = self.buffer.as_ref().is_none_or(|b| self.offset >= b.len());
        if exhausted && !self.refill() {
            return None;
        }
        let sample = *self.buffer.as_ref()?.samples().get(self.offset)?;
        self.offset += 1;
        // The next packet is decoded as soon as this one runs out, so
        // `current_frame_len()` only says 0 at the end of the file. rodio's
        // `skip_duration` (the editor's seek) stops at a 0, so until 0.4.7
        // a seek only skipped one packet and the song started over.
        if self.buffer.as_ref().is_some_and(|b| self.offset >= b.len()) {
            self.refill();
        }
        Some(sample)
    }
}

impl Source for FileDecoder {
    fn current_frame_len(&self) -> Option<usize> {
        self.buffer
            .as_ref()
            .map(|b| b.len() - self.offset.min(b.len()))
    }

    fn channels(&self) -> u16 {
        self.spec.map(|s| s.channels.count() as u16).unwrap_or(1)
    }

    fn sample_rate(&self) -> u32 {
        self.spec.map(|s| s.rate).unwrap_or(44_100)
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }
}

/// Pure wall-clock bookkeeping for "where are we in the song" - deliberately
/// decoupled from the actual audio device so the tricky play/pause/seek
/// interactions can be unit-tested without needing real audio hardware.
/// `AudioPlayer` delegates all its position math to this.
struct PlaybackClock {
    /// Position (seconds) as of the last seek/pause/stop.
    base_position: f64,
    /// Wall-clock instant the clock last started running, if currently
    /// playing (`None` means paused/stopped).
    running_since: Option<Instant>,
    /// Song seconds per wall-clock second - the playback speed (1.0 =
    /// normal, 0.5 = half speed). Without this the clock would run at
    /// wall-clock rate while the audio plays slower, so every tap at a
    /// reduced speed would land at the wrong song time.
    rate: f64,
}

impl PlaybackClock {
    fn new() -> Self {
        Self {
            base_position: 0.0,
            running_since: None,
            rate: 1.0,
        }
    }

    fn position(&self) -> f64 {
        let elapsed = self
            .running_since
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        self.base_position + elapsed * self.rate
    }

    /// Change the playback rate without a jump in position: everything
    /// played so far is banked at the old rate, and the clock carries on
    /// from there at the new one.
    fn set_rate(&mut self, rate: f64) {
        if self.running_since.is_some() {
            self.base_position = self.position();
            self.running_since = Some(Instant::now());
        }
        self.rate = rate;
    }

    fn is_running(&self) -> bool {
        self.running_since.is_some()
    }

    /// Start (or restart) running from `pos`.
    fn play_from(&mut self, pos: f64) {
        self.base_position = pos.max(0.0);
        self.running_since = Some(Instant::now());
    }

    fn pause(&mut self) {
        self.base_position = self.position();
        self.running_since = None;
    }

    fn resume(&mut self) {
        if self.running_since.is_none() {
            self.running_since = Some(Instant::now());
        }
    }

    fn stop(&mut self) {
        self.base_position = 0.0;
        self.running_since = None;
    }

    /// Jump to `pos`, preserving whether the clock was running or paused -
    /// this is the crux of scrubbing: dragging the seek bar while the song
    /// plays should keep playing from the new spot, while dragging it while
    /// paused should just move the marker without starting playback.
    fn seek(&mut self, pos: f64) {
        let was_running = self.is_running();
        self.base_position = pos.max(0.0);
        self.running_since = if was_running {
            Some(Instant::now())
        } else {
            None
        };
    }
}

/// Manages the single audio track being timed, with play/pause/resume/stop,
/// seeking, and a running playback-position clock (needed for tap-to-time).
pub struct AudioPlayer {
    _stream: OutputStream,
    stream_handle: OutputStreamHandle,
    sink: Option<Sink>,
    path: Option<PathBuf>,
    duration: Option<f64>,
    clock: PlaybackClock,
    /// Playback speed (see [`AudioPlayer::set_speed`]), applied to every
    /// new sink since `seek`/`play_from_start` rebuild the pipeline.
    speed: f32,
}

/// Slowest/fastest playback speed [`AudioPlayer::set_speed`] accepts.
pub const MIN_SPEED: f32 = 0.25;
pub const MAX_SPEED: f32 = 2.0;

impl AudioPlayer {
    pub fn new() -> Result<Self> {
        let (stream, stream_handle) = OutputStream::try_default()?;
        Ok(Self {
            _stream: stream,
            stream_handle,
            sink: None,
            path: None,
            duration: None,
            clock: PlaybackClock::new(),
            speed: 1.0,
        })
    }

    pub fn load(&mut self, path: PathBuf) -> Result<()> {
        self.stop();
        let duration = probe_duration_secs(&path).unwrap_or(None);
        self.path = Some(path);
        self.duration = duration;
        Ok(())
    }

    pub fn file_name(&self) -> Option<String> {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
    }

    /// The loaded audio file's path, if any - needed to hand off to ffmpeg
    /// for video export (which muxes this file's audio into the output).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    pub fn is_loaded(&self) -> bool {
        self.path.is_some()
    }

    /// Current playback speed (1.0 = normal).
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Play slower (or faster) for timing fast passages - e.g. 0.5 = half
    /// speed. Uses rodio's resampling speed control, so pitch drops along
    /// with tempo (fine for timing; nothing here is exported). Takes effect
    /// immediately mid-playback without a jump in position, and sticks
    /// across seeks/restarts/new songs until changed. Clamped to
    /// [`MIN_SPEED`]..=[`MAX_SPEED`].
    pub fn set_speed(&mut self, speed: f32) {
        let speed = if speed.is_finite() {
            speed.clamp(MIN_SPEED, MAX_SPEED)
        } else {
            1.0
        };
        self.speed = speed;
        self.clock.set_rate(speed as f64);
        if let Some(sink) = &self.sink {
            sink.set_speed(speed);
        }
    }

    pub fn is_playing(&self) -> bool {
        self.clock.is_running()
    }

    /// Current playback position in seconds.
    pub fn position(&self) -> f64 {
        let pos = self.clock.position();
        match self.duration {
            Some(d) => pos.min(d),
            None => pos,
        }
    }

    /// (Re)start playback from the beginning.
    pub fn play_from_start(&mut self) -> Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| anyhow!("no audio file loaded"))?;
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        let source = open_decoder(&path)?;
        let sink = Sink::try_new(&self.stream_handle)?;
        sink.set_speed(self.speed);
        sink.append(source);
        self.sink = Some(sink);
        self.clock.play_from(0.0);
        Ok(())
    }

    /// Jump to `pos` (seconds), clamped to the song's duration if known.
    /// Preserves play/pause state: seeking while playing keeps playing from
    /// the new spot; seeking while paused (or before playback has ever
    /// started) just moves the marker without making sound.
    ///
    /// Implementation note: this deliberately does *not* use rodio's
    /// `Sink::try_seek` - that call silently no-ops (returns `Ok(())`
    /// without actually moving anything) if the sink's internal sound
    /// counter reads zero, which we hit in practice. Instead we rebuild the
    /// pipeline from scratch each time and use `Source::skip_duration` to
    /// fast-forward past the audio before the target position. This is a
    /// little heavier per seek (it decodes-and-discards up to `pos`), but
    /// it's far more reliable across formats and doesn't depend on the
    /// container's seek-table quality - and decoding runs many times faster
    /// than real time, so it's still effectively instant.
    pub fn seek(&mut self, pos: f64) -> Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| anyhow!("no audio file loaded"))?;
        let pos = match self.duration {
            Some(d) => pos.clamp(0.0, d),
            None => pos.max(0.0),
        };
        let was_running = self.clock.is_running();

        if let Some(sink) = self.sink.take() {
            sink.stop();
        }

        let source = open_decoder(&path)?.skip_duration(Duration::from_secs_f64(pos));
        let sink = Sink::try_new(&self.stream_handle)?;
        sink.set_speed(self.speed);
        sink.append(source);
        if !was_running {
            // Avoid audibly starting playback if we were paused (or never started).
            sink.pause();
        }
        self.sink = Some(sink);
        self.clock.seek(pos);
        Ok(())
    }

    /// True if there's a loaded pipeline sitting paused (as opposed to
    /// never started/stopped, where there's no sink at all) - lets a caller
    /// tell "resume" and "play from start" apart without duplicating the
    /// sink-presence check `resume()` itself already does.
    pub fn is_paused(&self) -> bool {
        self.sink.as_ref().map(|s| s.is_paused()).unwrap_or(false)
    }

    /// Resume from a paused state (no-op if nothing loaded or nothing paused).
    pub fn resume(&mut self) {
        if let Some(sink) = &self.sink {
            if sink.is_paused() {
                sink.play();
                self.clock.resume();
            }
        }
    }

    pub fn pause(&mut self) {
        if let Some(sink) = &self.sink {
            sink.pause();
        }
        self.clock.pause();
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.clock.stop();
    }

    /// True once the sink has finished playing all queued audio on its own.
    pub fn finished_naturally(&self) -> bool {
        match &self.sink {
            Some(sink) => self.clock.is_running() && sink.empty(),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;

    // Generous on purpose: these tests sleep a real wall-clock duration and
    // then check the clock advanced by about that much. `thread::sleep` only
    // guarantees *at least* the requested duration - on a loaded CI runner
    // (macOS GitHub Actions runners in particular) scheduling jitter of a
    // few hundred ms on a 100ms sleep is normal, not a bug. What these tests
    // actually care about (stuck at start value, reset to 0, not resuming,
    // etc.) would be off by whole seconds, so this still catches those.
    const TOL: f64 = 0.3;

    #[test]
    fn starts_at_zero_not_running() {
        let clock = PlaybackClock::new();
        assert_eq!(clock.position(), 0.0);
        assert!(!clock.is_running());
    }

    #[test]
    fn play_from_advances_position() {
        let mut clock = PlaybackClock::new();
        clock.play_from(5.0);
        assert!(clock.is_running());
        sleep(Duration::from_millis(600));
        let pos = clock.position();
        assert!((pos - 5.6).abs() < TOL, "expected ~5.6, got {pos}");
    }

    #[test]
    fn pause_freezes_position() {
        let mut clock = PlaybackClock::new();
        clock.play_from(0.0);
        sleep(Duration::from_millis(600));
        clock.pause();
        assert!(!clock.is_running());
        let frozen = clock.position();
        sleep(Duration::from_millis(100));
        // Position must not advance further while paused.
        assert_eq!(clock.position(), frozen);
        assert!((frozen - 0.6).abs() < TOL, "expected ~0.6, got {frozen}");
    }

    #[test]
    fn resume_continues_from_paused_position_not_from_zero() {
        let mut clock = PlaybackClock::new();
        clock.play_from(10.0);
        sleep(Duration::from_millis(80));
        clock.pause();
        let paused_at = clock.position();
        clock.resume();
        assert!(clock.is_running());
        // Immediately after resuming, position should still be ~paused_at,
        // not reset to 10.0 or 0.0.
        let just_after = clock.position();
        assert!(
            (just_after - paused_at).abs() < TOL,
            "expected ~{paused_at}, got {just_after}"
        );
    }

    #[test]
    fn seek_while_running_keeps_running() {
        let mut clock = PlaybackClock::new();
        clock.play_from(0.0);
        clock.seek(42.0);
        assert!(clock.is_running());
        let pos = clock.position();
        assert!((pos - 42.0).abs() < TOL, "expected ~42.0, got {pos}");
    }

    #[test]
    fn seek_while_paused_stays_paused() {
        let mut clock = PlaybackClock::new();
        clock.play_from(0.0);
        clock.pause();
        clock.seek(17.0);
        assert!(!clock.is_running());
        assert_eq!(clock.position(), 17.0);
        sleep(Duration::from_millis(50));
        // Still frozen - seeking while paused shouldn't start the clock.
        assert_eq!(clock.position(), 17.0);
    }

    #[test]
    fn stop_resets_to_zero_and_not_running() {
        let mut clock = PlaybackClock::new();
        clock.play_from(30.0);
        clock.stop();
        assert!(!clock.is_running());
        assert_eq!(clock.position(), 0.0);
    }

    #[test]
    fn half_rate_advances_at_half_speed() {
        let mut clock = PlaybackClock::new();
        clock.set_rate(0.5);
        clock.play_from(10.0);
        sleep(Duration::from_millis(600));
        let pos = clock.position();
        assert!((pos - 10.3).abs() < TOL, "expected ~10.3, got {pos}");
    }

    #[test]
    fn changing_rate_mid_play_keeps_position_continuous() {
        let mut clock = PlaybackClock::new();
        clock.play_from(5.0);
        // Run for a full second first: if `set_rate` didn't bank the time
        // played so far, switching to half speed would jump the position
        // back by ~0.5s - well clear of the scheduling-jitter tolerance
        // (`TOL`) the other clock tests use for slow CI runners.
        sleep(Duration::from_millis(1000));
        let before = clock.position();
        clock.set_rate(0.5);
        let after = clock.position();
        assert!(
            (after - before).abs() < TOL,
            "jumped from {before} to {after}"
        );
        assert!(clock.is_running());
    }

    #[test]
    fn rate_change_while_paused_stays_frozen() {
        let mut clock = PlaybackClock::new();
        clock.play_from(3.0);
        clock.pause();
        let frozen = clock.position();
        clock.set_rate(0.75);
        sleep(Duration::from_millis(50));
        assert_eq!(clock.position(), frozen);
        // And the new rate applies once resumed.
        clock.resume();
        sleep(Duration::from_millis(400));
        let pos = clock.position();
        assert!(
            (pos - (frozen + 0.3)).abs() < TOL,
            "expected ~{}, got {pos}",
            frozen + 0.3
        );
    }

    #[test]
    fn seek_never_goes_negative() {
        let mut clock = PlaybackClock::new();
        clock.play_from(5.0);
        clock.seek(-10.0);
        // Use a tolerance, not exact equality: some real wall-clock time
        // elapses between seek() and position() even in a tight test, and
        // the clock is still "running" (clamped to 0.0, not stopped).
        assert!(
            clock.position() < TOL,
            "expected ~0.0, got {}",
            clock.position()
        );
    }

    // ---- open_decoder (the .m4a crash fix) ----
    //
    // Fixtures in tests/fixtures/ are generated 1-second 440 Hz sine tones
    // (22.05 kHz mono), a few KB each:
    // - tone-440hz-1s.m4a: MP4 container - crashed rodio 0.19's decoder
    // - tone-440hz-1s.mp3: the same tone as plain MP3 - worked before
    // - tone-with-video-track.mp4: a tiny video track *before* the audio
    //   track, like a music video or an .m4a with a cover-art stream

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// Plays like a 1 s, 22.05 kHz mono tone: right format, about a
    /// second of samples (MP3 framing/gapless trimming varies a little),
    /// and not silence.
    fn assert_is_the_tone(path: &Path) {
        let dec = open_decoder(path).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
        assert_eq!(dec.channels(), 1, "{}", path.display());
        assert_eq!(dec.sample_rate(), 22_050, "{}", path.display());
        let samples: Vec<i16> = dec.collect();
        let secs = samples.len() as f64 / 22_050.0;
        assert!(
            (0.9..1.2).contains(&secs),
            "{}: {secs:.3} s of audio",
            path.display()
        );
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(
            peak > 1000,
            "{}: looks silent (peak {peak})",
            path.display()
        );
    }

    #[test]
    fn open_decoder_plays_m4a() {
        assert_is_the_tone(&fixture("tone-440hz-1s.m4a"));
    }

    #[test]
    fn open_decoder_finds_the_audio_track_after_a_video_track() {
        assert_is_the_tone(&fixture("tone-with-video-track.mp4"));
    }

    /// The new decoder must not change anything for formats rodio already
    /// handled: sample-for-sample identical output, so tap timing, the
    /// waveform and seeking (decode + skip) behave exactly as before.
    #[test]
    fn open_decoder_matches_rodio_exactly_on_mp3_and_wav() {
        let wav = std::env::temp_dir().join(format!(
            "abyssal-cdg-test-decoder-{}.wav",
            std::process::id()
        ));
        {
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: 44_100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(&wav, spec).unwrap();
            for i in 0..44_100i32 {
                w.write_sample(((i * 37) % 20_000 - 10_000) as i16).unwrap();
                w.write_sample(((i * 53) % 16_000 - 8_000) as i16).unwrap();
            }
            w.finalize().unwrap();
        }
        for path in [fixture("tone-440hz-1s.mp3"), wav.clone()] {
            let theirs =
                rodio::Decoder::new(std::io::BufReader::new(File::open(&path).unwrap())).unwrap();
            let ours = open_decoder(&path).unwrap();
            assert_eq!(ours.channels(), theirs.channels(), "{}", path.display());
            assert_eq!(
                ours.sample_rate(),
                theirs.sample_rate(),
                "{}",
                path.display()
            );
            let (a, b): (Vec<i16>, Vec<i16>) = (ours.collect(), theirs.collect());
            assert_eq!(a.len(), b.len(), "{}: sample count", path.display());
            assert!(a == b, "{}: samples differ", path.display());
        }
        let _ = std::fs::remove_file(&wav);
    }

    /// Seeking in the editor is `open_decoder(..).skip_duration(pos)`.
    /// rodio's skip stops when `current_frame_len()` says 0, so the decoder
    /// must never say 0 while there's more to decode: from 0.3.5 to 0.4.6
    /// it did after every packet, so a seek skipped one packet and the song
    /// played from the start while the time showed the new position.
    #[test]
    fn skipping_into_a_file_really_skips() {
        for name in ["tone-440hz-1s.mp3", "tone-440hz-1s.m4a"] {
            let full = open_decoder(&fixture(name)).unwrap().count();
            let rest = open_decoder(&fixture(name))
                .unwrap()
                .skip_duration(Duration::from_millis(500))
                .count();
            let skipped = (full - rest) as f64 / 22_050.0;
            assert!(
                (0.49..0.51).contains(&skipped),
                "{name}: skipped {skipped:.3} s of 0.5"
            );
        }
    }

    #[test]
    fn open_decoder_reports_errors_instead_of_panicking() {
        let junk =
            std::env::temp_dir().join(format!("abyssal-cdg-test-junk-{}.m4a", std::process::id()));
        std::fs::write(&junk, b"this is not an audio file at all").unwrap();
        assert!(open_decoder(&junk).is_err());
        let _ = std::fs::remove_file(&junk);
        assert!(open_decoder(Path::new("/definitely/not/here.m4a")).is_err());
    }

    #[test]
    fn duration_probe_uses_the_audio_track() {
        for name in ["tone-440hz-1s.m4a", "tone-with-video-track.mp4"] {
            let d = probe_duration_secs(&fixture(name))
                .unwrap()
                .expect("duration");
            assert!((0.9..1.2).contains(&d), "{name}: {d}");
        }
    }

    #[test]
    fn waveform_builds_for_m4a() {
        let w = crate::waveform::build_waveform(&fixture("tone-440hz-1s.m4a")).unwrap();
        let _ = w;
    }

    /// Documents the upstream bug this module works around. If a future
    /// rodio stops panicking here, this test fails - a sign `open_decoder`
    /// could go back to `rodio::Decoder`.
    #[test]
    fn rodio_0_19_decoder_still_panics_on_mp4_containers() {
        let path = fixture("tone-440hz-1s.m4a");
        let result = std::panic::catch_unwind(|| {
            rodio::Decoder::new(std::io::BufReader::new(File::open(&path).unwrap())).is_ok()
        });
        assert!(
            result.is_err(),
            "rodio no longer panics on .m4a - see open_decoder's docs"
        );
    }
}
