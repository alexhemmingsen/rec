//! The sound track: your voice while the microphone is on, silence while
//! it's off.
//!
//! A recording with sound has one mono 48 kHz track, written without gaps
//! from the video's first frame to Stop, which every platform's encoder
//! wants. A pump thread fills it in real time, [`LATENCY`] behind the
//! clock so the microphone's samples are in before their place in the
//! track is written. The microphone's samples are placed by when they
//! arrive, so the voice stays in step with the picture however long the
//! device takes to start.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Samples per second of the track.
pub const SAMPLE_RATE: u32 = 48_000;
/// How far (seconds) the track is written behind the clock.
pub const LATENCY: f64 = 0.15;
/// How often the pump writes.
const TICK: Duration = Duration::from_millis(20);
/// When the microphone's samples drift further than this (frames) from where
/// their arrival says they belong, they're put back in place.
const RESYNC_FRAMES: u64 = SAMPLE_RATE as u64 / 10;

/// Frames in `secs` seconds.
pub(crate) fn frames(secs: f64) -> u64 {
    if secs.is_finite() && secs > 0.0 {
        (secs * SAMPLE_RATE as f64).round() as u64
    } else {
        0
    }
}

/// Seconds since the track's start (the video's first frame), or `None`
/// before the video has started.
pub(crate) type Clock = Arc<dyn Fn() -> Option<f64> + Send + Sync>;

/// Where the track goes: each platform's encoder.
pub(crate) trait AudioOut: Send + 'static {
    /// Write mono samples that start `position` frames into the track.
    /// `Ok(false)` means "not ready": the same samples come again later.
    fn write(&mut self, samples: &[f32], position: u64) -> Result<bool, String>;
}

/// Microphone samples waiting for their place in the track.
#[derive(Debug, Default)]
pub(crate) struct MicBuffer {
    samples: VecDeque<f32>,
    /// Track position (frames) of the first buffered sample.
    start: u64,
}

impl MicBuffer {
    /// Add mono 48 kHz samples that arrived when the track was at `now`
    /// (frames): the last of them belongs just before `now`.
    pub fn push(&mut self, samples: &[f32], now: u64) {
        let placed = now.saturating_sub(samples.len() as u64);
        if self.samples.is_empty() {
            self.start = placed;
        } else {
            let expected = self.start + self.samples.len() as u64;
            if placed > expected + RESYNC_FRAMES {
                // The device stalled: the gap stays silent.
                let gap = (placed - expected) as usize;
                self.samples.extend(std::iter::repeat_n(0.0, gap));
            } else if placed + RESYNC_FRAMES < expected {
                // More samples than time passed (the device's clock runs
                // fast): drop the oldest so the newest land where they belong.
                let excess = (expected - placed) as usize;
                if excess >= self.samples.len() {
                    self.samples.clear();
                    self.start = placed;
                } else {
                    self.samples.drain(..excess);
                }
            }
        }
        self.samples.extend(samples);
    }

    /// Exactly `count` samples for the track from `position` on: the
    /// microphone's where it has them, silence elsewhere. Samples for
    /// positions already written are dropped.
    pub fn take(&mut self, position: u64, count: usize, out: &mut Vec<f32>) {
        let end = position + count as u64;
        let mut p = position;
        if !self.samples.is_empty() && self.start < p {
            let late = ((p - self.start) as usize).min(self.samples.len());
            self.samples.drain(..late);
            self.start += late as u64;
        }
        while p < end {
            if self.samples.is_empty() {
                out.extend(std::iter::repeat_n(0.0, (end - p) as usize));
                break;
            }
            if self.start > p {
                let n = (self.start - p).min(end - p);
                out.extend(std::iter::repeat_n(0.0, n as usize));
                p += n;
                continue;
            }
            let n = (self.samples.len() as u64).min(end - p) as usize;
            out.extend(self.samples.drain(..n));
            self.start += n as u64;
            p += n as u64;
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.samples.len()
    }
}

/// Turns a device's interleaved samples (any rate, any number of channels)
/// into mono 48 kHz: channels are averaged, the rate converted by linear
/// interpolation. Keeps its place between calls. (On Linux, GStreamer does
/// this itself.)
#[cfg(any(target_os = "macos", windows, test))]
#[derive(Debug)]
pub(crate) struct Resampler {
    channels: usize,
    /// Input frames per output frame.
    step: f64,
    /// Where the next output sample is, in input frames from the start of
    /// the next chunk (-1 is the last frame of the previous chunk).
    pos: f64,
    prev: f32,
    mono: Vec<f32>,
}

#[cfg(any(target_os = "macos", windows, test))]
impl Resampler {
    pub fn new(rate: u32, channels: u16) -> Self {
        Resampler {
            channels: (channels as usize).max(1),
            step: rate.max(1) as f64 / SAMPLE_RATE as f64,
            pos: 0.0,
            prev: 0.0,
            mono: Vec::new(),
        }
    }

