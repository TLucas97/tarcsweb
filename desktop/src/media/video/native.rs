use super::{Poll, Request, Sample, Seek, Video};
use rodio::{OutputStreamBuilder, Sink, buffer::SamplesBuffer};
use std::time::{Duration, Instant};

#[cfg(windows)]
#[path = "foundation.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "avfoundation.rs"]
mod platform;
use platform::Decoder;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Picture {
    pixels: image::RgbaImage,
    pts: u64,
    duration: u64,
}

struct Pcm {
    pts: u64,
    rate: u32,
    channels: u16,
    samples: Vec<f32>,
}

pub(super) struct Pipeline {
    decoder: Decoder,
    decoded: u64,
    audio: Option<Sink>,
    queued_until: u64,
}

impl Pipeline {
    fn emit(
        &self,
        client: &Video,
        frame: &Picture,
        generation: u64,
        clock: Option<u64>,
    ) -> Result<()> {
        let (width, height) = frame.pixels.dimensions();
        let sample = Sample {
            data: frame.pixels.as_ptr(),
            stride: width as usize * 4,
            width,
            height,
            aspect: width as f32 / height as f32,
            pts: frame.pts,
            stream: 0,
            duration: self.decoder.duration,
            clock: clock.unwrap_or(u64::MAX),
            decoded: self.decoded,
        };
        if !(client.emit)(client.context, &sample, generation) {
            return Err("closed".into());
        }
        Ok(())
    }

    fn queue_audio(&mut self, pts: u64) -> Result<()> {
        let Some(sink) = &self.audio else {
            return Ok(());
        };
        while self.queued_until < pts + 100_000_000 {
            let Some(mut pcm) = self.decoder.audio()? else {
                self.queued_until = u64::MAX;
                break;
            };
            let channels = usize::from(pcm.channels);
            let end = pcm.pts
                + (pcm.samples.len() / channels) as u64 * 1_000_000_000 / u64::from(pcm.rate);
            if end <= self.queued_until {
                continue;
            }
            let skip =
                self.queued_until.saturating_sub(pcm.pts) * u64::from(pcm.rate) / 1_000_000_000;
            pcm.samples.drain(..skip as usize * channels);
            sink.append(SamplesBuffer::new(pcm.channels, pcm.rate, pcm.samples));
            self.queued_until = end;
        }
        Ok(())
    }

    pub(super) fn run(uri: &str, client: &Video, still: bool, pts: u64) -> Result<()> {
        let mut request = if still {
            Request {
                size: [640, 360],
                muted: true,
                playing: false,
                looping: false,
                generation: 0,
                seek: Seek::Exact(if pts == u64::MAX { 0 } else { pts }),
            }
        } else {
            client.request(Poll::Wait).ok_or("closed")?
        };
        let decoder = Decoder::open(uri, !still)?;
        let stream = if decoder.has_audio {
            OutputStreamBuilder::open_default_stream().ok()
        } else {
            None
        };
        let mut player = Self {
            decoder,
            decoded: 0,
            audio: stream.as_ref().map(|s| Sink::connect_new(s.mixer())),
            queued_until: 0,
        };
        let mut first = true;
        let mut seek = true;
        let mut clock = None;
        let mut previous = 0;
        let mut pending = None;
        while !client.closed() {
            if seek {
                let target = match request.seek {
                    Seek::Start => 0,
                    Seek::Exact(t) | Seek::Preview(t) | Seek::Next(t) => t,
                }
                .min(player.decoder.duration.saturating_sub(1));
                if !first || target > 0 {
                    player.decoder.seek(target)?;
                }
                first = false;
                if let Some(sink) = &player.audio {
                    sink.clear();
                }
                loop {
                    let frame = player.decoder.video()?.ok_or("no video at seek target")?;
                    let reached = match request.seek {
                        Seek::Next(_) => frame.pts > target,
                        _ => frame.pts + frame.duration > target,
                    };
                    if reached
                        || frame.pts + frame.duration >= player.decoder.duration
                        || (!still && !client.empty())
                    {
                        player.queued_until = frame.pts;
                        previous = frame.pts;
                        pending = Some(frame);
                        break;
                    }
                }
                seek = false;
                clock = None;
            }
            if let Some(sink) = &player.audio {
                sink.set_volume(if request.muted { 0. } else { 1. });
                if !request.playing {
                    sink.pause();
                }
            }
            if request.playing && pending.is_none() {
                pending = player.decoder.video()?;
                if pending.is_none() {
                    if request.looping {
                        request.seek = Seek::Start;
                        seek = true;
                        continue;
                    }
                    request.playing = false;
                    (client.emit)(client.context, std::ptr::null(), request.generation);
                }
            }
            if let Some(mut frame) = pending.take() {
                if still
                    && pts == u64::MAX
                    && (frame.pixels.width() > 640 || frame.pixels.height() > 360)
                {
                    frame.pixels = image::DynamicImage::ImageRgba8(frame.pixels)
                        .thumbnail(640, 360)
                        .into_rgba8();
                }
                let mut now = None;
                if request.playing {
                    player.queue_audio(frame.pts)?;
                    let (start, base) = *clock.get_or_insert_with(|| {
                        if let Some(sink) = &player.audio {
                            sink.play();
                        }
                        (Instant::now(), previous)
                    });
                    while client.empty() && !client.closed() {
                        let position = base + start.elapsed().as_nanos() as u64;
                        if position >= frame.pts {
                            now = Some(position);
                            break;
                        }
                        std::thread::sleep(Duration::from_nanos(
                            (frame.pts - position).min(8_000_000),
                        ));
                    }
                    if now.is_some() {
                        player.decoded += 1;
                    }
                }
                if now.is_some() || !request.playing {
                    previous = frame.pts;
                    player.emit(client, &frame, request.generation, now)?;
                    if still {
                        return Ok(());
                    }
                } else {
                    pending = Some(frame);
                }
            }
            let mode = if request.playing {
                Poll::Try
            } else {
                Poll::Wait
            };
            if let Some(next) = client.request(mode) {
                seek = next.generation != request.generation;
                if !next.playing {
                    clock = None;
                }
                request = next;
            }
        }
        Ok(())
    }
}
