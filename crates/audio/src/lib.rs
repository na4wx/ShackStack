//! Sound-card capture (CPAL). Devices are opened only by explicit ID: there is
//! no default-device fallback, so losing a USB interface never switches the
//! receiver to a laptop microphone.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample};
use shackstack_domain::protocol::AudioDevice;
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth, Playback};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Ring capacity; the engine normally drains it every 20 ms.
const RING_SECONDS: usize = 10;
/// Capture period asked for on Linux: 50 ms, in a buffer of two.
const PERIODS_PER_SECOND: u32 = 20;

pub struct CpalBackend;

impl AudioBackend for CpalBackend {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        let host = cpal::default_host();
        let devices = host.input_devices().map_err(|e| e.to_string())?;
        Ok(listed(devices))
    }

    fn open(&self, id: &str) -> Result<Box<dyn Capture>, String> {
        let host = cpal::default_host();
        let parsed = id.parse().map_err(|_| "Unrecognized device identifier.".to_string())?;
        let device = host.device_by_id(&parsed).ok_or("That audio device is not connected.")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let rate = supported.sample_rate();
        let channels = supported.config().channels;
        let start = |config: cpal::StreamConfig| {
            let (producer, consumer) = rtrb::RingBuffer::new(rate as usize * RING_SECONDS);
            let shared = Arc::new(Shared::default());
            let stream = match supported.sample_format() {
                SampleFormat::F32 => build::<f32>(&device, config, producer, shared.clone()),
                SampleFormat::I16 => build::<i16>(&device, config, producer, shared.clone()),
                SampleFormat::U16 => build::<u16>(&device, config, producer, shared.clone()),
                SampleFormat::I32 => build::<i32>(&device, config, producer, shared.clone()),
                other => Err(format!("Unsupported sample format {other}.")),
            }?;
            Ok::<_, String>((stream, consumer, shared))
        };
        let mut config = supported.config();
        // ALSA's own choice can be a few milliseconds, which a busy computer overruns. A card
        // that will not give the longer period is opened with its own.
        if cfg!(target_os = "linux") {
            if let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
                config.buffer_size = cpal::BufferSize::Fixed((rate / PERIODS_PER_SECOND).clamp(min, max));
            }
        }
        let (stream, consumer, shared) = start(config).or_else(|_| start(supported.config()))?;
        stream.play().map_err(|e| e.to_string())?;
        let name = device.description().map_or_else(|_| id.to_string(), |x| x.name().to_string());
        Ok(Box::new(CpalCapture { _stream: stream, consumer, shared, rate, channels, name }))
    }

    fn outputs(&self) -> Result<Vec<AudioDevice>, String> {
        let host = cpal::default_host();
        let devices = host.output_devices().map_err(|e| e.to_string())?;
        Ok(listed(devices))
    }

    /// The device is looked up now; a stream is opened for each transmission.
    fn open_output(&self, id: &str) -> Result<Box<dyn Playback>, String> {
        let host = cpal::default_host();
        let parsed = id.parse().map_err(|_| "Unrecognized device identifier.".to_string())?;
        let device = host.device_by_id(&parsed).ok_or("That audio device is not connected.")?;
        device.default_output_config().map_err(|e| e.to_string())?;
        let name = device.description().map_or_else(|_| id.to_string(), |x| x.name().to_string());
        Ok(Box::new(CpalPlayback { device, name, stream: None, queue: None, failed: Arc::default() }))
    }
}

fn listed(devices: impl Iterator<Item = cpal::Device>) -> Vec<AudioDevice> {
    let mut out: Vec<AudioDevice> = devices
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            let name = d.description().map_or_else(|_| id.clone(), |x| x.name().to_string());
            Some(AudioDevice { id, name, ambiguous: false })
        })
        .collect();
    let names: Vec<String> = out.iter().map(|d| d.name.clone()).collect();
    for d in &mut out {
        d.ambiguous = names.iter().filter(|n| **n == d.name).count() > 1;
    }
    out
}

struct CpalPlayback {
    device: cpal::Device,
    name: String,
    stream: Option<cpal::Stream>,
    queue: Option<Queue>,
    failed: Arc<Mutex<Option<String>>>,
}

/// A running stream that is topped up, converting rates as it goes.
struct Queue {
    samples: rtrb::Producer<f32>,
    resampler: shackstack_dsp::Linear,
    rate: u32,
}