    /// Convert one chunk, appending the result to `out`.
    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        self.mono.clear();
        let channels = self.channels;
        self.mono.extend(
            interleaved
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
        if self.mono.is_empty() {
            return;
        }
        if (self.step - 1.0).abs() < f64::EPSILON {
            out.extend_from_slice(&self.mono);
            return;
        }
        let n = self.mono.len();
        let at = |i: isize, prev: f32, mono: &[f32]| if i < 0 { prev } else { mono[i as usize] };
        loop {
            let i = self.pos.floor() as isize;
            if i + 1 >= n as isize {
                break;
            }
            let frac = (self.pos - i as f64) as f32;
            let a = at(i, self.prev, &self.mono);
            let b = self.mono[(i + 1) as usize];
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= n as f64;
        self.prev = self.mono[n - 1];
    }
}

/// Lets a microphone hand its samples to the track.
#[derive(Clone)]
pub(crate) struct MicInput {
    buffer: Arc<Mutex<MicBuffer>>,
    clock: Clock,
}

impl MicInput {
    /// Mono 48 kHz samples that just arrived. Dropped before the video has
    /// started.
    pub fn push(&self, mono: &[f32]) {
        let Some(now) = (self.clock)() else { return };
        if let Ok(mut buffer) = self.buffer.lock() {
            buffer.push(mono, frames(now));
        }
    }
}

/// A recording's sound track, being written.
pub(crate) struct AudioTrack {
    buffer: Arc<Mutex<MicBuffer>>,
    clock: Clock,
    /// Set to the track's last position (frames) to stop the pump.
    end: Arc<Mutex<Option<u64>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), String>>>,
    /// Keeps the microphone running; dropping it stops it.
    mic: Option<Box<dyn Send>>,
}

impl AudioTrack {
    /// Start writing silence to `out` as soon as `clock` starts.
    pub fn start(clock: Clock, mut out: Box<dyn AudioOut>) -> AudioTrack {
        let buffer = Arc::new(Mutex::new(MicBuffer::default()));
        let end = Arc::new(Mutex::new(None::<u64>));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (buffer, clock, end, stop) =
                (buffer.clone(), clock.clone(), end.clone(), stop.clone());
            std::thread::Builder::new()
                .name("rec-audio".into())
                .spawn(move || pump(&buffer, &clock, &end, &stop, out.as_mut()))
                .map_err(|e| log::error!("cannot start the sound track: {e}"))
                .ok()
        };
        AudioTrack {
            buffer,
            clock,
            end,
            stop,
            thread,
            mic: None,
        }
    }

    /// Where a microphone puts its samples.
    pub fn mic_input(&self) -> MicInput {
        MicInput {
            buffer: self.buffer.clone(),
            clock: self.clock.clone(),
        }
    }

    pub fn mic_on(&self) -> bool {
        self.mic.is_some()
    }

    /// Keep `mic` running (it feeds [`Self::mic_input`]), or stop the one
    /// running with `None`. What it already sent still goes in the track.
    pub fn set_mic(&mut self, mic: Option<Box<dyn Send>>) {
        self.mic = mic;
    }

    /// Write the track up to `end_secs` (seconds from its start), then stop.
    /// `None` stops without writing more (the recording is thrown away).
    pub fn finish(mut self, end_secs: Option<f64>) -> Result<(), String> {
        self.mic = None;
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        if let Ok(mut end) = self.end.lock() {
            *end = end_secs.map(frames);
        }
        self.stop.store(true, Ordering::SeqCst);
        thread
            .join()
            .unwrap_or_else(|_| Err("the sound track stopped unexpectedly".into()))
    }
}

