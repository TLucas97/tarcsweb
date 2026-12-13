use super::{
    engine::{self, Frame, Output, Request, Seek},
    stats,
};
use crate::{
    i18n::{tr, trf},
    media::{AnchorTarget, attach_anchor},
    protocol::ReviewAnchor,
    shell::Desktop,
    theme::{
        CODE_FONT, Palette,
        focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
        tooltip::tip,
    },
};
use gpui::{
    App, AppContext as _, AssetSource as _, Bounds, Context, CursorStyle, DispatchPhase, FocusHandle,
    HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, RenderImage,
    SharedString, WeakEntity, Window, canvas, div, fill, point, prelude::*, px, relative, size,
};
use gpui_component::{
    Disableable, Selectable as _, Sizable,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

gpui_kit_assets::icon_assets!(
    VideoAssets,
    [
        Copy,
        Repeat,
        VolumeX,
        Volume2,
        StepBack,
        StepForward,
        MessageSquarePlus,
        ExternalLink,
        RulerDimensionLine
    ]
);

// A press this close to a band edge drags that edge instead of starting a new band.
const HANDLE_PX: f32 = 7.;
// Narrower than this, the timeline moves to a row of its own and the controls wrap.
const ROW_TIMELINE_PX: f32 = 600.;

/// Header controls a card adds next to the player's own in full screen.
pub(crate) type FullActions = Rc<dyn Fn() -> gpui::AnyElement>;

/// A selected stretch of video: presentation timestamps (ns) of its first and last shown frames.
#[derive(Clone, Copy, PartialEq)]
struct Band {
    start: u64,
    end: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Start,
    End,
}

#[derive(Clone, Copy)]
enum Scrub {
    Seek,
    Select { anchor: u64 },
    Handle(End),
}

struct Picture {
    image: Arc<RenderImage>,
    aspect: f32,
    pts: u64,
    stream_id: Option<u32>,
    metric: Cell<Option<stats::Paint>>,
}

impl Picture {
    fn new(frame: Frame) -> Self {
        let start = Instant::now();
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(frame.pixels)]));
        Self {
            image,
            aspect: frame.aspect,
            pts: frame.pts,
            stream_id: frame.stream_id,
            metric: Cell::new(Some(stats::Paint {
                time: start,
                clock: frame.clock,
                decoded: frame.decoded,
                pts: frame.pts,
                upload: start.elapsed().as_secs_f64() * 1000.,
            })),
        }
    }

    fn fitted(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let width = bounds.size.width.min(bounds.size.height * self.aspect);
        let height = width / self.aspect;
        Bounds::new(
            bounds.center() - point(width / 2., height / 2.),
            size(width, height),
        )
    }

    fn paint(
        &self,
        rect: Bounds<Pixels>,
        window: &mut Window,
        stats: Option<&async_channel::Sender<stats::Paint>>,
    ) {
        let start = Instant::now();
        if window
            .paint_image(rect, rect, Default::default(), self.image.clone(), 0, false)
            .is_ok()
            && let Some(mut metric) = self.metric.take()
        {
            // Posters and the initial paused preroll have no decoded sequence number.
            if metric.decoded > 0 {
                super::PRESENTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let Some(stats) = stats else { return };
            metric.time = Instant::now();
            metric.upload += start.elapsed().as_secs_f64() * 1000.;
            let _ = stats.try_send(metric);
        }
    }
}

pub(crate) struct Thumbnail {
    picture: Option<Rc<Picture>>,
    _poster: gpui::Task<()>,
}

impl Thumbnail {
    pub(crate) fn new(uri: String, cx: &mut Context<Self>) -> Self {
        let rx = engine::poster(uri);
        cx.on_release(|this, cx| {
            if let Some(p) = this.picture.take() {
                cx.drop_image(p.image.clone(), None);
            }
        })
        .detach();
        let poster = cx.spawn(async move |this, cx| {
            if let Some(frame) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.picture = Some(Rc::new(Picture::new(Arc::unwrap_or_clone(frame))));
                    cx.notify();
                });
            }
        });
        Self {
            picture: None,
            _poster: poster,
        }
    }
}

