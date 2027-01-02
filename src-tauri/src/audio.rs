use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::HeapRb;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Downmix interleaved multi-channel audio to mono and linearly resample to `dst_rate`.
/// Clamps non-finite or out-of-range samples to [-1.0, 1.0].
pub fn resample_and_downmix(
    samples: &[f32],
    channels: usize,
    src_rate: u32,
    dst_rate: u32,
) -> Result<Vec<f32>, String> {
    if channels == 0 {
        return Err("channels must be >= 1".to_string());
    }
    if src_rate == 0 || dst_rate == 0 {
        return Err("sample rate must be >= 1".to_string());
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }

    let frame_count = samples.len() / channels;
    if frame_count == 0 {
        return Ok(Vec::new());
    }

    let sanitize = |v: f32| -> f32 {
        if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };

    // Fast path when already mono and at target sample rate
    if channels == 1 && src_rate == dst_rate {
        return Ok(samples.iter().copied().map(sanitize).collect());
    }

    // Downmix to mono
    let mut mono = Vec::with_capacity(frame_count);
    let inv_ch = 1.0 / channels as f32;
    for frame in samples.chunks_exact(channels) {
        let sum: f32 = frame.iter().copied().map(sanitize).sum();
        mono.push((sum * inv_ch).clamp(-1.0, 1.0));
    }

    if src_rate == dst_rate {
        return Ok(mono);
    }

    let out_len = ((frame_count as f64) * (dst_rate as f64) / (src_rate as f64)).round() as usize;
    if out_len == 0 {
        return Ok(Vec::new());
    }

    let ratio = src_rate as f64 / dst_rate as f64;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let s0 = mono[idx.min(mono.len() - 1)];
        let s1 = mono[(idx + 1).min(mono.len() - 1)];
        out.push((s0 + (s1 - s0) * frac).clamp(-1.0, 1.0));
    }

    Ok(out)
}

/// Compute normalized RMS level in [0.0, 1.0].
pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples
        .iter()
        .filter(|s| s.is_finite())
        .map(|s| s * s)
        .sum();
    (sum_sq / samples.len() as f32).sqrt().clamp(0.0, 1.0)
}

/// List available microphone device names.
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    devices
        .filter_map(|d| d.name().ok())
        .collect()
}

pub struct AudioCaptureHandle {
    running: Arc<AtomicBool>,
    stop_tx: std::sync::mpsc::Sender<()>,
}

impl Drop for AudioCaptureHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        let _ = self.stop_tx.send(());
    }
}

