use rodio::{Decoder, Source};
use std::{io::Cursor, ops::Range, sync::Arc, time::Duration};

const MAX_SAMPLES: usize = 24 * 1024 * 1024;
const FIRST_BUCKET: usize = 32;

#[derive(Clone, Copy)]
pub(super) enum DecodeError {
    Invalid,
    TooLarge,
}

#[derive(Clone, Copy)]
pub(super) struct Peak {
    pub min: f32,
    pub max: f32,
}

impl Peak {
    fn merge(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

pub(super) struct Peaks {
    pub frames_per_bucket: usize,
    pub values: Vec<Peak>,
}

pub(super) struct Pcm {
    samples: Vec<f32>,
    pub channels: u16,
    pub sample_rate: u32,
    pub display_peak: f32,
    pub peaks: Vec<Peaks>,
}

impl Pcm {
    pub fn decode(bytes: Vec<u8>, gapless: bool) -> Result<Self, DecodeError> {
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") && !valid_wav(&bytes) {
            return Err(DecodeError::Invalid);
        }
        let len = bytes.len() as u64;
        let decoder = Decoder::builder()
            .with_data(Cursor::new(bytes))
            .with_byte_len(len)
            .with_gapless(gapless)
            .build()
            .map_err(|_| DecodeError::Invalid)?;
        let channels = decoder.channels();
        let sample_rate = decoder.sample_rate();
        if !(1..=16).contains(&channels) || sample_rate == 0 {
            return Err(DecodeError::Invalid);
        }
        let stride = usize::from(channels);
        let estimated = decoder.total_duration().map_or(0, |duration| {
            (duration.as_secs_f64() * f64::from(sample_rate) * f64::from(channels)).round() as usize
        });
        if estimated > MAX_SAMPLES {
            return Err(DecodeError::TooLarge);
        }
        let mut samples = Vec::with_capacity(estimated);
        for sample in decoder {
            if samples.len() == MAX_SAMPLES {
                return Err(DecodeError::TooLarge);
            }
            if samples.len() == samples.capacity() {
                let next = (samples.capacity().max(2048) * 2).min(MAX_SAMPLES);
                samples.reserve_exact(next - samples.len());
            }
            samples.push(sample);
        }
        samples.truncate(samples.len() / stride * stride);
        if samples.is_empty() {
            return Err(DecodeError::Invalid);
        }
        samples.shrink_to_fit();

        let mut values = Vec::with_capacity(samples.len().div_ceil(FIRST_BUCKET * stride) * stride);
        for bucket in samples.chunks(FIRST_BUCKET * stride) {
            for channel in 0..stride {
                let mut peak = Peak {
                    min: f32::INFINITY,
                    max: f32::NEG_INFINITY,
                };
                for &sample in bucket.iter().skip(channel).step_by(stride) {
                    peak = peak.merge(Peak {
                        min: sample,
                        max: sample,
                    });
                }
                values.push(peak);
            }
        }
        let display_peak = values
            .iter()
            .map(|peak| peak.min.abs().max(peak.max.abs()))
            .fold(0.5, f32::max)
            .min(1.);
        let mut peaks = Vec::new();
        let mut frames_per_bucket = FIRST_BUCKET;
        loop {
            let next: Vec<_> = values
                .chunks(2 * stride)
                .flat_map(|pair| {
                    (0..stride).map(move |channel| {
                        pair[channel].merge(*pair.get(channel + stride).unwrap_or(&pair[channel]))
                    })
                })
                .collect();
            peaks.push(Peaks {
                frames_per_bucket,
                values,
            });
            if next.len() <= stride {
                break;
            }
            values = next;
            frames_per_bucket *= 2;
        }
        Ok(Self {
            samples,
            channels,
            sample_rate,
            display_peak,
            peaks,
        })
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    pub fn slice(self: &Arc<Self>, range: Range<usize>, repeat: bool) -> Clip {
        let channels = usize::from(self.channels);
        Clip {
            pcm: self.clone(),
            start: range.start * channels,
            end: range.end * channels,
            cursor: range.start * channels,
            repeat,
        }
    }
}

fn valid_wav(bytes: &[u8]) -> bool {
    let mut chunks = &bytes[12..];
    let mut has_format = false;
    while let Some((header, data)) = chunks.split_first_chunk::<8>() {
        let [_, _, _, _, a, b, c, d] = *header;
        let len = u32::from_le_bytes([a, b, c, d]) as usize;
        if data.len() < len {
            return false;
        }
        match &header[..4] {
            b"data" => return has_format,
            b"fmt " => {
                if len < 16 || data[2..4] == [0; 2] || data[4..8] == [0; 4] || data[8..12] == [0; 4]
                {
                    return false;
                }
                has_format = true;
            }
            _ => {}
        }
        let Some(next) = data.get(len..).and_then(|tail| tail.get(len % 2..)) else {
            return false;
        };
        chunks = next;
    }
    false
}

pub(super) struct Clip {
    pcm: Arc<Pcm>,
    start: usize,
    end: usize,
    cursor: usize,
    repeat: bool,
}

impl Iterator for Clip {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor == self.end {
            if !self.repeat {
                return None;
            }
            self.cursor = self.start;
        }
        let value = self.pcm.samples[self.cursor];
        self.cursor += 1;
        Some(if value.is_finite() { value } else { 0. })
    }
}

impl Source for Clip {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.pcm.channels
    }

    fn sample_rate(&self) -> u32 {
        self.pcm.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        (!self.repeat).then(|| {
            Duration::from_secs_f64(
                (self.end - self.start) as f64
                    / f64::from(self.channels())
                    / f64::from(self.sample_rate()),
            )
        })
    }
}