impl Render for Thumbnail {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let frame = self.picture.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if let Some(frame) = frame {
                    frame.paint(frame.fitted(bounds), window, None);
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

struct Worker {
    sender: async_channel::Sender<Request>,
    // Cancel the receiver along with its sender, including queued errors.
    _events: gpui::Task<()>,
}

pub(crate) struct Player {
    uri: String,
    pub(crate) outside: Option<(String, String)>,
    pub(crate) full_actions: Option<FullActions>,
    width: Rc<Cell<Pixels>>,
    title: SharedString,
    desktop: Option<WeakEntity<Desktop>>,
    anchor_target: AnchorTarget,
    palette: Palette,
    focus: FocusHandle,
    timeline: Rc<Cell<Bounds<Pixels>>>,
    scrub: Option<Scrub>,
    range_mode: bool,
    band: Option<Band>,
    // Band ends still waiting for their frame: each is set to the pts of the frame an exact seek lands on.
    snap: Vec<End>,
    // The seek generation the waiting end asked for; a frame from any other seek cancels the snap.
    snap_generation: u64,
    // Frame steps taken to make a one-frame band valid, and which edge the pointer moved last.
    widened: u8,
    moved: End,
    // The band before the current drag, restored when the drag is cancelled.
    last_band: Option<Band>,
    pub(crate) full: bool,
    gallery: bool,
    header: bool,
    failed: bool,
    pin: bool,
    mark: Option<(f32, f32)>,
    review_marks: Rc<[ReviewMark]>,
    ended: bool,
    seeking: bool,
    duration: u64,
    request: Request,
    worker: Option<Worker>,
    poster: Option<gpui::Task<()>>,
    idle: Option<gpui::Task<()>>,
    picture: Option<Rc<Picture>>,
    painted: Rc<Cell<Painted>>,
    stats: Option<async_channel::Sender<stats::Paint>>,
}

#[derive(Clone, Copy)]
struct Painted {
    at: Instant,
    pts: u64,
    stream_id: Option<u32>,
}

pub(crate) struct ReviewMark {
    pub number: usize,
    pub pts_us: u64,
    /// Set for a time range comment; a moment has none.
    pub end_us: Option<u64>,
    pub point: Option<(f32, f32)>,
}

impl Player {
    pub(crate) fn new(
        uri: String,
        title: SharedString,
        desktop: Option<WeakEntity<Desktop>>,
        palette: Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this, cx| {
            if let Some(p) = this.picture.take() {
                cx.drop_image(p.image.clone(), None);
            }
        })
        .detach();
        let poster = engine::poster(uri.clone());
        let poster = cx.spawn(async move |this, cx| {
            let frame = poster.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(frame) = frame {
                    this.duration = frame.duration;
                    this.picture = Some(Rc::new(Picture::new(Arc::unwrap_or_clone(frame))));
                    cx.notify();
                } else {
                    // Confirm a failed preview with the normal playback pipeline.
                    this.run(cx);
                }
            });
        });
        Self {
            poster: Some(poster),
            idle: None,
            outside: None,
            full_actions: None,
            width: Rc::default(),
            uri,
            title,
            desktop,
            anchor_target: AnchorTarget::default(),
            palette,
            focus: cx.focus_handle(),
            timeline: Rc::default(),
            scrub: None,
            range_mode: false,
            band: None,
            snap: Vec::new(),
            snap_generation: 0,
            widened: 0,
            moved: End::End,
            last_band: None,
            full: false,
            gallery: false,
            header: false,
            failed: false,
            pin: false,
            mark: None,
            review_marks: Rc::default(),
            ended: false,
            seeking: false,
            duration: 0,
            worker: None,
            picture: None,
            stats: None,
            painted: Rc::new(Cell::new(Painted { at: Instant::now(), pts: 0, stream_id: None })),
            request: Request {
                size: [640, 360],
                muted: false,
                playing: false,
                looping: true,
                seek: Seek::Start,
                generation: 0,
            },
        }
    }

    pub(crate) fn card(&mut self, palette: Palette, gallery: bool, header: bool) {
        self.palette = palette;
        self.gallery = gallery;
        self.header = header;
    }

    pub(crate) fn set_anchor_target(&mut self, target: AnchorTarget) {
        if matches!(target, AnchorTarget::Disabled) {
            self.pin = false;
        }
        self.anchor_target = target;
    }

    pub(crate) fn set_review_marks(&mut self, marks: Vec<ReviewMark>) {
        self.review_marks = marks.into();
    }

    /// Presentation timestamp of the last painted frame, in microseconds.
    pub(crate) fn position(&self) -> u64 {
        self.painted.get().pts / 1_000
    }

    fn send(&self) {
        if let Some(worker) = &self.worker {
            let _ = worker.sender.force_send(self.request);
        }
    }

    fn schedule_release(&mut self, cx: &mut Context<Self>) {
        let playing = self.request.playing;
        self.idle = Some(cx.spawn(async move |this, cx| {
            let delay = if playing {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    // A stalled stream also stops painting. Probe visibility before pausing it.
                    let stale = this.update(cx, |this, cx| {
                        let stale = this.painted.get().at.elapsed() >= Duration::from_millis(750);
                        if stale {
                            cx.notify();
                        }
                        stale
                    });
                    if !stale.unwrap_or(false) {
                        continue;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                    let visible = this.update(cx, |this, cx| {
                        if this.painted.get().at.elapsed() < Duration::from_millis(750) {
                            return true;
                        }
                        this.request.playing = false;
                        this.send();
                        cx.notify();
                        false
                    });
                    if !visible.unwrap_or(false) {
                        break;
                    }
                }
                Duration::from_secs(5)
            } else {
                Duration::from_secs(30)
            };
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, _| {
                this.worker = None;
                this.stats = None;
                this.request.generation += 1;
                this.request.seek = Seek::Exact(this.painted.get().pts);
            });
        }));
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        if self.worker.is_none() {
            self.poster = None;
            let (sender, rx) = engine::start(self.uri.clone());
            self.stats = stats::start();
            let events = cx.spawn(async move |this, cx| {
                while let Ok(output) = rx.recv().await {
                    if this
                        .update(cx, |this, cx| {
                            match output {
                                Output::Frame(frame)
                                    if frame.generation == this.request.generation =>
                                {
                                    this.seeking = matches!(this.request.seek, Seek::Preview(_));
                                    this.duration = frame.duration.max(this.duration);
                                    let pts = frame.pts;
                                    if let Some(old) =
                                        this.picture.replace(Rc::new(Picture::new(frame)))
                                    {
                                        cx.drop_image(old.image.clone(), None);
                                    }
                                    if !this.seeking && !this.request.playing {
                                        this.land(pts, cx);
                                    }
                                }
                                Output::Failed => {
                                    this.failed = true;
                                    this.request.playing = false;
                                    this.pin = false;
                                    this.mark = None;
                                    this.duration = 0;
                                    if let Some(old) = this.picture.take() {
                                        cx.drop_image(old.image.clone(), None);
                                    }
                                    this.idle = None;
                                    this.stats = None;
                                    this.worker = None;
                                }
                                Output::End(generation)
                                    if generation == this.request.generation =>
                                {
                                    this.ended = true;
                                    this.request.playing = false;
                                    this.schedule_release(cx);
                                }
                                _ => return,
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.worker = Some(Worker {
                sender,
                _events: events,
            });
        }
        self.schedule_release(cx);
        self.send();
        cx.notify();
    }

    fn seek(&mut self, seek: Seek, cx: &mut Context<Self>) {
        // Any other seek takes over from a band end still waiting for its frame.
        self.cancel_snap();
        self.seek_to(seek, cx);
    }

    fn cancel_snap(&mut self) {
        if !self.snap.is_empty() {
            self.snap.clear();
            self.band = self.last_band;
        }
    }

    /// The seek a band end waits on: its frame, and only its frame, sets that end.
    fn snap_seek(&mut self, seek: Seek, cx: &mut Context<Self>) {
        self.seek_to(seek, cx);
        self.snap_generation = self.request.generation;
    }

    fn seek_to(&mut self, seek: Seek, cx: &mut Context<Self>) {
        if self.failed {
            return;
        }
        self.request.generation += 1;
        self.request.seek = seek;
        self.request.playing = false;
        self.pin = false;
        self.mark = None;
        self.ended = false;
        self.seeking = true;
        self.run(cx);
    }

    pub(crate) fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.failed {
            return;
        }
        self.focus.focus(window, cx);
        self.pin = false;
        if self.ended {
            self.request.seek = Seek::Exact(0);
            self.request.generation += 1;
            self.ended = false;
        }
        self.request.playing = !self.request.playing;
        if self.request.playing {
            self.mark = None;
        }
        self.run(cx);
    }

    pub(crate) fn toggle_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.full || self.gallery {
            window.defer(cx, close_focus);
            return;
        }
        self.full = true;
        let view = cx.entity();
        let weak = cx.weak_entity();
        let actions = self.full_actions.clone();
        let escape = weak.clone();
        open_focus(
            FocusOverlay::new(
                self.title.clone(),
                self.palette,
                FocusMode::Fill,
                move |_, _, _| view.clone(),
            )
            .actions(move |_, _| div().children(actions.as_ref().map(|build| build())))
            // The dialog hears Escape first: a band in progress takes it, and only an idle player leaves.
            .on_cancel(move |_, cx| escape.update(cx, |player, cx| player.escape(cx)).unwrap_or(true))
            .on_close(move |window, cx| {
                let _ = weak.update(cx, |player, cx| {
                    player.full = false;
                    player.settle(cx);
                    cx.notify()
                });
                window.refresh();
            }),
            window,
            cx,
        );
        cx.notify();
        window.refresh();
    }

    /// Escape: undoes the band work in progress and returns false, or returns true when there is none.
    fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.scrub.is_some() {
            if self.range_mode {
                self.cancel_drag(cx);
            } else {
                self.scrub = None;
            }
        } else if !self.snap.is_empty() {
            self.cancel_snap();
        } else if self.range_mode {
            self.toggle_range(cx);
        } else {
            return true;
        }
        cx.notify();
        false
    }

    /// Leaves no provisional band behind when the full screen view closes.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self.scrub.is_some() && self.range_mode {
            self.cancel_drag(cx);
        } else {
            self.scrub = None;
            self.cancel_snap();
        }
    }

    fn time_at(&self, bounds: Bounds<Pixels>, x: Pixels) -> u64 {
        let fraction = ((x - bounds.left()) / bounds.size.width.max(px(1.))).clamp(0., 1.);
        ((self.duration as f64 * f64::from(fraction)) as u64).min(self.duration.saturating_sub(1))
    }

    fn x_at(&self, bounds: Bounds<Pixels>, time: u64) -> Pixels {
        bounds.left() + bounds.size.width * (time as f32 / self.duration.max(1) as f32)
    }

    fn toggle_range(&mut self, cx: &mut Context<Self>) {
        self.range_mode = !self.range_mode;
        self.band = None;
        self.snap.clear();
        self.scrub = None;
        if self.range_mode && self.request.playing {
            self.request.playing = false;
            self.request.generation += 1;
            self.request.seek = Seek::Exact(self.painted.get().pts);
            self.run(cx);
        }
        cx.notify();
    }

    fn press_timeline(&mut self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        if self.duration == 0 || self.failed {
            return;
        }
        self.focus.focus(window, cx);
        let bounds = self.timeline.get();
        let time = self.time_at(bounds, x);
        self.last_band = self.band.filter(|band| band.end > band.start && self.snap.is_empty());
        let handle = self.band.filter(|_| self.range_mode).and_then(|band| self.handle_at(band, bounds, x));
        let scrub = match handle {
            _ if !self.range_mode => Scrub::Seek,
            Some(edge) => Scrub::Handle(edge),
            None => {
                self.band = Some(Band { start: time, end: time });
                Scrub::Select { anchor: time }
            }
        };
        self.scrub = Some(scrub);
        self.snap.clear();
        self.seek(Seek::Preview(time), cx);
    }

    /// The band edge a press grabs: the nearest within reach; when both are as near (a band of one frame),
    /// the side of the pointer, then the edge that has room to move.
    fn handle_at(&self, band: Band, bounds: Bounds<Pixels>, x: Pixels) -> Option<End> {
        let start = (self.x_at(bounds, band.start) - x).abs();
        let end = (self.x_at(bounds, band.end) - x).abs();
        let reach = px(HANDLE_PX);
        match (start <= reach, end <= reach) {
            (false, false) => None,
            (true, false) => Some(End::Start),
            (false, true) => Some(End::End),
            _ if start < end => Some(End::Start),
            _ if end < start => Some(End::End),
            _ if x < self.x_at(bounds, band.start) => Some(End::Start),
            _ if x > self.x_at(bounds, band.end) => Some(End::End),
            _ if band.end + 1 >= self.duration => Some(End::Start),
            _ => Some(End::End),
        }
    }

    // Moves the band edge the pointer holds; past the other edge, the pointer takes that one.
    fn stretch(&mut self, time: u64) {
        let (Some(scrub), Some(band)) = (self.scrub, self.band.as_mut()) else { return };
        let (start, end) = match scrub {
            Scrub::Seek => return,
            Scrub::Select { anchor } => (anchor, time),
            Scrub::Handle(End::Start) => (time, band.end),
            Scrub::Handle(End::End) => (band.start, time),
        };
        if let Scrub::Handle(edge) = scrub
            && start > end
        {
            self.scrub = Some(Scrub::Handle(if edge == End::Start { End::End } else { End::Start }));
        }
        *band = Band { start: start.min(end), end: start.max(end) };
    }

    fn drag_timeline(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.scrub.is_none() {
            return;
        }
        let time = self.time_at(self.timeline.get(), x);
        self.stretch(time);
        self.seek(Seek::Preview(time), cx);
    }

    fn release_timeline(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let time = self.time_at(self.timeline.get(), x);
        self.stretch(time);
        match self.scrub.take() {
            None => {}
            Some(Scrub::Seek) => self.seek(Seek::Exact(time), cx),
            Some(Scrub::Select { anchor }) => {
                self.snap = vec![End::Start, End::End];
                self.moved = if time >= anchor { End::End } else { End::Start };
                self.widened = 0;
                self.next_snap(cx);
            }
            Some(Scrub::Handle(edge)) => {
                self.snap = vec![edge];
                self.moved = edge;
                self.widened = 0;
                self.next_snap(cx);
            }
        }
    }

    /// Escape during a drag: the band goes back to how it was before the press.
    fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        self.scrub = None;
        self.snap.clear();
        self.band = self.last_band;
        let time = self.band.map_or(self.painted.get().pts, |band| band.end);
        self.seek(Seek::Exact(time), cx);
    }

    fn next_snap(&mut self, cx: &mut Context<Self>) {
        let (Some(band), Some(edge)) = (self.band, self.snap.first()) else { return };
        let time = if *edge == End::Start { band.start } else { band.end };
        self.snap_seek(Seek::Exact(time), cx);
    }

    /// A still frame arrived: the band edge waiting on it takes its timestamp.
    fn land(&mut self, pts: u64, cx: &mut Context<Self>) {
        if self.snap.is_empty() {
            return;
        }
        if self.request.generation != self.snap_generation {
            self.cancel_snap();
            return;
        }
        let Some(band) = self.band.as_mut() else {
            self.snap.clear();
            return;
        };
        match self.snap.remove(0) {
            End::Start => band.start = pts,
            End::End => band.end = pts,
        }
        if self.snap.is_empty() && band.end <= band.start {
            band.end = band.start;
            let start = band.start;
            // Both ends on one frame: the moved end steps to the neighbouring frame; at the clip end the start steps back.
            let step_end = self.widened == 0 && (self.moved == End::End || start == 0);
            let step_start = !step_end && self.widened < 2 && start > 0;
            self.widened += 1;
            if step_end {
                self.snap.push(End::End);
                self.snap_seek(Seek::Next(start), cx);
            } else if step_start {
                self.widened = 2;
                self.snap.push(End::Start);
                self.snap_seek(Seek::Exact(start - 1), cx);
            }
            return;
        }
        self.next_snap(cx);
    }

    fn comment(&mut self, point: Option<(f32, f32)>, window: &mut Window, cx: &mut App) {
        // Anchors come only from frames already shown: never while a seek is on its way.
        if self.seeking || !self.snap.is_empty() {
            return;
        }
        let stream_id = self.painted.get().stream_id.map(f64::from);
        // A pin on the frame keeps that frame's own time; only a frameless comment takes the band.
        let band = self.band.filter(|band| band.end > band.start && point.is_none());
        let mut anchors = vec![match band {
            Some(band) => ReviewAnchor::TimeRange {
                start_us: (band.start / 1_000) as f64,
                end_us: (band.end / 1_000) as f64,
                stream_id,
            },
            None => ReviewAnchor::Time { pts_us: self.position() as f64, stream_id },
        }];
        if let Some((x, y)) = point {
            anchors.push(ReviewAnchor::Point {
                x: f64::from(x),
                y: f64::from(y),
                w: None,
                h: None,
            });
        }
        match &self.anchor_target {
            AnchorTarget::Sink(sink) => sink(anchors, window, cx),
            AnchorTarget::Composer => {
                if let Some(desktop) = &self.desktop {
                    let label = match band {
                        Some(band) => format!("{}–{}", clock_centiseconds(band.start), clock_centiseconds(band.end)),
                        None => clock_centiseconds(self.painted.get().pts),
                    };
                    attach_anchor(desktop, &self.title, &label, &anchors, window, cx);
                }
            }
            AnchorTarget::Disabled => {}
        }
        // The sent band now shows as a committed mark, so range mode ends with it.
        if band.is_some() {
            self.band = None;
            self.range_mode = false;
        }
    }

    fn control(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        active: bool,
        disabled: bool,
    ) -> Button {
        let p = self.palette;
        Button::new(id)
            .small()
            .w(px(32.))
            .flex_none()
            .ghost()
            .cursor_pointer()
            .disabled(disabled)
            .accessibility_label(tr(label))
            .children(VideoAssets.load(icon.path().as_ref()).ok().flatten().map(|data| {
                gpui::svg().data(&data).size(px(16.)).text_color(if disabled {
                    p.faint
                } else if active {
                    p.accent
                } else {
                    p.ink
                })
            }))
    }

    fn timeline(&self, pts: u64, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.palette;
        let duration = self.duration;
        let enabled = duration > 0 && !self.failed;
        let fraction = move |time: u64| (time as f32 / duration.max(1) as f32).clamp(0., 1.);
        let measure = self.timeline.clone();
        let weak = cx.weak_entity();
        let band = self.band;
        let range_mode = self.range_mode;
        let marks: Vec<(u64, Option<u64>)> = self
            .review_marks
            .iter()
            .map(|mark| (mark.pts_us * 1_000, mark.end_us.map(|end| end * 1_000)))
            .collect();
        let surface = canvas(
            move |bounds, window, _| {
                measure.set(bounds);
                enabled.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
            },
            move |bounds, hitbox, window, _| {
                let x = |time: u64| bounds.left() + bounds.size.width * fraction(time);
                let mid = bounds.center().y;
                let lane = |left: Pixels, right: Pixels, height: Pixels| {
                    Bounds::new(point(left, mid - height / 2.), size((right - left).max(px(0.)), height))
                };
                window.paint_quad(fill(lane(bounds.left(), bounds.right(), px(4.)), p.line).corner_radii(px(2.)));
                // Progress stays neutral so accent marks and the band read on top of it.
                if enabled {
                    window.paint_quad(fill(lane(bounds.left(), x(pts), px(4.)), p.muted).corner_radii(px(2.)));
                }
                for (start, end) in marks.iter().filter(|_| enabled) {
                    match end {
                        Some(end) => {
                            let (left, right) = (x(*start), x(*end).max(x(*start) + px(2.)));
                            window.paint_quad(fill(lane(left, right, px(12.)), p.accent.opacity(0.3)).corner_radii(px(2.)));
                            for edge in [left, right - px(1.)] {
                                window.paint_quad(fill(lane(edge, edge + px(1.), px(12.)), p.accent));
                            }
                        }
                        None => window.paint_quad(fill(lane(x(*start) - px(1.), x(*start) + px(1.), px(12.)), p.accent)),
                    }
                }
                if let Some(band) = band {
                    let (left, right) = (x(band.start), x(band.end).max(x(band.start) + px(2.)));
                    window.paint_quad(fill(lane(left, right, bounds.size.height), p.accent.opacity(0.28)).corner_radii(px(3.)));
                    for edge in [left, right] {
                        window.paint_quad(
                            fill(lane(edge - px(2.), edge + px(2.), bounds.size.height), p.accent).corner_radii(px(2.)),
                        );
                    }
                }
                if enabled {
                    let center = point(x(pts), mid);
                    let radius = px(6.);
                    window.paint_quad(gpui::quad(
                        Bounds::new(center - point(radius, radius), size(radius * 2., radius * 2.)),
                        gpui::Corners::all(radius),
                        p.surface,
                        gpui::Edges::all(px(2.)),
                        p.accent,
                        gpui::BorderStyle::Solid,
                    ));
                }
                let Some(hitbox) = hitbox else { return };
                window.set_cursor_style(
                    if range_mode { CursorStyle::Crosshair } else { CursorStyle::PointingHand },
                    &hitbox,
                );
                let down = weak.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                        let _ = down.update(cx, |this, cx| this.press_timeline(event.position.x, window, cx));
                        cx.stop_propagation();
                    }
                });
                let moving = weak.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                        let _ = moving.update(cx, |this, cx| this.drag_timeline(event.position.x, cx));
                    }
                });
                let up = weak.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = up.update(cx, |this, cx| this.release_timeline(event.position.x, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        let mut hover = Vec::new();
        for mark in self.review_marks.iter().filter(|_| enabled) {
            let start = fraction(mark.pts_us * 1_000);
            let label = trf("Comment {n}", &[("n", &mark.number)]);
            let el = tip(("video-mark", mark.number), label, p, div().size_full(), window, cx)
                .absolute()
                .top(px(5.))
                .bottom(px(5.))
                .left(relative(start));
            hover.push(match mark.end_us {
                Some(end) => el.w(relative(fraction(end * 1_000) - start)).min_w(px(6.)),
                None => el.w(px(8.)).ml(px(-4.)),
            });
        }
        div()
            .id("video-timeline")
            .relative()
            .flex_1()
            .min_w(px(32.))
            .h(px(24.))
            .mx(px(6.))
            .role(gpui::Role::Slider)
            .aria_label(tr("Position"))
            .aria_value(clock_centiseconds(pts))
            .child(surface)
            .children(hover)
    }
}

