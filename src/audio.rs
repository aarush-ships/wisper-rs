//! Bounded microphone capture (cpal), incremental 16 kHz mono resampler,
//! live RMS level meter, VAD trimming, and pure-Rust PCM16 WAV encoder.

use crate::pipeline::trim_silence;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub const TARGET_SAMPLE_RATE: usize = 16_000;
/// 60s at 16 kHz mono f32 = 3.66 MiB max RAM.
pub const MAX_RECORD_SECS: usize = 60;
pub const MAX_MONO_SAMPLES: usize = TARGET_SAMPLE_RATE * MAX_RECORD_SECS;

/// Incremental linear resampler preserving phase across audio callbacks.
#[derive(Debug, Clone)]
pub struct StreamResampler {
    ratio: f64,
    pos: f64,
    prev_sample: Option<f32>,
}

impl StreamResampler {
    pub fn new(input_rate: usize, target_rate: usize) -> Self {
        let ratio = if input_rate == 0 || target_rate == 0 {
            0.0
        } else {
            input_rate as f64 / target_rate as f64
        };
        Self {
            ratio,
            pos: 0.0,
            prev_sample: None,
        }
    }

    pub fn push_mono(&mut self, input: &[f32], out: &mut Vec<f32>, max_samples: usize) -> bool {
        if input.is_empty() || self.ratio <= 0.0 {
            return false;
        }
        let mut overflowed = false;
        let len_f = input.len() as f64;

        while self.pos < len_f {
            if out.len() >= max_samples {
                overflowed = true;
                break;
            }
            let sample = if self.pos < 0.0 {
                let prev = self.prev_sample.unwrap_or(input[0]);
                let frac = (self.pos + 1.0) as f32;
                prev + (input[0] - prev) * frac
            } else {
                let idx = self.pos.floor() as usize;
                let frac = (self.pos - idx as f64) as f32;
                let a = input[idx];
                let b = if idx + 1 < input.len() {
                    input[idx + 1]
                } else {
                    a
                };
                a + (b - a) * frac
            };
            out.push(sample);
            self.pos += self.ratio;
        }

        self.prev_sample = input.last().copied();
        self.pos -= len_f;
        overflowed
    }
}

pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    if rms.is_finite() {
        rms.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn fill_mono_scratch<T: Copy>(
    interleaved: &[T],
    channels: usize,
    out: &mut Vec<f32>,
    to_f32: impl Fn(T) -> f32,
) {
    out.clear();
    if channels == 0 || interleaved.is_empty() {
        return;
    }
    for frame in interleaved.chunks(channels) {
        let sum: f32 = frame.iter().map(|&s| to_f32(s)).sum();
        out.push(sum / frame.len() as f32);
    }
}

/// Encodes 16 kHz mono f32 samples (-1.0..=1.0) into standard 44-byte header PCM16 WAV.
pub fn encode_wav_16khz_mono(samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36_u32.saturating_add(data_bytes);
    let sample_rate = TARGET_SAMPLE_RATE as u32;
    let byte_rate = sample_rate * 2;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes()); // PCM fmt chunk size
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM format tag
    wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16_u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for &sample in samples {
        let clamped = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let pcm = (clamped * i16::MAX as f32).round() as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

struct CaptureInner {
    samples: Vec<f32>,
    mono_scratch: Vec<f32>,
    resampler: StreamResampler,
}

struct CaptureShared {
    inner: Mutex<CaptureInner>,
    rms_bits: AtomicU32,
    overflowed: AtomicBool,
    stream_error: Mutex<Option<String>>,
}

impl CaptureShared {
    fn new(input_rate: usize) -> Self {
        Self {
            inner: Mutex::new(CaptureInner {
                samples: Vec::with_capacity(TARGET_SAMPLE_RATE * 10),
                mono_scratch: Vec::with_capacity(4096),
                resampler: StreamResampler::new(input_rate, TARGET_SAMPLE_RATE),
            }),
            rms_bits: AtomicU32::new(0.0_f32.to_bits()),
            overflowed: AtomicBool::new(false),
            stream_error: Mutex::new(None),
        }
    }

    fn ingest_interleaved<T: Copy>(&self, data: &[T], channels: usize, to_f32: impl Fn(T) -> f32) {
        if let Ok(mut guard) = self.inner.try_lock() {
            let CaptureInner {
                samples,
                mono_scratch,
                resampler,
            } = &mut *guard;
            fill_mono_scratch(data, channels, mono_scratch, to_f32);
            let rms = compute_rms(mono_scratch);
            self.rms_bits.store(rms.to_bits(), Ordering::Relaxed);
            if resampler.push_mono(mono_scratch, samples, MAX_MONO_SAMPLES) {
                self.overflowed.store(true, Ordering::Relaxed);
            }
        }
    }

    fn set_error(&self, err: String) {
        if let Ok(mut slot) = self.stream_error.lock() {
            if slot.is_none() {
                *slot = Some(err);
            }
        }
    }
}

/// Active microphone recording session kept on the main thread.
pub struct AudioRecorder {
    stream: Option<Stream>,
    shared: Arc<CaptureShared>,
}

impl AudioRecorder {
    pub fn start() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "No default microphone input device found.".to_string())?;
        let supported = device
            .default_input_config()
            .map_err(|e| format!("Failed to read microphone config: {e}"))?;

        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();
        if config.sample_rate.0 == 0 || config.channels == 0 {
            return Err(
                "Microphone reported invalid sample rate or channel count (0).".to_string(),
            );
        }
        let channels = config.channels as usize;
        let shared = Arc::new(CaptureShared::new(config.sample_rate.0 as usize));

        let stream = build_capture_stream(&device, &config, sample_format, channels, &shared)?;
        stream
            .play()
            .map_err(|e| format!("Failed to start microphone stream: {e}"))?;

        Ok(Self {
            stream: Some(stream),
            shared,
        })
    }

    pub fn live_rms(&self) -> f32 {
        f32::from_bits(self.shared.rms_bits.load(Ordering::Relaxed))
    }

    pub fn overflowed(&self) -> bool {
        self.shared.overflowed.load(Ordering::Relaxed)
    }

    pub fn take_error(&self) -> Option<String> {
        self.shared
            .stream_error
            .lock()
            .ok()
            .and_then(|mut g| g.take())
    }

    pub fn stop_and_prepare(mut self, vad_threshold: f32) -> Result<Vec<f32>, String> {
        drop(self.stream.take());
        if let Some(err) = self.take_error() {
            return Err(format!("Microphone error during capture: {err}"));
        }
        let guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Audio capture buffer lock poisoned.".to_string())?;
        let trimmed = trim_silence(&guard.samples, TARGET_SAMPLE_RATE, vad_threshold);
        Ok(trimmed.to_vec())
    }
}

