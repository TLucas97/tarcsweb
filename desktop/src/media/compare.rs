pub(crate) mod pixels;

use super::{
    AnchorSink, attach_anchor,
    audio::{dev_desktop, file_name},
};
use crate::{
    conversation::images::ConversationImage,
    i18n::{tr, trf},
    protocol::{GenImage, ReviewAnchor},
    shell::Desktop,
    theme::{
        Appearance, CODE_FONT, Palette,
        focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
        tooltip::{Tip, media_icon},
    },
};
use gpui_kit_assets::IconName;
use gpui::{
    App, AppContext as _, Bounds, Context, Corners, CursorStyle, DispatchPhase, FocusHandle,
    InteractiveElement as _, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, ScrollDelta, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use gpui_component::{
    Disableable as _, Selectable as _,
    button::{Button, ButtonVariants as _},
};
use pixels::Pair;
use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::Arc,
};

pub(crate) fn open_dev(arg: &str, window: &mut Window, cx: &mut App) {
    let Some((a, b)) = arg.split_once(',') else {
        return;
    };
    if a.is_empty() || b.is_empty() {
        return;
    }
    let Some(desktop) = dev_desktop(window, cx) else {
        return;
    };
    open(
        [
            ConversationImage::Local(a.into()),
            ConversationImage::Local(b.into()),
        ],
        [file_name(a), file_name(b)],
        desktop,
        Palette::new(Appearance::from_env()),
        None,
        std::env::var("TARCSWEB_GPUI_MEDIA_STATE").ok(),
        window,
        cx,
    );
}

pub(crate) fn open_compare(
    [a, b]: [&GenImage; 2],
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = desktop.upgrade().and_then(|app| app.read(cx).web_url());
    open(
        [a, b].map(|image| ConversationImage::picture(image, origin.as_deref(), false)),
        [file_name(&a.path), file_name(&b.path)],
        desktop,
        palette,
        None,
        None,
        window,
        cx,
    );
}