fn clock_centiseconds(ns: u64) -> String {
    let cents = ns.saturating_add(5_000_000) / 10_000_000;
    format!(
        "{}:{:02}.{:02}",
        cents / 6000,
        cents / 100 % 60,
        cents % 100
    )
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let full = self.full || self.gallery;
        let playing = self.request.playing;
        let ready = self.picture.is_some() && !self.failed;
        let pts = self.picture.as_ref().map_or(0, |frame| frame.pts);
        let frame = self.picture.clone();
        let painted = self.painted.clone();
        let weak = cx.weak_entity();
        let current = self.request.size;
        let stats = self.stats.clone();
        let mark = self.mark;
        let marks = self.review_marks.clone();
        let stream_id = self.picture.as_ref().and_then(|frame| frame.stream_id);
        let pin = self.pin;
        let surface = canvas(
            {
                let frame = frame.clone();
                move |bounds, window, _| {
                    let rect = frame.as_ref().map_or(bounds, |frame| frame.fitted(bounds));
                    let visible = rect.intersect(&window.content_mask().bounds);
                    let hitbox = (pin && frame.is_some() && !visible.is_empty())
                        .then(|| window.insert_hitbox(visible, HitboxBehavior::Normal));
                    (rect, hitbox)
                }
            },
            move |bounds, (rect, hitbox), window, cx| {
                if !window.content_mask().bounds.intersects(&bounds) {
                    return;
                }
                let factor = window.scale_factor();
                let pixel_size = (
                    (f32::from(bounds.size.width) * factor).round() as i32,
                    (f32::from(bounds.size.height) * factor).round() as i32,
                );
                if pixel_size != (current[0], current[1]) && pixel_size.0 > 1 && pixel_size.1 > 1 {
                    let weak = weak.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |this, _| {
                            this.request.size = pixel_size.into();
                            this.send()
                        });
                    });
                }
                if let Some(frame) = &frame {
                    frame.paint(rect, window, stats.as_ref());
                }
                let at = pts / 1_000;
                let points = marks
                    .iter()
                    .filter(|mark| mark.end_us.map_or(mark.pts_us == at, |end| (mark.pts_us..=end).contains(&at)))
                    .filter_map(|mark| mark.point);
                for (x, y) in mark.into_iter().chain(points) {
                    let radius = px(6.);
                    let center = rect.origin + point(rect.size.width * x, rect.size.height * y);
                    let dot = Bounds::new(
                        center - point(radius, radius),
                        size(radius * 2., radius * 2.),
                    );
                    window.with_content_mask(Some(gpui::ContentMask { bounds: rect }), |window| {
                        window.paint_quad(gpui::quad(
                            dot,
                            gpui::Corners::all(radius),
                            p.accent,
                            gpui::Edges::all(px(2.)),
                            gpui::white(),
                            gpui::BorderStyle::Solid,
                        ));
                    });
                }
                painted.set(Painted { at: Instant::now(), pts, stream_id });
                if let Some(hitbox) = hitbox {
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if !phase.bubble() || event.button != MouseButton::Left || !hitbox.is_hovered(window) {
                            return;
                        }
                        let _ = weak.update(cx, |this, cx| {
                            if !this.pin {
                                return;
                            }
                            let mark = (
                                (event.position.x - rect.left()) / rect.size.width,
                                (event.position.y - rect.top()) / rect.size.height,
                            );
                            if matches!(this.anchor_target, AnchorTarget::Composer) {
                                this.mark = Some(mark);
                            }
                            this.comment(Some(mark), window, cx);
                            this.pin = false;
                            cx.stop_propagation();
                            cx.notify();
                        });
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let start = (ready && !playing && !self.pin && self.mark.is_none() && self.worker.is_none()).then(|| {
            let button = Button::new("video-start")
                .rounded_full()
                .icon(IconName::Play)
                .accessibility_label(tr("Play"))
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.play(window, cx)
                }));
            tip("video-start-tip", tr("Play"), p, button, window, cx)
        });
        let stage = div()
            .id("video-stage")
            .relative()
            .w_full()
            .bg(p.soft)
            .overflow_hidden()
            .when(full, |el| el.flex_1().min_h_0())
            .when(!full, |el| el.aspect_ratio(16. / 9.))
            .children((!self.failed).then_some(surface))
            .when(self.failed, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.red)
                        .child(tr("Could not load the video")),
                )
            })
            .when(!ready && !self.failed, |el| {
                el.child(div().absolute().inset_0().flex().items_center().justify_center().gap(px(8.)).child(
                    crate::dock::led::Led::new("video-loading", crate::dock::led::LedPattern::Calm, p.accent, p.line,
                        !cx.reduce_motion()).in_slot(10.),
                ).child(tr("Loading…")))
            })
            .children(start.map(|start| {
                div().absolute().inset_0().flex().items_center().justify_center().child(start)
            }))
            .when(self.pin, |el| el.cursor(gpui::CursorStyle::Crosshair))
            .when(!self.pin, |el| {
                el.on_click(cx.listener(|this, _, window, cx| {
                    if this.picture.is_some() {
                        this.play(window, cx)
                    }
                }))
            });
        let muted = self.request.muted;
        let play_label = if playing { "Pause" } else { "Play" };
        let play = Button::new("video-play")
            .rounded_full()
            .size(px(34.))
            .flex_none()
            .cursor_pointer()
            .icon(if playing { IconName::Pause } else { IconName::Play })
            .disabled(!ready && !playing)
            .accessibility_label(tr(play_label))
            .on_click(cx.listener(|this, _, window, cx| this.play(window, cx)));
        let sound_label = if muted { "Unmute" } else { "Mute" };
        let sound = self
            .control("video-sound", if muted { IconName::VolumeX } else { IconName::Volume2 }, sound_label, false, !ready)
            .on_click(cx.listener(|this, _, _, cx| {
                this.request.muted = !this.request.muted;
                this.send();
                cx.notify()
            }));
        let clock = div()
            .flex_none()
            .text_xs()
            .text_color(p.muted)
            .font_family(CODE_FONT)
            .whitespace_nowrap()
            .ml(px(4.))
            .child(format!("{} / {}", clock_centiseconds(pts), clock_centiseconds(self.duration)));
        let prev = self
            .control("video-prev", IconName::StepBack, "Previous frame", false, pts == 0 || !ready)
            .on_click(cx.listener(|this, _, _, cx| this.seek(Seek::Exact(this.painted.get().pts.saturating_sub(1)), cx)));
        let next = self
            .control("video-next", IconName::StepForward, "Next frame", false, !ready)
            .on_click(cx.listener(|this, _, _, cx| this.seek(Seek::Next(this.painted.get().pts), cx)));
        let repeat = self
            .control("video-loop", IconName::Repeat, "Loop", self.request.looping, !ready)
            .on_click(cx.listener(|this, _, _, cx| {
                this.request.looping = !this.request.looping;
                this.send();
                cx.notify()
            }));
        let timeline = self.timeline(pts, window, cx);
        // Review cards and narrow cards wrap their controls, so the timeline gets a row of its own there.
        let wrap = !matches!(self.anchor_target, AnchorTarget::Composer)
            || (self.width.get() > px(0.) && self.width.get() < px(ROW_TIMELINE_PX));
        let (inline_timeline, timeline_row) = if wrap {
            (None, Some(div().flex().px(px(10.)).pt(px(8.)).border_t_1().border_color(p.line).child(timeline)))
        } else {
            (Some(timeline), None)
        };
        let mut bar = div()
            .flex()
            .when(wrap, |bar| bar.flex_wrap().py(px(6.)))
            .when(!wrap, |bar| bar.py(px(10.)).border_t_1().border_color(p.line))
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .child(tip("video-play-tip", tr(play_label), p, play, window, cx))
            .child(tip("video-sound-tip", tr(sound_label), p, sound, window, cx))
            .child(clock)
            .children(inline_timeline)
            .child(tip("video-prev-tip", tr("Previous frame"), p, prev, window, cx))
            .child(tip("video-next-tip", tr("Next frame"), p, next, window, cx))
            .child(tip("video-loop-tip", tr("Loop"), p, repeat, window, cx));
        if self.desktop.is_some() {
            let copy = self
                .control("video-copy", IconName::Copy, "Copy frame", false, !ready || playing || self.seeking)
                .on_click(cx.listener(|this, _, window, cx| {
                    let Some(desktop) = this.desktop.clone() else {
                        return;
                    };
                    let uri = this.uri.clone();
                    let pts = this.painted.get().pts;
                    crate::conversation::images::copy_png(
                        move || engine::png(&uri, pts),
                        desktop,
                        window,
                        cx,
                    );
                }));
            bar = bar.child(tip("video-copy-tip", tr("Copy frame"), p, copy, window, cx));
        }
        if matches!(self.anchor_target, AnchorTarget::Sink(_)) {
            let range = self
                .control("video-range", IconName::RulerDimensionLine, "Select range", self.range_mode, !ready || self.duration == 0)
                .selected(self.range_mode)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_range(cx)));
            bar = bar.child(tip("video-range-tip", tr("Select range"), p, range, window, cx));
        }
        if matches!(self.anchor_target, AnchorTarget::Sink(_))
            || (self.desktop.is_some() && matches!(self.anchor_target, AnchorTarget::Composer))
        {
            let ranged = self.band.is_some_and(|band| band.end > band.start);
            let label = match (self.pin, ranged) {
                (true, true) => "Comment with range only",
                (true, false) => "Comment with time only",
                (false, true) => "Comment on range",
                (false, false) => "Comment at this frame",
            };
            let comment = self
                .control("video-comment", IconName::MessageSquarePlus, label, self.pin, !ready || self.seeking || !self.snap.is_empty())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pin = !this.pin;
                    if !this.pin {
                        this.comment(None, window, cx)
                    } else if this.request.playing {
                        this.request.playing = false;
                        this.request.generation += 1;
                        this.request.seek = Seek::Exact(this.painted.get().pts);
                        this.run(cx);
                    }
                    cx.notify();
                }));
            bar = bar.child(tip("video-comment-tip", tr(label), p, comment, window, cx));
        }
        if (!self.header || full) && (self.outside.is_some() || self.uri.starts_with("file://")) {
            let outside = self
                .control("video-outside", IconName::ExternalLink, "Open outside", false, false)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let (Some(desktop), Some((session, path))) = (&this.desktop, &this.outside) {
                        let _ = desktop.update(cx, |app, _| {
                            app.request(crate::protocol::ClientMessage::OpenLocal {
                                session_id: session.clone(),
                                path: path.clone(),
                            })
                        });
                    } else if this.uri.starts_with("file://") {
                        cx.open_url(&this.uri)
                    }
                }));
            bar = bar.child(tip("video-outside-tip", tr("Open outside"), p, outside, window, cx));
        }
        if !self.gallery && (!self.header || self.full) {
            let label = tr(if self.full {
                "Exit full screen"
            } else {
                "Full screen"
            });
            let toggle = Button::new("video-full")
                .small()
                .ghost()
                .cursor_pointer()
                .icon(if self.full {
                    IconName::Minimize
                } else {
                    IconName::Maximize
                })
                .accessibility_label(label)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_full(window, cx)));
            bar = bar.child(tip("video-full-tip", label, p, toggle, window, cx));
        }
        div()
            .id("video-playback")
            .w_full()
            .bg(p.surface)
            .track_focus(&self.focus)
            .tab_stop(true)
            .role(gpui::Role::Group)
            .aria_label(self.title.clone())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.alt || key.modifiers.control || key.modifiers.platform {
                    return;
                }
                match key.key.as_str() {
                    "left" | "right" if this.duration > 0 => {
                        let pts = this.painted.get().pts;
                        let target = if key.key == "left" {
                            pts.saturating_sub(5_000_000_000)
                        } else {
                            (pts + 5_000_000_000).min(this.duration - 1)
                        };
                        this.seek(Seek::Exact(target), cx);
                    }
                    "space" if this.focus.is_focused(window) && this.picture.is_some() => {
                        this.play(window, cx)
                    }
                    // In full screen the dialog's cancel hook handles Escape, so it runs only once.
                    "escape" if !this.full => {
                        if this.escape(cx) {
                            return;
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .when(full, |el| el.h_full().flex().flex_col())
            .child(stage)
            .children(timeline_row)
            .child(bar)
            .child(canvas(
                {
                    let width = self.width.clone();
                    let weak = cx.weak_entity();
                    move |bounds, window, cx| {
                        let old = width.replace(bounds.size.width);
                        // Crossing the threshold changes the layout, so draw once more with the new width.
                        if (old < px(ROW_TIMELINE_PX)) != (bounds.size.width < px(ROW_TIMELINE_PX)) {
                            let weak = weak.clone();
                            window.defer(cx, move |_, cx| {
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            });
                        }
                    }
                },
                |_, _, _, _| {},
            ).absolute().inset_0())
    }
}

pub(crate) fn open_recording(
    uri: String,
    title: String,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) {
    // Recordings live in the Browser cache, outside every session folder, so open-local would refuse them.
    // The title is what the user reads (name, date, length); file paths stay out of it.
    let player = cx.new(|cx| Player::new(uri, title.into(), Some(desktop), palette, window, cx));
    player.update(cx, |player, cx| player.toggle_full(window, cx));
}

pub(crate) fn open_dev(arg: &str, window: &mut Window, cx: &mut App) {
    if !std::path::Path::new(arg).is_absolute() {
        return;
    }
    let Ok(uri) = gpui::http_client::Url::from_file_path(arg) else {
        return;
    };
    let title = std::path::Path::new(arg)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let autoplay = std::env::var("TARCSWEB_MEDIA_AUTOPLAY").as_deref() == Ok("1");
    let cycles = std::env::var("TARCSWEB_MEDIA_CYCLES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok());
    window
        .spawn(cx, async move |cx| {
            for _ in 0..cycles.unwrap_or(1) {
                if cx
                    .update(|window, cx| {
                        let player = cx.new(|cx| {
                            Player::new(
                                uri.to_string(),
                                title.clone().into(),
                                crate::media::audio::dev_desktop(window, cx),
                                Palette::new(crate::theme::Appearance::from_env()),
                                window,
                                cx,
                            )
                        });
                        player.update(cx, |player, cx| {
                            player.toggle_full(window, cx);
                            if autoplay {
                                player.play(window, cx)
                            }
                        });
                    })
                    .is_err()
                {
                    break;
                }
                if cycles.is_some() {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    if cx.update(close_focus).is_err() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                }
            }
        })
        .detach();
}