fn build_capture_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    format: SampleFormat,
    channels: usize,
    shared: &Arc<CaptureShared>,
) -> Result<Stream, String> {
    let err_shared = Arc::clone(shared);
    let err_fn = move |err: cpal::StreamError| err_shared.set_error(err.to_string());

    match format {
        SampleFormat::F32 => {
            let s = Arc::clone(shared);
            device.build_input_stream(
                config,
                move |data: &[f32], _| s.ingest_interleaved(data, channels, |v| v),
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let s = Arc::clone(shared);
            device.build_input_stream(
                config,
                move |data: &[i16], _| {
                    s.ingest_interleaved(data, channels, |v| v as f32 / 32_768.0)
                },
                err_fn,
                None,
            )
        }
        SampleFormat::U16 => {
            let s = Arc::clone(shared);
            device.build_input_stream(
                config,
                move |data: &[u16], _| {
                    s.ingest_interleaved(data, channels, |v| (v as f32 - 32_768.0) / 32_768.0)
                },
                err_fn,
                None,
            )
        }
        other => return Err(format!("Unsupported microphone sample format: {other:?}")),
    }
    .map_err(|e| format!("Failed to open microphone input stream: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_averages_stereo_channels() {
        let stereo = [1.0_f32, -1.0, 0.5, 0.25];
        let mut mono = Vec::new();
        fill_mono_scratch(&stereo, 2, &mut mono, |v| v);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.0).abs() < 1e-6);
        assert!((mono[1] - 0.375).abs() < 1e-6);
    }

    #[test]
    fn stream_resampler_converts_48k_and_441k_to_16k_and_guards_zero_rate() {
        let mut r48 = StreamResampler::new(48_000, 16_000);
        let mut out48 = Vec::new();
        r48.push_mono(&vec![0.4_f32; 48_000], &mut out48, MAX_MONO_SAMPLES);
        assert_eq!(out48.len(), 16_000);
        assert!((out48[8_000] - 0.4).abs() < 1e-5);

        let mut r441 = StreamResampler::new(44_100, 16_000);
        let mut out441 = Vec::new();
        r441.push_mono(&vec![0.25_f32; 44_100], &mut out441, MAX_MONO_SAMPLES);
        assert!((out441.len() as isize - 16_000).abs() <= 1);
        assert!((out441[500] - 0.25).abs() < 1e-5);

        let mut r_zero = StreamResampler::new(0, 16_000);
        let mut out_zero = Vec::new();
        assert!(!r_zero.push_mono(&[0.5; 10], &mut out_zero, 100));
        assert!(out_zero.is_empty());
    }

    #[test]
    fn stream_resampler_enforces_max_sample_cap() {
        let mut r = StreamResampler::new(48_000, 16_000);
        let mut out = Vec::new();
        let chunk = vec![0.5_f32; 480];
        assert!(!r.push_mono(&chunk, &mut out, 200));
        assert_eq!(out.len(), 160);
        assert!(r.push_mono(&chunk, &mut out, 200));
        assert_eq!(out.len(), 200);
        assert!(out.iter().all(|&s| (s - 0.5).abs() < 1e-5));
    }

    #[test]
    fn wav_encoder_writes_exact_pcm16_16khz_header() {
        let samples = [0.0_f32, 1.0, -1.0, f32::NAN];
        let wav = encode_wav_16khz_mono(&samples);
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 44);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[16..20].try_into().unwrap()), 16);
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 32_000);
        assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
        assert_eq!(i16::from_le_bytes(wav[44..46].try_into().unwrap()), 0);
        assert_eq!(
            i16::from_le_bytes(wav[46..48].try_into().unwrap()),
            i16::MAX
        );
        assert_eq!(
            i16::from_le_bytes(wav[48..50].try_into().unwrap()),
            -i16::MAX
        );
        assert_eq!(i16::from_le_bytes(wav[50..52].try_into().unwrap()), 0);
    }

    #[test]
    fn compute_rms_clamps_and_sanitizes_nan() {
        assert_eq!(compute_rms(&[]), 0.0);
        assert!((compute_rms(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
        assert_eq!(compute_rms(&[3.0, 3.0]), 1.0);
        assert_eq!(compute_rms(&[f32::NAN, 0.5]), 0.0);
    }
}
