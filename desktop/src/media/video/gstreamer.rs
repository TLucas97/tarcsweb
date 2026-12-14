use gstreamer::{self as gst, ClockTime, SeekFlags, State, prelude::*};
use gstreamer_app::AppSink;
use gstreamer_video::{VideoFrameRef, VideoInfo, prelude::*};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

struct Pipeline {
    player: gst::Element,
    sink: AppSink,
    filter: gst::Element,
    bus: gst::Bus,
    decoded: u64,
    intervals: VecDeque<(u64, u64)>,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.player.set_state(State::Null);
    }
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

impl Pipeline {
    fn open(uri: &str, size: [i32; 2], poster: bool) -> Result<Self> {
        gst::init()?;
        let player = gst::ElementFactory::make("playbin")
            .property("uri", uri)
            .build()?;
        if poster {
            player.set_property_from_str("flags", "video");
            // playbin still probes the default audio device with video-only flags.
            player.set_property("audio-sink", gst::ElementFactory::make("fakesink").build()?);
        }
        let bin = gst::Bin::new();
        // Negotiate display dimensions and review coordinates after orientation.
        let flip = gst::ElementFactory::make("videoflip")
            .property_from_str("video-direction", "auto")
            .build()?;
        let convert = gst::ElementFactory::make("videoconvert").build()?;
        let scale = gst::ElementFactory::make("videoscale")
            .property("add-borders", false)
            .build()?;
        let filter = gst::ElementFactory::make("capsfilter").build()?;
        let sink = gst::ElementFactory::make("appsink")
            .property("sync", true)
            .property("max-buffers", 2u32)
            .property("drop", true)
            .property("wait-on-eos", false)
            .build()?
            .downcast::<AppSink>()
            .map_err(|_| "invalid appsink")?;
        let elements = [&flip, &convert, &scale, &filter, sink.upcast_ref()];
        bin.add_many(elements)?;
        gst::Element::link_many(elements)?;
        bin.add_pad(&gst::GhostPad::with_target(
            &flip.static_pad("sink").ok_or("no sink pad")?,
        )?)?;
        player.set_property("video-sink", &bin);
        let bus = player.bus().ok_or("missing bus")?;
        let pipeline = Self {
            player,
            sink,
            filter,
            bus,
            decoded: 0,
            intervals: VecDeque::new(),
        };
        pipeline.resize(size);
        pipeline.player.set_state(State::Paused)?;
        Ok(pipeline)
    }

    fn resize(&self, [w, h]: [i32; 2]) {
        // Let videoscale preserve display aspect through pixel aspect ratio.
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", gst::IntRange::new(1, w.max(2)))
            .field("height", gst::IntRange::new(1, h.max(2)))
            .build();
        self.filter.set_property("caps", caps);
    }

    fn eos(&self) -> Result<bool> {
        while let Some(message) = self.bus.pop() {
            match message.view() {
                gst::MessageView::Error(error) => return Err(error.error().into()),
                gst::MessageView::Eos(_) => return Ok(true),
                _ => {}
            }
        }
        Ok(false)
    }

    fn preroll(&mut self, cancelled: &impl Fn() -> bool) -> Result<Option<gst::Sample>> {
        let start = Instant::now();
        while !cancelled() {
            if let Some(sample) = self.sink.try_pull_preroll(ClockTime::from_mseconds(25)) {
                return Ok(Some(sample));
            }
            // Before playbin links the video stream, an unstarted appsink also reports EOS.
            if self.eos()? || (self.sink.current_state() == State::Paused && self.sink.is_eos()) {
                return Ok(None);
            }
            if self.sink.current_state() == State::Null {
                std::thread::sleep(Duration::from_millis(5));
            }
            if start.elapsed() > Duration::from_secs(12) {
                return Err("no video preroll".into());
            }
        }
        Ok(None)
    }

    fn pts(sample: &gst::Sample) -> Result<u64> {
        let pts = sample
            .buffer()
            .and_then(|b| b.pts())
            .ok_or("missing timestamp")?;
        let segment = sample
            .segment()
            .and_then(|s| s.downcast_ref::<ClockTime>())
            .ok_or("missing time segment")?;
        Ok(segment
            .to_stream_time(pts)
            .ok_or("out of segment")?
            .nseconds())
    }

    fn seek(&mut self, seek: Seek, cancelled: &impl Fn() -> bool) -> Result<Option<gst::Sample>> {
        let target = match seek {
            Seek::Start => return self.preroll(cancelled),
            Seek::Preview(time) | Seek::Exact(time) | Seek::Next(time) => time,
        };
        self.player.set_state(State::Paused)?;
        // Recent presentation intervals let back-step avoid decoding a whole GOP again.
        if matches!(seek, Seek::Exact(_))
            && let Some(&(start, _)) = self
                .intervals
                .iter()
                .rev()
                .find(|&&(a, b)| a <= target && target < b)
        {
            self.player.seek_simple(
                SeekFlags::FLUSH | SeekFlags::ACCURATE,
                ClockTime::from_nseconds(start),
            )?;
            return self.preroll(cancelled);
        }
        self.player.seek_simple(
            SeekFlags::FLUSH | SeekFlags::KEY_UNIT | SeekFlags::SNAP_BEFORE,
            ClockTime::from_nseconds(target),
        )?;
        let Some(mut sample) = self.preroll(cancelled)? else {
            return Ok(None);
        };
        if matches!(seek, Seek::Preview(_)) {
            return Ok(Some(sample));
        }
        // Accurate seeks clip the first buffer's PTS. Walk original timestamps first.
        let next = matches!(seek, Seek::Next(_));
        let mut pts = Self::pts(&sample)?;
        while pts < target || (next && pts == target) {
            if !next
                && sample
                    .buffer()
                    .and_then(|b| b.duration())
                    .is_some_and(|d| pts + d.nseconds() > target)
            {
                break;
            }
            if cancelled() {
                return Ok(None);
            }
            if !self.player.send_event(gst::event::Step::new(
                gst::format::Buffers::from_usize(1),
                1.,
                true,
                false,
            )) {
                return Err("step failed".into());
            }
            let Some(later) = self.preroll(cancelled)? else {
                break;
            };
            let timestamp = Self::pts(&later)?;
            if timestamp <= pts || (!next && timestamp > target) {
                break;
            }
            pts = timestamp;
            sample = later;
        }
        if cancelled() {
            return Ok(None);
        }
        self.player.seek_simple(
            SeekFlags::FLUSH | SeekFlags::ACCURATE,
            ClockTime::from_nseconds(pts),
        )?;
        self.preroll(cancelled)
    }

