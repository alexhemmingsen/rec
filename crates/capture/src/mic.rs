//! The microphone on macOS and Windows, through cpal (Core Audio, WASAPI).
//!
//! cpal's streams can't always move between threads, so each runs on a
//! thread of its own until the [`Mic`] is dropped.

use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::audio::{MicInput, Resampler};
use crate::{CaptureError, Result};

/// The default microphone, running. Dropping it stops it.
pub(crate) struct Mic {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        // Closing the channel ends the thread, which drops the stream.
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start the default microphone; its samples go to `input`. Returns once
/// it's running.
pub(crate) fn start(input: MicInput) -> Result<Mic> {
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<String, String>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let thread = std::thread::Builder::new()
        .name("rec-mic".into())
        .spawn(move || {
            let stream = match open(input) {
                Ok((stream, name)) => {
                    let _ = ready_tx.send(Ok(name));
                    stream
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            // Until the Mic is dropped.
            let _ = stop_rx.recv();
            drop(stream);
        })
        .map_err(|e| CaptureError::Microphone(e.to_string()))?;
    let mut mic = Mic {
        stop: Some(stop_tx),
        thread: Some(thread),
    };
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(name)) => {
            log::info!("microphone on: {name}");
            Ok(mic)
        }
        Ok(Err(e)) => {
            mic.stop.take();
            Err(CaptureError::Microphone(e))
        }
        Err(_) => {
            // Don't wait for a thread stuck opening the device.
            mic.stop.take();
            mic.thread.take();
            Err(CaptureError::Timeout("the microphone to start"))
        }
    }
}

fn open(input: MicInput) -> std::result::Result<(cpal::Stream, String), String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or("no microphone was found")?;
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "default microphone".into());
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    log::info!(
        "microphone {name}: {} Hz, {} channels, {format}",
        config.sample_rate,
        config.channels
    );
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, input),
        SampleFormat::F64 => build::<f64>(&device, config, input),
        SampleFormat::I16 => build::<i16>(&device, config, input),
        SampleFormat::I32 => build::<i32>(&device, config, input),
        SampleFormat::I8 => build::<i8>(&device, config, input),
        SampleFormat::U16 => build::<u16>(&device, config, input),
        SampleFormat::U8 => build::<u8>(&device, config, input),
        other => {
            return Err(format!(
                "the microphone's sample format {other} isn't supported"
            ));
        }
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    input: MicInput,
) -> std::result::Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut resampler = Resampler::new(config.sample_rate, config.channels);
    let mut floats: Vec<f32> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                floats.clear();
                floats.extend(data.iter().map(|s| s.to_sample::<f32>()));
                mono.clear();
                resampler.process(&floats, &mut mono);
                input.push(&mono);
            },
            |e| log::warn!("microphone: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
