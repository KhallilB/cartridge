use std::sync::mpsc;
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

// ~93 ms of stereo 44.1 kHz PCM; absorbs frame jitter without noticeable latency.
pub const AUDIO_RING_CAPACITY: usize = 8192;

/// Lock-free native audio stream driven by an SPSC ring buffer.
/// Keeps the `!Send` `cpal::Stream` on a dedicated owner thread so `AudioOutput` is `Send + Sync`.
pub struct AudioOutput {
    _stop_tx: mpsc::Sender<()>,
    sample_rate: u32,
}

impl AudioOutput {
    /// Start native playback, or return `None` cleanly on headless/CI hosts without audio devices.
    pub fn try_start(preferred_rate: u32) -> (Producer<i16>, Option<Self>) {
        let (producer, consumer) = RingBuffer::<i16>::new(AUDIO_RING_CAPACITY);
        let (ready_tx, ready_rx) = mpsc::channel::<Option<u32>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let spawn_ok = thread::Builder::new()
            .name("cartridge-audio".to_string())
            .spawn(move || {
                let opened = open_stream(consumer, preferred_rate);
                match opened {
                    Some((_stream, sample_rate)) => {
                        let _ = ready_tx.send(Some(sample_rate));
                        let _ = stop_rx.recv();
                    }
                    None => {
                        let _ = ready_tx.send(None);
                    }
                }
            })
            .is_ok();

        if !spawn_ok {
            return (producer, None);
        }

        let output = ready_rx.recv().ok().flatten().map(|sample_rate| Self {
            _stop_tx: stop_tx,
            sample_rate,
        });
        (producer, output)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

fn open_stream(consumer: Consumer<i16>, preferred_rate: u32) -> Option<(Stream, u32)> {
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let default_cfg = device.default_output_config().ok()?;
    let sample_format = default_cfg.sample_format();
    let channels = default_cfg.channels().max(1) as usize;
    let sample_rate = if preferred_rate > 0 {
        default_cfg.sample_rate().0
    } else {
        44_100
    };
    let config: StreamConfig = default_cfg.into();

    let stream = match sample_format {
        SampleFormat::I16 => build_stream::<i16>(&device, &config, channels, consumer, |s| s),
        SampleFormat::F32 => build_stream::<f32>(&device, &config, channels, consumer, |s| {
            f32::from(s) / 32768.0
        }),
        SampleFormat::U16 => build_stream::<u16>(&device, &config, channels, consumer, |s| {
            (i32::from(s) + 32768) as u16
        }),
        _ => return None,
    }?;

    stream.play().ok()?;
    Some((stream, sample_rate))
}

// Audio callback must remain lock-free and allocation-free; underruns emit silence.
fn build_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    mut consumer: Consumer<i16>,
    convert: fn(i16) -> T,
) -> Option<Stream>
where
    T: cpal::SizedSample + cpal::FromSample<i16> + 'static,
{
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(channels) {
                    let left = consumer.pop().unwrap_or(0);
                    let right = consumer.pop().unwrap_or(left);
                    if let Some(ch0) = frame.first_mut() {
                        *ch0 = convert(left);
                    }
                    if let Some(ch1) = frame.get_mut(1) {
                        *ch1 = convert(right);
                    }
                    for extra in frame.iter_mut().skip(2) {
                        *extra = convert(0);
                    }
                }
            },
            |_err| {},
            None,
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_output_starts_or_falls_back_headless_without_panicking() {
        let (mut producer, output) = AudioOutput::try_start(44_100);
        // Non-blocking stereo PCM push succeeds regardless of whether host has audio hardware.
        for i in 0..64 {
            assert!(producer.push(i).is_ok());
        }
        if let Some(out) = output {
            assert!(out.sample_rate() > 0);
        }
    }
}
