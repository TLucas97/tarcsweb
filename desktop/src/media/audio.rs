mod input;
mod pcm;

pub(super) use input::{dev_desktop, read_media};

use super::{AnchorTarget, attach_anchor};
use crate::protocol::ReviewAnchor;
use crate::{
    conversation::images::ConversationImage,
    i18n::{tr, trf},
    protocol::GenImage,
    shell::Desktop,
    theme::{
        Appearance, CODE_FONT, Palette,
        focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
        tooltip::tip,
    },
};
use gpui::{
    App, AppContext as _, AssetSource as _, Bounds, Context, DispatchPhase, ElementId, Entity,
    FocusHandle, InteractiveElement as _, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Render, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, WeakEntity, Window, canvas, div, fill, point, prelude::FluentBuilder as _,
    px, size,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use pcm::{DecodeError, Pcm};
use rodio::{OutputStream, Sink};
use std::{
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::Arc,
    time::Duration,
};

gpui_kit_assets::icon_assets!(AudioAssets, [Repeat, CirclePlay, Eraser, MessageSquarePlus]);

pub(crate) fn open_dev(arg: &str, window: &mut Window, cx: &mut App) {
    if arg.is_empty() {
        return;
    }
    let Some(desktop) = dev_desktop(window, cx) else {
        return;
    };
    let palette = Palette::new(Appearance::from_env());
    let capture = std::env::var("TARCSWEB_GPUI_MEDIA_STATE").ok();
    let input = ConversationImage::Local(arg.into());
    let name = file_name(arg);
    let title = trf("Review audio · {file}", &[("file", &name)]);
    if let Some(state) = capture
        .as_deref()
        .and_then(|state| state.strip_prefix("inline"))
    {
        let arg_path = SharedString::from(arg.to_owned());
        let capture = state.strip_prefix('-').map(str::to_owned);
        open_focus(
            FocusOverlay::new(title, palette, FocusMode::Fill, move |_, _, _| {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.))
                    .child(
                        div()
                            .w(px(660.))
                            .max_w_full()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(palette.line)
                            .overflow_hidden()
                            .child(AudioCard {
                                input: input.clone(),
                                src: None,
                                id: "audio-inline-preview".into(),
                                path: arg_path.clone(),
                                name: name.clone(),
                                desktop: desktop.clone(),
                                palette,
                                capture: capture.clone(),
                                anchor_target: AnchorTarget::default(),
                                review_ranges: Vec::new(),
                            }),
                    )
            }),
            window,
            cx,
        );
        return;
    }
    let player = cx.new(|cx| Player::new(input, name, desktop, palette, false, capture, cx));
    let focus = player.read(cx).focus.clone();
    show_overlay(player, title, palette, window, cx);
    focus.focus(window, cx);
}

const CARD_HEIGHT: Pixels = px(204.);

pub(crate) fn card(
    image: &GenImage,
    id: impl Into<ElementId>,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
) -> AudioCard {
    AudioCard {
        input: ConversationImage::Local(image.local_path.as_ref().unwrap_or(&image.path).into()),
        src: image
            .src
            .starts_with("/files/")
            .then(|| image.src.clone().into()),
        name: file_name(&image.path),
        path: image.path.clone().into(),
        id: id.into(),
        desktop,
        palette,
        capture: None,
        anchor_target: AnchorTarget::default(),
        review_ranges: Vec::new(),
    }
}

#[derive(IntoElement)]
pub(crate) struct AudioCard {
    input: ConversationImage,
    src: Option<SharedString>,
    id: ElementId,
    path: SharedString,
    name: SharedString,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    capture: Option<String>,
    anchor_target: AnchorTarget,
    review_ranges: Vec<ReviewAnchor>,
}

impl AudioCard {
    pub(crate) fn name(mut self, name: SharedString) -> Self {
        self.name = name;
        self
    }

    pub(crate) fn anchor_target(mut self, target: AnchorTarget) -> Self {
        self.anchor_target = target;
        self
    }

    pub(crate) fn review_ranges(mut self, ranges: Vec<ReviewAnchor>) -> Self {
        self.review_ranges = ranges;
        self
    }
}