/// Start capturing audio from `preferred_device` (or default) into a lock-free ring buffer.
/// The cpal audio callback performs ZERO heap allocations.
pub fn start_capture(
    preferred_device: Option<&str>,
    on_chunk: impl FnMut(&[f32], f32) + Send + 'static,
) -> Result<AudioCaptureHandle, String> {
    let preferred = preferred_device.map(|s| s.to_string());
    let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    let running = Arc::new(AtomicBool::new(true));
    let running_cb = Arc::clone(&running);
    let running_worker = Arc::clone(&running);

    // Own the cpal::Stream on a dedicated control thread so AudioCaptureHandle is Send + Sync
    std::thread::spawn(move || {
        let host = cpal::default_host();
        let device = match preferred.as_deref() {
            Some(name) if !name.is_empty() && name != "default" => host
                .input_devices()
                .ok()
                .and_then(|mut devs| devs.find(|d| d.name().ok().as_deref() == Some(name)))
                .or_else(|| host.default_input_device()),
            _ => host.default_input_device(),
        };
        let Some(device) = device else {
            let _ = init_tx.send(Err("No microphone input device found".to_string()));
            return;
        };

        let config = match device.default_input_config() {
            Ok(c) => c,
            Err(e) => {
                let _ = init_tx.send(Err(format!("Failed to get default input config: {e}")));
                return;
            }
        };

        let channels = config.channels() as usize;
        let src_rate = config.sample_rate().0;

        let rb = HeapRb::<f32>::new((src_rate as usize) * channels * 4);
        let (mut prod, mut cons) = rb.split();

        let err_fn = |err| {
            eprintln!("cpal input stream error: {err}");
        };

        let stream_res = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.into(),
                move |data: &[f32], _| {
                    if !running_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    let _ = prod.push_slice(data);
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.into(),
                move |data: &[i16], _| {
                    if !running_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    for &s in data {
                        let _ = prod.try_push(s as f32 / i16::MAX as f32);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                &config.into(),
                move |data: &[u16], _| {
                    if !running_cb.load(Ordering::Relaxed) {
                        return;
                    }
                    for &s in data {
                        let f = (s as f32 / u16::MAX as f32) * 2.0 - 1.0;
                        let _ = prod.try_push(f);
                    }
                },
                err_fn,
                None,
            ),
            fmt => {
                let _ = init_tx.send(Err(format!("Unsupported sample format: {fmt:?}")));
                return;
            }
        };

        let stream = match stream_res {
            Ok(s) => s,
            Err(e) => {
                let _ = init_tx.send(Err(format!("Failed to build audio stream: {e}")));
                return;
            }
        };

        if let Err(e) = stream.play() {
            let _ = init_tx.send(Err(format!("Failed to start audio stream: {e}")));
            return;
        }

        let _ = init_tx.send(Ok(()));

        // Consumer thread handles resampling & callback outside the real-time audio thread
        let consumer = std::thread::spawn(move || {
            let mut on_chunk = on_chunk;
            let frame_chunk = ((src_rate as usize) / 20) * channels;
            let mut raw_buf = vec![0.0f32; frame_chunk.max(channels)];
            while running_worker.load(Ordering::Relaxed) {
                let n = cons.pop_slice(&mut raw_buf);
                if n >= channels {
                    let aligned = (n / channels) * channels;
                    if let Ok(resampled) =
                        resample_and_downmix(&raw_buf[..aligned], channels, src_rate, TARGET_SAMPLE_RATE)
                    {
                        if !resampled.is_empty() {
                            let rms = compute_rms(&resampled);
                            on_chunk(&resampled, rms);
                        }
                    }
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
            loop {
                let n = cons.pop_slice(&mut raw_buf);
                if n < channels {
                    break;
                }
                let aligned = (n / channels) * channels;
                if let Ok(resampled) =
                    resample_and_downmix(&raw_buf[..aligned], channels, src_rate, TARGET_SAMPLE_RATE)
                {
                    if !resampled.is_empty() {
                        let rms = compute_rms(&resampled);
                        on_chunk(&resampled, rms);
                    }
                }
            }
        });

        let _ = stop_rx.recv();
        let _ = stream.pause();
        drop(stream);
        let _ = consumer.join();
    });

    init_rx
        .recv()
        .map_err(|_| "Audio capture thread exited unexpectedly".to_string())??;

    Ok(AudioCaptureHandle { running, stop_tx })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_resample_48k_stereo_to_16k_mono() {
        // 4800 stereo frames (0.1s at 48kHz) -> 1600 mono frames at 16kHz
        let mut stereo = Vec::with_capacity(4800 * 2);
        for i in 0..4800 {
            let val = (i as f32 * 0.01).sin() * 0.5;
            stereo.push(val);
            stereo.push(val);
        }
        let out = resample_and_downmix(&stereo, 2, 48_000, 16_000).unwrap();
        assert_eq!(out.len(), 1600);
        assert!(out.iter().all(|&s| s >= -1.0 && s <= 1.0));
    }

    #[test]
    fn positive_resample_44100_to_16000() {
        let mono = vec![0.25f32; 44_100];
        let out = resample_and_downmix(&mono, 1, 44_100, 16_000).unwrap();
        assert_eq!(out.len(), 16_000);
        assert!((out[100] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn positive_rms_constant_signal() {
        let buf = vec![0.5f32; 160];
        assert!((compute_rms(&buf) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn negative_invalid_channels_and_sample_rate() {
        assert!(resample_and_downmix(&[0.1, 0.2], 0, 16_000, 16_000).is_err());
        assert!(resample_and_downmix(&[0.1, 0.2], 1, 0, 16_000).is_err());
        assert!(resample_and_downmix(&[0.1, 0.2], 1, 16_000, 0).is_err());
    }

    #[test]
    fn negative_empty_and_nan_clamping() {
        assert!(resample_and_downmix(&[], 1, 16_000, 16_000).unwrap().is_empty());
        assert_eq!(compute_rms(&[]), 0.0);

        let dirty = vec![f32::NAN, f32::INFINITY, 5.0, -5.0];
        let clean = resample_and_downmix(&dirty, 1, 16_000, 16_000).unwrap();
        assert_eq!(clean, vec![0.0, 0.0, 1.0, -1.0]);
    }
}