impl Drop for AudioTrack {
    fn drop(&mut self) {
        self.mic = None;
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The pump: every tick, write the track up to [`LATENCY`] behind the
/// clock; when stopped, up to the end and no further.
fn pump(
    buffer: &Mutex<MicBuffer>,
    clock: &Clock,
    end: &Mutex<Option<u64>>,
    stop: &AtomicBool,
    out: &mut dyn AudioOut,
) -> Result<(), String> {
    let mut written = 0u64;
    // Taken from the buffer but not accepted by the encoder yet; they start
    // at `written`.
    let mut pending: Vec<f32> = Vec::new();
    let mut busy_ticks = 0u32;
    loop {
        let stopping = stop.load(Ordering::SeqCst);
        let target = if stopping {
            match *end.lock().map_err(|_| "sound track state poisoned")? {
                Some(end) => end,
                None => return Ok(()),
            }
        } else {
            clock().map_or(0, |now| frames(now - LATENCY))
        };
        let next = written + pending.len() as u64;
        if target > next {
            let mut buffer = buffer.lock().map_err(|_| "sound track state poisoned")?;
            buffer.take(next, (target - next) as usize, &mut pending);
        }
        if !pending.is_empty() {
            if out.write(&pending, written)? {
                written += pending.len() as u64;
                pending.clear();
                busy_ticks = 0;
            } else {
                busy_ticks += 1;
            }
        }
        if stopping && (pending.is_empty() || busy_ticks > 100) {
            if !pending.is_empty() {
                log::warn!("the encoder never took the end of the sound track");
            }
            return Ok(());
        }
        std::thread::sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_and_never_go_negative() {
        assert_eq!(frames(1.0), 48_000);
        assert_eq!(frames(0.5), 24_000);
        assert_eq!(frames(-1.0), 0);
        assert_eq!(frames(f64::NAN), 0);
    }

    #[test]
    fn silence_until_the_mic_has_samples() {
        let mut b = MicBuffer::default();
        let mut out = Vec::new();
        b.take(0, 100, &mut out);
        assert_eq!(out, vec![0.0; 100]);
    }

    #[test]
    fn mic_samples_land_where_they_arrived() {
        let mut b = MicBuffer::default();
        // Ten samples arriving when the track is at 110: they belong at 100..110.
        b.push(&[1.0; 10], 110);
        let mut out = Vec::new();
        b.take(90, 30, &mut out);
        assert_eq!(&out[..10], &[0.0; 10], "silence before the mic started");
        assert_eq!(&out[10..20], &[1.0; 10]);
        assert_eq!(&out[20..], &[0.0; 10], "silence after its last sample");
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn contiguous_chunks_stay_contiguous() {
        let mut b = MicBuffer::default();
        b.push(&[1.0; 480], 1_000);
        b.push(&[2.0; 480], 1_480 + 3); // a little jitter
        let mut out = Vec::new();
        b.take(520, 960, &mut out);
        assert_eq!(&out[..480], &[1.0; 480]);
        assert_eq!(&out[480..], &[2.0; 480]);
    }

    #[test]
    fn samples_for_positions_already_written_are_dropped() {
        let mut b = MicBuffer::default();
        b.push(&[1.0; 100], 100); // belongs at 0..100
        let mut out = Vec::new();
        b.take(60, 20, &mut out);
        assert_eq!(out, vec![1.0; 20]);
        assert_eq!(b.len(), 20, "60 dropped, 20 taken, 20 left");
    }

    #[test]
    fn a_stalled_device_leaves_a_silent_gap() {
        let mut b = MicBuffer::default();
        b.push(&[1.0; 100], 100);
        // The next chunk arrives a second late.
        b.push(&[2.0; 100], 100 + SAMPLE_RATE as u64 + 100);
        let mut out = Vec::new();
        b.take(0, 100 + SAMPLE_RATE as usize + 100, &mut out);
        assert_eq!(&out[..100], &[1.0; 100]);
        assert!(
            out[100..100 + SAMPLE_RATE as usize]
                .iter()
                .all(|s| *s == 0.0)
        );
        assert_eq!(&out[100 + SAMPLE_RATE as usize..], &[2.0; 100]);
    }

    #[test]
    fn a_fast_device_is_pulled_back_into_place() {
        let mut b = MicBuffer::default();
        b.push(&vec![1.0; 10_000], 10_000); // 0..10000
        // 10 000 more arrive with the clock only 2 000 frames on.
        b.push(&vec![2.0; 10_000], 12_000);
        let mut out = Vec::new();
        b.take(0, 12_000, &mut out);
        assert_eq!(out.len(), 12_000);
        assert_eq!(
            *out.last().unwrap(),
            2.0,
            "the newest sample is at the clock"
        );
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn take_always_returns_exactly_count_samples() {
        let mut b = MicBuffer::default();
        b.push(&[1.0; 50], 1_000);
        for (pos, count) in [(0, 10), (10, 2_000), (2_010, 0), (2_010, 7)] {
            let mut out = Vec::new();
            b.take(pos, count, &mut out);
            assert_eq!(out.len(), count);
        }
    }

    #[test]
    fn resampler_passes_48k_mono_through() {
        let mut r = Resampler::new(48_000, 1);
        let mut out = Vec::new();
        r.process(&[0.1, 0.2, 0.3], &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn resampler_averages_channels() {
        let mut r = Resampler::new(48_000, 2);
        let mut out = Vec::new();
        r.process(&[1.0, 0.0, 0.5, 0.5], &mut out);
        assert_eq!(out, vec![0.5, 0.5]);
    }

    #[test]
    fn resampler_converts_the_rate_across_chunks() {
        // One second of 44.1 kHz in uneven chunks gives about one second at 48 kHz.
        let mut r = Resampler::new(44_100, 1);
        let mut out = Vec::new();
        let input: Vec<f32> = (0..44_100).map(|i| i as f32 / 44_100.0).collect();
        for chunk in input.chunks(441 + 7) {
            r.process(chunk, &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
        // A ramp stays a ramp: no jumps at chunk edges.
        let max_step = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(max_step < 2.0 / 44_100.0, "{max_step}");
    }

    #[test]
    fn resampler_upsamples_lower_rates() {
        let mut r = Resampler::new(16_000, 1);
        let mut out = Vec::new();
        r.process(&vec![0.25; 1_600], &mut out);
        assert!((out.len() as i64 - 4_800).abs() <= 3, "{}", out.len());
        assert!(out.iter().all(|s| (*s - 0.25).abs() < 1e-6));
    }

    /// Collects what the pump writes.
    struct Collect(Arc<Mutex<Vec<(u64, usize)>>>);
    impl AudioOut for Collect {
        fn write(&mut self, samples: &[f32], position: u64) -> Result<bool, String> {
            self.0.lock().unwrap().push((position, samples.len()));
            Ok(true)
        }
    }

    #[test]
    fn the_pump_writes_a_gapless_track_up_to_the_end() {
        let start = std::time::Instant::now();
        let clock: Clock = Arc::new(move || Some(start.elapsed().as_secs_f64()));
        let writes = Arc::new(Mutex::new(Vec::new()));
        let track = AudioTrack::start(clock, Box::new(Collect(writes.clone())));
        std::thread::sleep(Duration::from_millis(300));
        track.finish(Some(0.5)).unwrap();
        let writes = writes.lock().unwrap();
        let mut next = 0;
        for &(position, len) in writes.iter() {
            assert_eq!(position, next, "no gaps or overlaps");
            next += len as u64;
        }
        assert_eq!(next, frames(0.5));
    }

    #[test]
    fn the_pump_waits_for_the_video_to_start() {
        let clock: Clock = Arc::new(|| None);
        let writes = Arc::new(Mutex::new(Vec::new()));
        let track = AudioTrack::start(clock, Box::new(Collect(writes.clone())));
        std::thread::sleep(Duration::from_millis(100));
        assert!(writes.lock().unwrap().is_empty());
        track.finish(None).unwrap();
        assert!(writes.lock().unwrap().is_empty());
    }
}