impl RenderOnce for AudioCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let input = match (self.src, crate::live_frame::origin(&self.desktop, cx)) {
            _ if !matches!(self.anchor_target, AnchorTarget::Composer)
                && matches!(&self.input, ConversationImage::Local(path) if path.is_file()) => self.input,
            (Some(src), Some(origin)) => ConversationImage::Remote(format!("{origin}{src}").into()),
            _ => self.input,
        };
        let palette = self.palette;
        // The gallery viewer already supplies the full-screen frame and close control.
        let inline =
            !matches!(&self.id, ElementId::NamedInteger(name, _) if name == "gallery-audio");
        let player = window.use_keyed_state((self.id, self.path), cx, |_, cx| {
            Player::new(
                input.clone(),
                self.name.clone(),
                self.desktop,
                palette,
                inline,
                self.capture,
                cx,
            )
        });
        player.update(cx, |player, _| {
            player.palette = palette;
            player.name = self.name;
            player.anchor_target = self.anchor_target;
            player.review_ranges = self.review_ranges.into();
            if player.pending.is_some() {
                player.pending = Some(input);
            }
        });
        if player.read(cx).expanded {
            div().h(CARD_HEIGHT).into_any_element()
        } else {
            player.into_any_element()
        }
    }
}

pub(super) fn file_name(path: &str) -> SharedString {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_owned()
        .into()
}

fn show_overlay(
    player: Entity<Player>,
    title: String,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let closing = player.downgrade();
    open_focus(
        FocusOverlay::new(title, palette, FocusMode::Fill, move |_, _, _| {
            player.clone()
        })
        .on_close(move |window, cx| {
            let _ = closing.update(cx, |player, cx| {
                player.expanded = false;
                if !player.inline {
                    player.playback = None;
                    player.ticker = None;
                }
                cx.notify();
            });
            window.refresh();
        }),
        window,
        cx,
    );
}

struct Playback {
    sink: Sink,
    _stream: Arc<OutputStream>,
    span: Range<usize>,
    repeat: bool,
    playing: bool,
}

struct Drag {
    bounds: Bounds<Pixels>,
    origin: Pixels,
    frame: usize,
}

struct Player {
    pending: Option<ConversationImage>,
    capture: Option<String>,
    inline: bool,
    expanded: bool,
    pcm: Option<Arc<Pcm>>,
    load_error: Option<DecodeError>,
    output_error: bool,
    focus: FocusHandle,
    desktop: WeakEntity<Desktop>,
    anchor_target: AnchorTarget,
    review_ranges: std::rc::Rc<[ReviewAnchor]>,
    name: SharedString,
    palette: Palette,
    selection: Option<Range<usize>>,
    drag: Option<Drag>,
    cursor: usize,
    playback: Option<Playback>,
    ticker: Option<Task<()>>,
}

impl Player {
    fn new(
        input: ConversationImage,
        name: SharedString,
        desktop: WeakEntity<Desktop>,
        palette: Palette,
        inline: bool,
        capture: Option<String>,
        cx: &Context<Self>,
    ) -> Self {
        Self {
            pending: Some(input),
            capture,
            inline,
            expanded: false,
            pcm: None,
            load_error: None,
            output_error: false,
            focus: cx.focus_handle(),
            desktop,
            anchor_target: AnchorTarget::default(),
            review_ranges: std::rc::Rc::default(),
            name,
            palette,
            selection: None,
            drag: None,
            cursor: 0,
            playback: None,
            ticker: None,
        }
    }

