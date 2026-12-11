//! Hold-to-talk: mic → transcribe-rs (ORT/CoreML on Apple) → Needle tool calls.

use std::sync::{Arc, Mutex};
use std::thread;

use winit::event_loop::EventLoopProxy;

use crate::cmds;

#[derive(Debug, Clone)]
pub enum Event {
    Status(String),
    Heard {
        text: String,
        via: String,
        calls: Vec<cmds::Call>,
    },
    Fail(String),
}

pub struct Mic {
    #[cfg(feature = "voice")]
    _stream: cpal::Stream,
    buf: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    channels: u16,
}

pub fn start_mic() -> Result<Mic, String> {
    #[cfg(feature = "voice")]
    {
        start_mic_inner()
    }
    #[cfg(not(feature = "voice"))]
    {
        Err("rebuild with --features voice for the microphone".into())
    }
}

#[cfg(feature = "voice")]
fn start_mic_inner() -> Result<Mic, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "no microphone".to_string())?;
    let config = device
        .default_input_config()
        .map_err(|e| format!("mic config: {e}"))?;
    let rate = config.sample_rate().0;
    let channels = config.channels();
    let buf = Arc::new(Mutex::new(Vec::new()));
    let samples = buf.clone();
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => build_stream::<f32>(&device, &config.into(), samples)?,
        cpal::SampleFormat::I16 => build_stream::<i16>(&device, &config.into(), samples)?,
        cpal::SampleFormat::U16 => build_stream::<u16>(&device, &config.into(), samples)?,
        other => return Err(format!("mic format {other}")),
    };
    stream.play().map_err(|e| format!("mic play: {e}"))?;
    Ok(Mic {
        _stream: stream,
        buf,
        rate,
        channels,
    })
}

/// Convert cpal samples to f32 without pulling dasp.
#[cfg(feature = "voice")]
mod convert {
    pub trait ToF32 {
        fn to_f32(self) -> f32;
    }
    impl ToF32 for f32 {
        fn to_f32(self) -> f32 {
            self
        }
    }
    impl ToF32 for i16 {
        fn to_f32(self) -> f32 {
            self as f32 / i16::MAX as f32
        }
    }
    impl ToF32 for u16 {
        fn to_f32(self) -> f32 {
            (self as f32 / u16::MAX as f32) * 2.0 - 1.0
        }
    }
}

#[cfg(feature = "voice")]
fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buf: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, String>
where
    T: cpal::Sample + cpal::SizedSample + Copy,
    T: convert::ToF32,
{
    use cpal::traits::DeviceTrait;
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                if let Ok(mut b) = buf.lock() {
                    b.extend(data.iter().copied().map(convert::ToF32::to_f32));
                }
            },
            |e| log::error!("mic: {e}"),
            None,
        )
        .map_err(|e| format!("mic stream: {e}"))
}

pub fn finish(mic: Mic, proxy: EventLoopProxy<crate::Event>) {
    let raw = mic.buf.lock().map(|b| b.clone()).unwrap_or_default();
    let rate = mic.rate;
    let channels = mic.channels;
    drop(mic);
    thread::spawn(move || {
        let send = |event: Event| {
            let _ = proxy.send_event(crate::Event::Voice(event));
        };
        send(Event::Status("hearing…".into()));
        let mono = downmix(&raw, channels);
        let samples = resample(&mono, rate, 16_000);
        if samples.len() < 1600 {
            send(Event::Fail("too quiet — hold V and speak".into()));
            return;
        }
        match transcribe(&samples) {
            Ok(text) => {
                let trimmed = text.trim().to_string();
                if trimmed.is_empty() {
                    send(Event::Fail("heard silence".into()));
                    return;
                }
                let (calls, via) = cmds::resolve(&trimmed);
                send(Event::Heard {
                    text: trimmed,
                    via: via.into(),
                    calls,
                });
            }
            Err(e) => {
                send(Event::Fail(e));
            }
        }
    });
}

fn downmix(samples: &[f32], channels: u16) -> Vec<f32> {
    let ch = channels.max(1) as usize;
    if ch == 1 {
        return samples.to_vec();
    }
    samples
        .chunks(ch)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect()
}

fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == 0 || from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = ((input.len() as f64) / ratio).floor() as usize;
    (0..n)
        .map(|i| {
            let src = i as f64 * ratio;
            let lo = src.floor() as usize;
            let hi = (lo + 1).min(input.len() - 1);
            let t = (src - lo as f64) as f32;
            input[lo] * (1.0 - t) + input[hi] * t
        })
        .collect()
}

fn transcribe(samples: &[f32]) -> Result<String, String> {
    #[cfg(feature = "voice")]
    {
        transcribe_ort(samples)
    }
    #[cfg(not(feature = "voice"))]
    {
        let _ = samples;
        Err("rebuild with --features voice (transcribe-rs + ort-coreml)".into())
    }
}

#[cfg(feature = "voice")]
fn transcribe_ort(samples: &[f32]) -> Result<String, String> {
    use transcribe_rs::onnx::moonshine::{MoonshineModel, MoonshineVariant};
    use transcribe_rs::onnx::parakeet::ParakeetModel;
    use transcribe_rs::onnx::Quantization;
    use transcribe_rs::{set_ort_accelerator, OrtAccelerator, SpeechModel, TranscribeOptions};

    #[cfg(target_os = "macos")]
    set_ort_accelerator(OrtAccelerator::CoreMl);
    #[cfg(not(target_os = "macos"))]
    set_ort_accelerator(OrtAccelerator::Auto);

    let dir = asr_dir().ok_or_else(|| {
        format!(
            "no ASR model in {} — unpack moonshine-base.tar.gz from blob.handy.computer there",
            cmds::cache_dir().join("asr").display()
        )
    })?;
    let opts = TranscribeOptions {
        language: Some("en".into()),
        ..Default::default()
    };
    if dir.join("encoder_model.onnx").exists() || dir.join("encoder.onnx").exists() {
        let variant = if dir.to_string_lossy().contains("tiny") {
            MoonshineVariant::Tiny
        } else {
            MoonshineVariant::Base
        };
        let mut model = MoonshineModel::load(&dir, variant, &Quantization::default())
            .map_err(|e| format!("moonshine: {e}"))?;
        let result = model
            .transcribe(samples, &opts)
            .map_err(|e| format!("asr: {e}"))?;
        return Ok(result.text);
    }
    if dir.join("encoder-model.int8.onnx").exists() || dir.join("vocab.txt").exists() {
        let mut model =
            ParakeetModel::load(&dir, &Quantization::Int8).map_err(|e| format!("parakeet: {e}"))?;
        let result = model
            .transcribe(samples, &opts)
            .map_err(|e| format!("asr: {e}"))?;
        return Ok(result.text);
    }
    Err(format!("unrecognized ASR layout in {}", dir.display()))
}

#[cfg(feature = "voice")]
fn asr_dir() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("LITERATE_ASR") {
        let p = std::path::PathBuf::from(p);
        if p.is_dir() {
            return Some(p);
        }
    }
    let root = cmds::cache_dir().join("asr");
    if !root.is_dir() {
        return None;
    }
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter().next()
}