    fn emit(
        &mut self,
        client: &Video,
        sample: gst::Sample,
        generation: u64,
        playing: bool,
    ) -> Result<()> {
        let pts = Self::pts(&sample)?;
        if let Some(duration) = sample.buffer().and_then(|b| b.duration()) {
            if self.intervals.len() == 256 {
                self.intervals.pop_front();
            }
            self.intervals
                .push_back((pts, pts.saturating_add(duration.nseconds())));
        }
        let clock = if playing {
            self.player
                .query_position::<ClockTime>()
                .map(|t| t.nseconds())
        } else {
            None
        };
        let info = VideoInfo::from_caps(sample.caps().ok_or("missing caps")?)?;
        let mapped = VideoFrameRef::from_buffer_ref_readable(
            sample.buffer().ok_or("missing buffer")?,
            &info,
        )?;
        let stride = usize::try_from(mapped.plane_stride()[0])?;
        let (w, h) = (info.width(), info.height());
        let row = w as usize * 4;
        if stride < row {
            return Err("invalid stride".into());
        }
        let data = mapped.plane_data(0)?;
        if data.len() < stride * h as usize {
            return Err("truncated frame".into());
        }
        let sample = Sample {
            data: data.as_ptr(),
            stride,
            width: w,
            height: h,
            aspect: w as f32 / h as f32 * info.par().numer() as f32 / info.par().denom() as f32,
            pts,
            stream: self.player.property("current-video"),
            duration: self
                .player
                .query_duration::<ClockTime>()
                .map_or(0, |t| t.nseconds()),
            clock: clock.unwrap_or(u64::MAX),
            decoded: self.decoded,
        };
        if !(client.emit)(client.context, &sample, generation) {
            return Err("closed".into());
        }
        Ok(())
    }

    fn run(uri: &str, client: &Video, still: bool, pts: u64) -> Result<()> {
        if still {
            let size = if pts == u64::MAX {
                [640, 360]
            } else {
                [i32::MAX; 2]
            };
            let mut pipeline = Self::open(uri, size, true)?;
            let mut sample = pipeline.preroll(&|| client.closed())?.ok_or("no video")?;
            if pts != u64::MAX && pts != 0 {
                pipeline.player.seek_simple(
                    SeekFlags::FLUSH | SeekFlags::ACCURATE,
                    ClockTime::from_nseconds(pts),
                )?;
                sample = pipeline.preroll(&|| client.closed())?.ok_or("no frame")?;
            }
            return pipeline.emit(client, sample, 0, false);
        }
        let mut state = client.request(Poll::Wait).ok_or("closed")?;
        let mut pipeline = Self::open(uri, state.size, false)?;
        let mut pending = true;
        let mut initial = true;
        while !client.closed() {
            let request = if initial || state.playing {
                client.request(Poll::Try)
            } else {
                let Some(request) = client.request(Poll::Wait) else {
                    break;
                };
                Some(request)
            };
            if let Some(request) = request {
                if request.size != state.size {
                    pipeline.resize(request.size)
                }
                pending |= request.generation != state.generation;
                state = request;
            }
            pipeline.player.set_property("mute", state.muted);
            if initial {
                let Some(sample) = pipeline.preroll(&|| client.closed())? else {
                    return Err("no video".into());
                };
                if !state.playing && matches!(state.seek, Seek::Start) {
                    pipeline.emit(client, sample, state.generation, false)?;
                }
                initial = false;
            }
            if pending {
                if !matches!(state.seek, Seek::Start) {
                    let sample =
                        pipeline.seek(state.seek, &|| !client.empty() || client.closed())?;
                    if !client.empty() {
                        continue;
                    }
                    if let Some(sample) = sample {
                        pipeline.decoded += 1;
                        pipeline.emit(client, sample, state.generation, false)?;
                    }
                }
                pending = false;
            }
            pipeline.player.set_state(if state.playing {
                State::Playing
            } else {
                State::Paused
            })?;
            while state.playing && client.empty() && !client.closed() {
                if let Some(sample) = pipeline.sink.try_pull_sample(ClockTime::from_mseconds(16)) {
                    pipeline.decoded += 1;
                    pipeline.emit(client, sample, state.generation, true)?;
                    continue;
                }
                if pipeline.eos()? {
                    if state.looping {
                        pipeline
                            .player
                            .seek_simple(SeekFlags::FLUSH | SeekFlags::ACCURATE, ClockTime::ZERO)?;
                    } else {
                        state.playing = false;
                        pipeline.player.set_state(State::Paused)?;
                        (client.emit)(client.context, std::ptr::null(), state.generation);
                    }
                }
            }
        }
        Ok(())
    }
}