pub(crate) fn open(
    inputs: [ConversationImage; 2],
    names: [SharedString; 2],
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    sinks: Option<[AnchorSink; 2]>,
    capture: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let compare = cx.new(|cx| Compare {
        focus: cx.focus_handle(),
        images: None,
        failed: false,
        desktop,
        names,
        palette,
        mode: Mode::Side,
        zoom: 1.,
        offset: Point::default(),
        actual: false,
        wipe: 0.5,
        pin_tool: sinks.is_some(),
        sinks,
        mark: None,
        gesture: None,
    });
    let pending = cx.background_executor().spawn(async move {
        catch_unwind(AssertUnwindSafe(|| Pair::load(inputs).map(Arc::new)))
            .ok()
            .flatten()
    });
    compare.update(cx, |_, cx| {
        cx.spawn(async move |compare, cx| {
            let images = pending.await;
            let _ = compare.update(cx, |view, cx| {
                view.failed = images.is_none();
                view.images = images;
                match capture.as_deref() {
                    Some("zoom") => {
                        view.zoom = 1.8;
                        view.offset = point(px(180.), px(55.));
                    }
                    Some("wipe") => view.set_mode(Mode::Wipe, cx),
                    Some("difference") => view.set_mode(Mode::Difference, cx),
                    Some("pin") => {
                        view.pin_tool = true;
                        view.mark = Some(Mark {
                            index: 0,
                            start: (0.46, 0.48),
                            end: (0.46, 0.48),
                        });
                    }
                    Some("thin") => {
                        view.pin_tool = true;
                        if let Some(images) = &view.images {
                            let geometry = view.geometry(
                                images,
                                Bounds::new(Point::default(), size(px(1344.), px(768.))),
                                1.,
                            );
                            let start = geometry.window_at(0, (0.46, 0.48));
                            view.press(geometry, start, cx);
                            view.move_to(geometry, start + point(px(120.), px(0.)), cx);
                            if let Some(Gesture::Pin { mark, .. }) = view.gesture.take() {
                                view.mark = Some(mark);
                            }
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    });
    let body = compare.clone();
    open_focus(
        FocusOverlay::new(
            tr("Compare images"),
            palette,
            FocusMode::Fill,
            move |_, _, _| body.clone(),
        )
        .on_close(move |window, cx| {
            if let Some(pair) = &compare.read(cx).images {
                for image in pair.images.iter().chain(pair.difference.iter()) {
                    let _ = window.drop_image(image.clone());
                }
            }
        }),
        window,
        cx,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Side,
    Wipe,
    Difference,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Side, Self::Wipe, Self::Difference];

    fn label(self) -> &'static str {
        tr(match self {
            Self::Side => "Side by side",
            Self::Wipe => "Wipe",
            Self::Difference => "Difference",
        })
    }

    fn icon(self) -> IconName {
        match self {
            Self::Side => IconName::Columns2,
            Self::Wipe => IconName::FlipHorizontal2,
            Self::Difference => IconName::Diff,
        }
    }
}

type Normalized = (f64, f64);

#[derive(Clone, Copy)]
struct Mark {
    index: usize,
    start: Normalized,
    end: Normalized,
}

impl Mark {
    fn region_end(self, end: Normalized, (width, height): (u32, u32)) -> Normalized {
        if self.start == end {
            return end;
        }
        let expand = |start: f64, end: f64, dimension| {
            if start != end {
                return end;
            }
            let pixel = 1. / f64::from(dimension);
            if end + pixel <= 1. {
                end + pixel
            } else {
                (end - pixel).max(0.)
            }
        };
        (
            expand(self.start.0, end.0, width),
            expand(self.start.1, end.1, height),
        )
    }

    fn anchor(self) -> ReviewAnchor {
        let (x, y) = self.start;
        let (end_x, end_y) = self.end;
        let w = (x - end_x).abs();
        let h = (y - end_y).abs();
        if w > 0. && h > 0. {
            ReviewAnchor::Point {
                x: x.min(end_x),
                y: y.min(end_y),
                w: Some(w),
                h: Some(h),
            }
        } else {
            ReviewAnchor::Point {
                x,
                y,
                w: None,
                h: None,
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Geometry {
    stage: Bounds<Pixels>,
    panes: [Bounds<Pixels>; 2],
    images: [Bounds<Pixels>; 2],
    centers: [Point<Pixels>; 2],
    scale: f32,
    fit: f32,
}

impl Geometry {
    fn source_at(self, index: usize, position: Point<Pixels>) -> Normalized {
        let image = self.images[index];
        let x = (position.x - image.left()) / image.size.width.max(px(0.01));
        let y = (position.y - image.top()) / image.size.height.max(px(0.01));
        (f64::from(x.clamp(0., 1.)), f64::from(y.clamp(0., 1.)))
    }

    fn window_at(self, index: usize, (x, y): Normalized) -> Point<Pixels> {
        let image = self.images[index];
        image.origin + point(image.size.width * x as f32, image.size.height * y as f32)
    }
}

enum Gesture {
    Pan(Point<Pixels>),
    Wipe,
    Pin { mark: Mark, origin: Point<Pixels> },
}

struct Compare {
    focus: FocusHandle,
    images: Option<Arc<Pair>>,
    failed: bool,
    desktop: WeakEntity<Desktop>,
    names: [SharedString; 2],
    palette: Palette,
    mode: Mode,
    zoom: f32,
    offset: Point<Pixels>,
    actual: bool,
    wipe: f32,
    pin_tool: bool,
    sinks: Option<[AnchorSink; 2]>,
    mark: Option<Mark>,
    gesture: Option<Gesture>,
}

impl Compare {
    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode != Mode::Difference
            || self
                .images
                .as_ref()
                .is_some_and(|pair| pair.difference.is_some())
        {
            self.mode = mode;
            cx.notify();
        }
    }

    fn set_scale(&mut self, actual: bool, cx: &mut Context<Self>) {
        self.actual = actual;
        self.zoom = 1.;
        self.offset = Point::default();
        cx.notify();
    }

    fn geometry(&self, pair: &Pair, bounds: Bounds<Pixels>, device_scale: f32) -> Geometry {
        let mut panes = [bounds; 2];
        let mut centers = [bounds.center(); 2];
        let mut room = bounds.size;
        match self.mode {
            Mode::Side => {
                room.width = (room.width / 2. - px(4.)).max(px(0.));
                panes = [
                    Bounds::new(bounds.origin, room),
                    Bounds::new(point(bounds.right() - room.width, bounds.top()), room),
                ];
                centers = panes.map(|pane| pane.center());
            }
            Mode::Wipe => {
                let split = bounds.size.width * self.wipe;
                panes[0].size.width = split;
                panes[1].origin.x += split;
                panes[1].size.width -= split;
            }
            Mode::Difference => {}
        }
        let fit = pair
            .sizes
            .iter()
            .map(|&(width, height)| {
                ((room.width - px(16.)).max(px(1.)) / px(width as f32))
                    .min((room.height - px(16.)).max(px(1.)) / px(height as f32))
            })
            .fold(f32::INFINITY, f32::min);
        let scale = if self.actual {
            1. / device_scale
        } else {
            fit * self.zoom
        };
        let images = std::array::from_fn(|index| {
            let (width, height) = pair.sizes[index];
            let extent = size(px(width as f32 * scale), px(height as f32 * scale));
            let mut origin =
                centers[index] + self.offset - point(extent.width / 2., extent.height / 2.);
            if self.actual {
                // Snap the texture origin to the device grid at 1:1.
                origin = point(
                    (origin.x * device_scale).round() / device_scale,
                    (origin.y * device_scale).round() / device_scale,
                );
            }
            Bounds::new(origin, extent)
        });
        Geometry {
            stage: bounds,
            panes,
            images,
            centers,
            scale,
            fit,
        }
    }

    fn pointer_zoom(
        &mut self,
        geometry: Geometry,
        at: Point<Pixels>,
        factor: f32,
        cx: &mut Context<Self>,
    ) {
        if geometry.scale <= 0. || !factor.is_finite() || factor == 1. {
            return;
        }
        let index = usize::from(geometry.panes[1].contains(&at));
        let relative = at - geometry.centers[index];
        let zoom = (geometry.scale * factor / geometry.fit).clamp(1., 12.);
        let scale = geometry.fit * zoom;
        if scale == geometry.scale && !self.actual {
            return;
        }
        self.offset = if zoom == 1. {
            Point::default()
        } else {
            relative + (self.offset - relative) * (scale / geometry.scale)
        };
        self.zoom = zoom;
        self.actual = false;
        cx.notify();
    }

    fn press(&mut self, geometry: Geometry, at: Point<Pixels>, cx: &mut Context<Self>) {
        let index = usize::from(geometry.panes[1].contains(&at));
        let grip = self.mode == Mode::Wipe && (at.x - geometry.panes[0].right()).abs() <= px(16.);
        self.gesture = if grip {
            Some(Gesture::Wipe)
        } else if self.pin_tool && self.mode != Mode::Difference {
            if !geometry.panes[index].contains(&at) || !geometry.images[index].contains(&at) {
                return;
            }
            let start = geometry.source_at(index, at);
            let mark = Mark {
                index,
                start,
                end: start,
            };
            Some(Gesture::Pin { mark, origin: at })
        } else {
            Some(Gesture::Pan(at))
        };
        cx.notify();
    }

    fn move_to(&mut self, geometry: Geometry, at: Point<Pixels>, cx: &mut Context<Self>) {
        match self.gesture.as_mut() {
            Some(Gesture::Pan(previous)) if self.zoom > 1. || self.actual => {
                let delta = at - *previous;
                if delta != Point::default() {
                    self.offset += delta;
                    *previous = at;
                    cx.notify();
                }
            }
            Some(Gesture::Wipe) => {
                let wipe = ((at.x - geometry.stage.left()) / geometry.stage.size.width.max(px(1.)))
                    .clamp(0.02, 0.98);
                if self.wipe != wipe {
                    self.wipe = wipe;
                    cx.notify();
                }
            }
            Some(Gesture::Pin { mark, origin }) => {
                let delta = at - *origin;
                let end = if delta.x.abs() < px(3.) && delta.y.abs() < px(3.) {
                    mark.start
                } else {
                    let Some(images) = &self.images else { return };
                    mark.region_end(geometry.source_at(mark.index, at), images.sizes[mark.index])
                };
                if mark.end != end {
                    mark.end = end;
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn release(
        &mut self,
        geometry: Geometry,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(geometry, at, cx);
        if let Some(Gesture::Pin { mark, .. }) = self.gesture.take() {
            self.mark = Some(mark);
            let anchor = mark.anchor();
            if let Some(sinks) = &self.sinks {
                let sink = sinks[mark.index].clone();
                window.defer(cx, move |window, cx| {
                    close_focus(window, cx);
                    sink(vec![anchor], window, cx);
                });
                cx.notify();
                return;
            }
            let label = if mark.start == mark.end {
                tr("Image point")
            } else {
                tr("Image region")
            };
            attach_anchor(
                &self.desktop,
                &self.names[mark.index],
                label,
                &[anchor],
                window,
                cx,
            );
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn stage(&self, cx: &Context<Self>) -> impl IntoElement {
        let bounds = Rc::new(Cell::new(Geometry::default()));
        let on_press = bounds.clone();
        let on_scroll = bounds.clone();
        let on_pinch = bounds.clone();
        let me = cx.weak_entity();
        let pair = self.images.clone();
        let layout_pair = pair.clone();
        let p = self.palette;
        let mode = self.mode;
        let mark = match self.gesture {
            Some(Gesture::Pin { mark, .. }) => Some(mark),
            _ => self.mark,
        };
        div()
            .id("compare-stage")
            .aria_label(tr("Image comparison"))
            .relative()
            .flex_1()
            .min_h_0()
            .bg(p.soft)
            .overflow_hidden()
            .cursor(if self.pin_tool && mode != Mode::Difference {
                CursorStyle::Crosshair
            } else if self.zoom > 1. || self.actual {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                    view.focus.focus(window, cx);
                    if view.images.is_some() {
                        view.press(on_press.get(), event.position, cx);
                    }
                }),
            )
            .on_scroll(cx.listener(move |view, event: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                let delta = match event.delta {
                    ScrollDelta::Pixels(delta) => f32::from(delta.y) * 0.006,
                    ScrollDelta::Lines(delta) => delta.y * 0.14,
                };
                view.pointer_zoom(
                    on_scroll.get(),
                    event.position,
                    delta.clamp(-0.5, 0.5).exp(),
                    cx,
                );
            }))
            .on_pinch(cx.listener(move |view, event: &gpui::PinchEvent, _, cx| {
                cx.stop_propagation();
                view.pointer_zoom(on_pinch.get(), event.position, event.delta.exp(), cx);
            }))
            .child(
                canvas(
                    move |stage, window, cx| {
                        let Some(pair) = &layout_pair else {
                            return Geometry::default();
                        };
                        let Some(view) = me.upgrade() else {
                            return Geometry::default();
                        };
                        let geometry = view.read(cx).geometry(pair, stage, window.scale_factor());
                        bounds.set(geometry);
                        geometry
                    },
                    {
                        let me = cx.weak_entity();
                        move |_, geometry, window, _| {
                            let Some(pair) = &pair else { return };
                            paint(geometry, pair, mode, mark, p, window);
                            let moved = me.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture
                                    && event.pressed_button == Some(MouseButton::Left)
                                {
                                    let _ = moved.update(cx, |view, cx| {
                                        view.move_to(geometry, event.position, cx)
                                    });
                                }
                            });
                            let released = me.clone();
                            window.on_mouse_event(
                                move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == MouseButton::Left
                                    {
                                        let _ = released.update(cx, |view, cx| {
                                            view.release(geometry, event.position, window, cx)
                                        });
                                    }
                                },
                            );
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .children(self.images.is_none().then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(20.))
                    .text_center()
                    .text_sm()
                    .text_color(p.muted)
                    .child(tr(if self.failed {
                        "The images could not be loaded."
                    } else {
                        "Loading images…"
                    }))
            }))
    }

    fn image_info(&self, index: usize) -> impl IntoElement {
        let dimensions = self.images.as_ref().map(|pair| {
            let (width, height) = pair.sizes[index];
            format!("{width} × {height}")
        });
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .font_family(CODE_FONT)
                    .text_color(self.palette.accent_text)
                    .child(if index == 0 { "A" } else { "B" }),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(self.names[index].clone()),
            )
            .children(dimensions.map(|value| {
                div()
                    .ml_auto()
                    .flex_none()
                    .font_family(CODE_FONT)
                    .text_xs()
                    .text_color(self.palette.muted)
                    .child(value)
            }))
    }
}

impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let ready = self.images.is_some();
        let reduced = self.images.as_ref().is_some_and(|images| images.reduced);
        let mismatch = self
            .images
            .as_ref()
            .is_some_and(|pair| pair.difference.is_none());
        let segment_fill = if p.appearance.is_light() {
            p.surface
        } else {
            p.line2
        };
        let segment_idle_text = if p.appearance.is_light() {
            p.ink.opacity(0.8)
        } else {
            p.muted
        };
        let pin_active = self.pin_tool && self.mode != Mode::Difference;
        let segment = |button: Button, selected, disabled| {
            button
                .ghost()
                .h(px(30.))
                .px(px(12.))
                .rounded_l(px(7.))
                .rounded_r(px(7.))
                .border_1()
                .border_color(if selected {
                    p.line
                } else {
                    gpui::transparent_black()
                })
                .selected(selected)
                .disabled(disabled)
                .when(!disabled, |button| {
                    button.text_color(if selected { p.ink } else { segment_idle_text })
                })
                .when(selected && !disabled, |button| button.bg(segment_fill))
        };
        let note = self
            .mark
            .filter(|_| self.pin_tool && self.mode != Mode::Difference)
            .map(|mark| {
                trf(
                    if mark.start == mark.end {
                        "Point marked on {file}"
                    } else {
                        "Region marked on {file}"
                    },
                    &[("file", &self.names[mark.index])],
                )
            });
        div()
            .id("image-compare")
            .track_focus(&self.focus)
            .tab_stop(true)
            .size_full()
            .flex()
            .flex_col()
            .p(px(16.))
            .pt(px(4.))
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex().flex_none().p(px(3.)).gap(px(2.)).rounded(px(10.)).bg(p.hover)
                            .id("compare-mode").role(gpui::Role::Group).aria_label(tr("Compare mode"))
                            .children(Mode::ALL.into_iter().map(|mode| {
                                let unavailable = mode == Mode::Difference && mismatch;
                                let button = segment(
                                    Button::new(mode.label()).icon(media_icon(mode.icon())).accessibility_label(mode.label()),
                                    mode == self.mode,
                                    !ready || unavailable,
                                )
                                .px(px(8.))
                                .on_click(cx.listener(move |view, _, _, cx| view.set_mode(mode, cx)));
                                let label = if unavailable {
                                    tr("Difference needs images with the same dimensions.")
                                } else {
                                    mode.label()
                                };
                                Tip::new(SharedString::from(format!("compare-mode-tip-{}", mode.icon().path())), label, button)
                            })),
                    )
                    .child(
                        div().flex().flex_none().p(px(3.)).gap(px(2.)).rounded(px(10.)).bg(p.hover)
                            .id("compare-scale").role(gpui::Role::Group).aria_label(tr("Scale"))
                            .child(Tip::new("compare-fit-tip", tr("Fit"), segment(
                                Button::new("compare-fit").icon(media_icon(IconName::Shrink)).accessibility_label(tr("Fit")),
                                !self.actual && self.zoom == 1.,
                                !ready,
                            )
                            .px(px(8.))
                            .on_click(cx.listener(|view, _, _, cx| view.set_scale(false, cx)))))
                            .child(Tip::new("compare-actual-tip", tr(if reduced {
                                "Full-resolution pixels are unavailable for this pair."
                            } else {
                                "Actual pixels"
                            }), segment(
                                Button::new("compare-actual").icon(media_icon(IconName::ScanSearch)).accessibility_label(tr("Actual pixels")),
                                self.actual,
                                !ready || reduced,
                            )
                            .px(px(8.))
                            .on_click(cx.listener(|view, _, _, cx| view.set_scale(true, cx))))),
                    )
                    .child(Tip::new("compare-pin-tip", tr("Pin tool"),
                        Button::new("compare-pin")
                            .icon(media_icon(IconName::MapPin))
                            .accessibility_label(tr("Pin tool"))
                            .size(px(36.))
                            .selected(pin_active)
                            .toggled(pin_active)
                            .disabled(!ready || self.mode == Mode::Difference)
                            .when(pin_active && ready, |button| {
                                button.bg(p.fill).border_color(p.fill).text_color(p.on_fill)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.pin_tool = !view.pin_tool;
                                cx.notify();
                            })),
                    ))
                    .children(
                        note.map(|note| div().ml_auto().text_sm().text_color(p.muted).child(note)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .rounded(px(9.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.line)
                    .bg(p.surface)
                    .child(
                        div()
                            .flex()
                            .border_b_1()
                            .border_color(p.line)
                            .child(self.image_info(0))
                            .child(div().w(px(1.)).bg(p.line))
                            .child(self.image_info(1)),
                    )
                    .child(self.stage(cx)),
            )
    }
}

fn paint(
    geometry: Geometry,
    pair: &Pair,
    mode: Mode,
    mark: Option<Mark>,
    p: Palette,
    window: &mut Window,
) {
    if mode == Mode::Difference {
        if let Some(image) = &pair.difference {
            let _ = window.paint_image(
                geometry.stage,
                geometry.images[0],
                Corners::default(),
                image.clone(),
                0,
                false,
            );
        }
        return;
    }
    for index in 0..2 {
        let pane = geometry.panes[index];
        let _ = window.paint_image(
            pane,
            geometry.images[index],
            Corners::default(),
            pair.images[index].clone(),
            0,
            false,
        );
        if let Some(mark) = mark.filter(|mark| {
            mark.index == index || (mark.start == mark.end && pair.sizes[0] == pair.sizes[1])
        }) {
            let a = geometry.window_at(index, mark.start);
            let b = geometry.window_at(index, mark.end);
            let mut rect = Bounds::from_corners(
                point(a.x.min(b.x), a.y.min(b.y)),
                point(a.x.max(b.x), a.y.max(b.y)),
            );
            let is_point = mark.start == mark.end;
            if is_point {
                rect = Bounds::new(a - point(px(6.), px(6.)), size(px(12.), px(12.)));
            }
            window.with_content_mask(Some(gpui::ContentMask { bounds: pane }), |window| {
                window.paint_quad(gpui::quad(
                    rect,
                    Corners::all(if is_point { px(6.) } else { px(2.) }),
                    p.accent.opacity(if is_point { 1. } else { 0.14 }),
                    gpui::Edges::all(px(2.)),
                    if is_point {
                        gpui::rgb(0xffffff).into()
                    } else {
                        p.accent
                    },
                    gpui::BorderStyle::Solid,
                ));
            });
        }
    }
    if mode == Mode::Wipe {
        let split = geometry.panes[0].right();
        let center = geometry.stage.center().y;
        window.paint_quad(fill(
            Bounds::new(
                point(split - px(0.5), geometry.stage.top()),
                size(px(1.), geometry.stage.size.height),
            ),
            p.accent,
        ));
        window.paint_quad(gpui::quad(
            Bounds::new(
                point(split - px(10.), center - px(17.)),
                size(px(20.), px(34.)),
            ),
            Corners::all(px(8.)),
            p.surface,
            gpui::Edges::all(px(1.)),
            p.accent,
            gpui::BorderStyle::Solid,
        ));
        for dx in [-3., 2.] {
            window.paint_quad(fill(
                Bounds::new(
                    point(split + px(dx), center - px(6.)),
                    size(px(1.), px(12.)),
                ),
                p.accent_text,
            ));
        }
    }
}