    fn load(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(input) = self.pending.take() else {
            return;
        };
        let capture = self.capture.take();
        let decode = cx.background_executor().spawn(async move {
            catch_unwind(AssertUnwindSafe(|| {
                let bytes = read_media(input).map_err(|error| match error {
                    input::ReadError::Invalid => DecodeError::Invalid,
                    input::ReadError::TooLarge => DecodeError::TooLarge,
                })?;
                Pcm::decode(bytes, true).map(Arc::new)
            }))
            .ok()
        });
        cx.spawn_in(window, async move |player, cx| {
            let (pcm, load_error) = match decode.await.unwrap_or(Err(DecodeError::Invalid)) {
                Ok(pcm) => (Some(pcm), None),
                Err(error) => (None, Some(error)),
            };
            let _ = cx.update(|window, cx| {
                let _ = player.update(cx, |player, cx| {
                    player.load_error = load_error;
                    if let (Some(state @ ("range" | "playing" | "looping" | "full")), Some(pcm)) =
                        (capture.as_deref(), pcm.as_ref())
                    {
                        let frame = |seconds: f64| (f64::from(pcm.sample_rate) * seconds) as usize;
                        let long = state == "playing";
                        let start = frame(if long { 0.4 } else { 1.2 });
                        let end = frame(if long { 4.2 } else { 2.05 }).min(pcm.frames());
                        if start < end {
                            player.cursor = start;
                            player.selection = Some(start..end);
                        }
                    }
                    player.pcm = pcm;
                    if player.pcm.is_some() && capture.as_deref() == Some("full") {
                        player.expand(window, cx);
                    }
                    if matches!(capture.as_deref(), Some("playing" | "looping")) {
                        player.play_range(capture.as_deref() == Some("looping"), cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn expand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.expanded = true;
        self.drag = None;
        let title = trf("Review audio · {file}", &[("file", &self.name)]);
        show_overlay(cx.entity(), title, self.palette, window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn start(&mut self, span: Range<usize>, repeat: bool, cx: &mut Context<Self>) {
        if span.is_empty() {
            return;
        }
        let Some(pcm) = &self.pcm else { return };
        self.playback = None;
        self.ticker = None;
        let Some((sink, stream)) = self
            .desktop
            .update(cx, |desktop, _| desktop.review_audio_sink())
            .ok()
            .flatten()
        else {
            self.output_error = true;
            cx.notify();
            return;
        };
        sink.append(pcm.slice(span.clone(), repeat));
        self.output_error = false;
        self.cursor = span.start;
        self.playback = Some(Playback {
            sink,
            _stream: stream,
            span,
            repeat,
            playing: true,
        });
        self.run_clock(cx);
    }

    fn run_clock(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().clone();
        self.ticker = Some(cx.spawn(async move |me, cx| {
            loop {
                timer.timer(Duration::from_millis(33)).await;
                if me.update(cx, |player, cx| player.update_clock(cx)).ok() != Some(true) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn update_clock(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(pcm), Some(playback)) = (&self.pcm, &self.playback) else {
            return false;
        };
        let finished = playback.sink.empty();
        let elapsed = (playback.sink.get_pos().as_secs_f64() * f64::from(pcm.sample_rate)) as usize;
        let count = playback.span.len();
        let cursor = if finished {
            playback.span.end
        } else {
            playback.span.start
                + if playback.repeat {
                    elapsed % count
                } else {
                    elapsed.min(count)
                }
        };
        if finished {
            self.playback = None;
        }
        if cursor != self.cursor || finished {
            self.cursor = cursor;
            cx.notify();
        }
        !finished
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if let Some(playback) = &mut self.playback {
            playback.playing = !playback.playing;
            if playback.playing {
                playback.sink.play();
                self.run_clock(cx);
            } else {
                playback.sink.pause();
                self.ticker = None;
                self.update_clock(cx);
                cx.notify();
            }
        } else if let Some(pcm) = &self.pcm {
            if let Some(selection) = self.selection.clone() {
                self.start(selection, false, cx);
                return;
            }
            let end = pcm.frames();
            self.start(
                if self.cursor < end { self.cursor } else { 0 }..end,
                false,
                cx,
            );
        }
    }

    fn play_range(&mut self, repeat: bool, cx: &mut Context<Self>) {
        if repeat
            && self
                .playback
                .as_ref()
                .is_some_and(|playback| playback.repeat)
        {
            self.playback = None;
            self.ticker = None;
            cx.notify();
        } else if let Some(selection) = self.selection.clone() {
            self.start(selection, repeat, cx);
        }
    }

    fn seek(&mut self, frame: usize, cx: &mut Context<Self>) {
        let Some(pcm) = &self.pcm else { return };
        let playing = self
            .playback
            .as_ref()
            .is_some_and(|playback| playback.playing);
        self.playback = None;
        self.ticker = None;
        self.cursor = frame;
        if playing && frame < pcm.frames() {
            self.start(frame..pcm.frames(), false, cx);
        } else {
            cx.notify();
        }
    }

    fn clear_range(&mut self, cx: &mut Context<Self>) {
        self.selection = None;
        self.playback = None;
        self.ticker = None;
        cx.notify();
    }

    fn frame_at(&self, bounds: Bounds<Pixels>, x: Pixels) -> usize {
        let fraction = ((x - bounds.left()) / bounds.size.width.max(px(1.))).clamp(0., 1.);
        self.pcm.as_ref().map_or(0, |pcm| {
            (pcm.frames() as f64 * f64::from(fraction)).round() as usize
        })
    }

    fn drag_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else { return };
        if (x - drag.origin).abs() < px(3.) {
            return;
        }
        let frame = self.frame_at(drag.bounds, x);
        let selection = (frame != drag.frame).then(|| frame.min(drag.frame)..frame.max(drag.frame));
        if selection != self.selection {
            self.selection = selection;
            cx.notify();
        }
    }

    fn release(&mut self, x: Pixels, cx: &mut Context<Self>) {
        self.drag_to(x, cx);
        if let Some(drag) = self.drag.take() {
            if (x - drag.origin).abs() < px(3.) {
                self.selection = None;
                self.seek(self.frame_at(drag.bounds, x), cx);
            } else {
                cx.notify();
            }
        }
    }

    fn comment(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(range), Some(pcm)) = (&self.selection, &self.pcm) {
            let label = range_label(range, pcm.sample_rate);
            let desktop = self.desktop.clone();
            let name = self.name.clone();
            let anchor = ReviewAnchor::Range {
                start_sample: range.start as f64,
                end_sample: range.end as f64,
                sample_rate: f64::from(pcm.sample_rate),
            };
            let target = self.anchor_target.clone();
            let expanded = self.expanded || !self.inline;
            window.defer(cx, move |window, cx| {
                if matches!(target, AnchorTarget::Disabled) {
                    return;
                }
                if expanded {
                    close_focus(window, cx);
                }
                match target {
                    AnchorTarget::Sink(sink) => sink(vec![anchor], window, cx),
                    AnchorTarget::Composer => attach_anchor(&desktop, &name, &label, &[anchor], window, cx),
                    AnchorTarget::Disabled => {}
                }
            });
        }
    }

    fn waveform(&self, pcm: Arc<Pcm>, cx: &Context<Self>) -> impl IntoElement {
        let selection = self.selection.clone();
        let saved = self.review_ranges.iter().filter_map(|anchor| match anchor {
            ReviewAnchor::Range { start_sample, end_sample, sample_rate } if *sample_rate > 0. => {
                let frame = |sample| ((sample / sample_rate * f64::from(pcm.sample_rate)) as usize).min(pcm.frames());
                let range = frame(*start_sample)..frame(*end_sample);
                (range.start < range.end).then_some(range)
            }
            _ => None,
        }).collect::<Vec<_>>();
        let cursor = self.cursor;
        let palette = self.palette;
        let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
        let layout = bounds.clone();
        let move_player = cx.weak_entity();
        let release_player = move_player.clone();
        let focus = self.focus.clone();
        div()
            .id("review-waveform")
            .aria_label(tr("Audio waveform"))
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .rounded(px(8.))
            .bg(palette.soft)
            .cursor(gpui::CursorStyle::Crosshair)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |player, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    focus.focus(window, cx);
                    let bounds = bounds.get();
                    if player.selection.is_some() {
                        player.clear_range(cx);
                    }
                    player.drag = Some(Drag {
                        bounds,
                        origin: event.position.x,
                        frame: player.frame_at(bounds, event.position.x),
                    });
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    move |bounds, _, _| layout.set(bounds),
                    move |bounds, (), window, _| {
                        paint_waveform(bounds, &pcm, saved.iter().chain(selection.iter()), cursor, palette, window);
                        let moved = move_player.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture
                                && event.pressed_button == Some(MouseButton::Left)
                            {
                                let _ = moved
                                    .update(cx, |player, cx| player.drag_to(event.position.x, cx));
                            }
                        });
                        let released = release_player.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                            {
                                let _ = released
                                    .update(cx, |player, cx| player.release(event.position.x, cx));
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

fn glyph(icon: IconName, color: gpui::Hsla) -> Option<gpui::Svg> {
    AudioAssets
        .load(icon.path().as_ref())
        .ok()
        .flatten()
        .map(|data| gpui::svg().data(&data).size(px(16.)).text_color(color))
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let compact = self.inline && !self.expanded;
        let playing = self
            .playback
            .as_ref()
            .is_some_and(|playback| playback.playing);
        let looping = self
            .playback
            .as_ref()
            .is_some_and(|playback| playback.repeat);
        let selected = self.selection.is_some();
        let ready = self.pcm.is_some();
        let action = tr(if playing { "Pause" } else { "Play" });
        let readout = self.pcm.as_ref().map_or_else(
            || "0:00.00 / 0:00.00".to_owned(),
            |pcm| {
                format!(
                    "{} / {}",
                    timestamp(self.cursor, pcm.sample_rate),
                    timestamp(pcm.frames(), pcm.sample_rate),
                )
            },
        );
        let range = self
            .pcm
            .as_ref()
            .zip(self.selection.as_ref())
            .map(|(pcm, range)| range_label(range, pcm.sample_rate));
        let empty_range = readout.replace(" / ", "–");
        let time = |value: String| {
            div()
                .flex_none()
                .text_xs()
                .text_color(p.muted)
                .font_family(CODE_FONT)
                .child(value)
        };
        let play = Button::new("audio-play")
            .ghost()
            .small()
            .size(px(34.))
            .rounded_full()
            .icon(if playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .bg(p.soft)
            .text_color(if ready { p.ink } else { p.faint })
            .accessibility_label(action)
            .disabled(!ready)
            .on_click(cx.listener(|player, _, window, cx| {
                player.focus.focus(window, cx);
                player.toggle(cx);
            }));
        let play = tip("audio-play-tip", action, p, play, window, cx);
        let loop_label = tr(if looping {
            "Stop looping"
        } else {
            "Loop range"
        });
        let icon_button = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id)
                .ghost()
                .small()
                .size(px(30.))
                .disabled(!selected)
                .accessibility_label(tr(label))
                .children(glyph(icon, if selected { p.ink } else { p.faint }))
        };
        let play_range = icon_button("audio-range", IconName::CirclePlay, "Play range")
            .on_click(cx.listener(|player, _, _, cx| player.play_range(false, cx)));
        let repeat = Button::new("audio-loop")
            .small()
            .size(px(30.))
            .children(glyph(IconName::Repeat, if looping { p.accent_text } else { p.muted }))
            .accessibility_label(loop_label)
            .selected(looping)
            .toggled(looping)
            .disabled(!selected)
            .when(looping, |button| {
                button
                    .bg(p.accent.opacity(0.32))
                    .border_color(p.accent)
                    .text_color(p.accent_text)
            })
            .on_click(cx.listener(|player, _, _, cx| player.play_range(true, cx)));
        let clear = icon_button("audio-clear", IconName::Eraser, "Clear range")
            .on_click(cx.listener(|player, _, _, cx| player.clear_range(cx)));
        let comment = (!matches!(self.anchor_target, AnchorTarget::Disabled)).then(|| {
            let button = Button::new("audio-comment")
                .ghost()
                .small()
                .size(px(30.))
                .bg(p.accent.opacity(0.14))
                .accessibility_label(tr("Comment on range"))
                .children(glyph(IconName::MessageSquarePlus, if selected { p.accent_text } else { p.faint }))
                .disabled(!selected)
                .on_click(cx.listener(|player, _, window, cx| player.comment(window, cx)));
            tip("audio-comment-tip", tr("Comment on range"), p, button, window, cx)
        });
        let range_actions = div()
            .flex()
            .flex_1()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .min_w_0()
            .when(!selected, |actions| actions.invisible())
            .child(tip("audio-range-tip", tr("Play range"), p, play_range, window, cx))
            .child(tip("audio-loop-tip", loop_label, p, repeat, window, cx))
            .child(tip("audio-clear-tip", tr("Clear range"), p, clear, window, cx))
            .children(comment)
            .child(time(range.unwrap_or(empty_range)).ml_auto());
        let full = compact.then(|| {
            let button = Button::new("audio-full")
                .ghost()
                .icon(IconName::Maximize)
                .accessibility_label(tr("Full screen"))
                .on_click(cx.listener(|player, _, window, cx| player.expand(window, cx)));
            tip("audio-full-tip", tr("Full screen"), p, button, window, cx)
        });
        let (header_play, footer_play) = if compact {
            (Some(play), None)
        } else {
            (None, Some(play))
        };
        let panel = div()
            .id("audio-review")
            .track_focus(&self.focus)
            .tab_stop(true)
            .on_key_down(
                cx.listener(|player, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "space" && player.focus.is_focused(window) {
                        cx.stop_propagation();
                        if !event.is_held {
                            player.toggle(cx);
                        }
                    }
                }),
            )
            .w_full()
            .min_w_0()
            .when_else(
                compact,
                |panel| panel.h(CARD_HEIGHT),
                |panel| panel.h_full(),
            )
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(if compact { 12. } else { 16. }))
            .overflow_hidden()
            .bg(p.surface)
            .children(header_play.map(|play| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_none()
                    .child(play)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(self.name.clone()),
                    )
                    .child(time(readout.clone()))
                    .children(full)
            }))
            .children(self.pcm.clone().map(|pcm| self.waveform(pcm, cx)))
            .children((!ready).then(|| {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(p.soft)
                    .text_sm()
                    .text_color(p.muted)
                    .child(tr(match self.load_error {
                        Some(DecodeError::Invalid) => "The audio could not be loaded.",
                        Some(DecodeError::TooLarge) => "The audio exceeds the review size limit.",
                        None => "Loading audio…",
                    }))
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .children(footer_play)
                    .child(range_actions)
                    .children((!compact).then(|| time(readout)))
                    .children(self.output_error.then(|| {
                        div()
                            .text_xs()
                            .text_color(p.red)
                            .child(tr("Audio output is unavailable."))
                    })),
            );
        let player = cx.weak_entity();
        div()
            .w_full()
            .when(!compact, |root| root.h_full())
            .child(panel)
            .when(self.pending.is_some(), |root| {
                root.on_children_prepainted(move |children, window, cx| {
                    if window.is_visible()
                        && children
                            .first()
                            .is_some_and(|bounds| bounds.intersects(&window.content_mask().bounds))
                    {
                        let player = player.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = player.update(cx, |player, cx| player.load(window, cx));
                        });
                    }
                })
            })
    }
}

fn paint_waveform<'a>(
    bounds: Bounds<Pixels>,
    pcm: &Pcm,
    marks: impl Iterator<Item = &'a Range<usize>>,
    cursor: usize,
    p: Palette,
    window: &mut Window,
) {
    if bounds.is_empty() {
        return;
    }
    let plot = bounds.intersect(&window.content_mask().bounds);
    let channels = usize::from(pcm.channels);
    let height = bounds.size.height;
    let position =
        |frame: usize| bounds.left() + bounds.size.width * (frame as f32 / pcm.frames() as f32);
    for range in marks {
        let left = position(range.start);
        let right = position(range.end);
        window.paint_quad(fill(
            Bounds::new(
                point(left, bounds.top()),
                size(right - left, bounds.size.height),
            ),
            p.accent.opacity(0.17),
        ));
        for edge in [left, right - px(1.)] {
            window.paint_quad(fill(
                Bounds::new(point(edge, bounds.top()), size(px(1.), bounds.size.height)),
                p.accent.opacity(0.65),
            ));
        }
    }
    let ideal = pcm.frames() as f32 * 4. / f32::from(bounds.size.width);
    let peaks = pcm.peaks.iter().min_by(|a, b| {
        (a.frames_per_bucket as f32 / ideal)
            .ln()
            .abs()
            .total_cmp(&(b.frames_per_bucket as f32 / ideal).ln().abs())
    });
    if let Some(peaks) = peaks {
        let bucket_width =
            bounds.size.width * (peaks.frames_per_bucket as f32 / pcm.frames() as f32);
        let first = ((plot.left() - bounds.left()) / bucket_width)
            .floor()
            .max(0.) as usize;
        let last = (((plot.right() - bounds.left()) / bucket_width).ceil() as usize)
            .min(peaks.values.len() / channels);
        let width = (bucket_width * 0.5).clamp(px(1.), px(3.));
        let center = bounds.center().y;
        for bucket in first..last {
            let frame = bucket * peaks.frames_per_bucket;
            let x = position(frame) + (bucket_width - width).max(px(0.)) / 2.;
            let level = peaks.values[bucket * channels..(bucket + 1) * channels]
                .iter()
                .map(|peak| peak.max.abs().max(peak.min.abs()))
                .fold(0., f32::max);
            let bar_height = ((height - px(8.)) * (level / pcm.display_peak).min(1.)).max(px(2.));
            window.paint_quad(fill(
                Bounds::new(point(x, center - bar_height / 2.), size(width, bar_height)),
                p.muted,
            ));
        }
    }
    let head = (position(cursor) - px(1.))
        .clamp(bounds.left(), (bounds.right() - px(1.)).max(bounds.left()));
    window.paint_quad(fill(
        Bounds::new(point(head, bounds.top()), size(px(1.), bounds.size.height)),
        p.accent,
    ));
}

fn timestamp(frame: usize, rate: u32) -> String {
    let cents = ((frame as u64 * 100) + u64::from(rate) / 2) / u64::from(rate);
    format!(
        "{}:{:02}.{:02}",
        cents / 6000,
        cents / 100 % 60,
        cents % 100
    )
}

fn range_label(range: &Range<usize>, rate: u32) -> String {
    format!(
        "{}–{}",
        timestamp(range.start, rate),
        timestamp(range.end, rate)
    )
}