/// Most audio kept waiting; more than this is dropped so delay cannot grow.
const QUEUE_S: f64 = 0.25;
/// Silence queued first, so that uneven delivery does not stutter.
const PREFILL_S: f64 = 0.06;

fn output<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut next: impl FnMut() -> f32 + Send + 'static,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels.max(1));
    device
        .build_output_stream(
            config,
            // Real-time callback: no allocation, locks or logging.
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                for frame in out.chunks_mut(channels) {
                    let value = T::from_sample(next());
                    frame.fill(value);
                }
            },
            move |error: cpal::Error| match error.kind() {
                ErrorKind::Xrun | ErrorKind::RealtimeDenied => {}
                _ => {
                    if let Ok(mut failed) = failed.lock() {
                        *failed = Some(error.to_string());
                    }
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn open(
    device: &cpal::Device,
    supported: &cpal::SupportedStreamConfig,
    next: impl FnMut() -> f32 + Send + 'static,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String> {
    let config = supported.config();
    match supported.sample_format() {
        SampleFormat::F32 => output::<f32>(device, config, next, failed),
        SampleFormat::I16 => output::<i16>(device, config, next, failed),
        SampleFormat::U16 => output::<u16>(device, config, next, failed),
        SampleFormat::I32 => output::<i32>(device, config, next, failed),
        other => Err(format!("Unsupported sample format {other}.")),
    }
}

impl Playback for CpalPlayback {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn play(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        let supported = self.device.default_output_config().map_err(|e| e.to_string())?;
        let rate = supported.sample_rate();
        let audio =
            shackstack_dsp::resample(samples, sample_rate, rate, 0.45 * f64::from(sample_rate.min(rate)));
        let mut audio = audio.into_iter();
        let stream =
            open(&self.device, &supported, move || audio.next().unwrap_or(0.0), self.failed.clone())?;
        stream.play().map_err(|e| e.to_string())?;
        self.stream = Some(stream);
        Ok(())
    }

    fn feed(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        if self.queue.as_ref().is_none_or(|q| q.rate != sample_rate) {
            let supported = self.device.default_output_config().map_err(|e| e.to_string())?;
            let rate = supported.sample_rate();
            let (mut producer, mut consumer) = rtrb::RingBuffer::new((QUEUE_S * f64::from(rate)) as usize);
            for _ in 0..(PREFILL_S * f64::from(rate)) as usize {
                let _ = producer.push(0.0);
            }
            let next = move || consumer.pop().unwrap_or(0.0);
            let stream = open(&self.device, &supported, next, self.failed.clone())?;
            stream.play().map_err(|e| e.to_string())?;
            self.stream = Some(stream);
            let resampler = shackstack_dsp::Linear::new(sample_rate, rate);
            self.queue = Some(Queue { samples: producer, resampler, rate: sample_rate });
        }
        if let Some(queue) = self.queue.as_mut() {
            for v in queue.resampler.push(samples) {
                if queue.samples.push(v).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.stream = None;
        self.queue = None;
    }

    fn failure(&self) -> Option<String> {
        self.failed.lock().ok().and_then(|f| f.clone())
    }
}

#[derive(Default)]
struct Shared {
    dropped: AtomicU64,
    failed: Mutex<Option<String>>,
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut producer: rtrb::Producer<f32>,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let data = shared.clone();
    device
        .build_input_stream(
            config,
            // Real-time callback: no allocation, locks or logging.
            move |input: &[T], _: &cpal::InputCallbackInfo| {
                for frame in input.chunks(channels) {
                    if producer.push(f32::from_sample(frame[0])).is_err() {
                        data.dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            },
            move |error: cpal::Error| match error.kind() {
                ErrorKind::Xrun => {
                    shared.dropped.fetch_add(1, Ordering::Relaxed);
                }
                ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {}
                _ => {
                    if let Ok(mut failed) = shared.failed.lock() {
                        *failed = Some(error.to_string());
                    }
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

struct CpalCapture {
    _stream: cpal::Stream,
    consumer: rtrb::Consumer<f32>,
    shared: Arc<Shared>,
    rate: u32,
    channels: u16,
    name: String,
}

impl Capture for CpalCapture {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn read(&mut self, out: &mut Vec<f32>) -> CaptureHealth {
        while let Ok(sample) = self.consumer.pop() {
            out.push(sample);
        }
        CaptureHealth {
            dropped: self.shared.dropped.load(Ordering::Relaxed),
            error: self.shared.failed.lock().ok().and_then(|f| f.clone()),
        }
    }
}
