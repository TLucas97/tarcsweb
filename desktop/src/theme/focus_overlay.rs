//! Mount one `FocusLayer` per window and open a `FocusOverlay` with a title, mode, body builder and optional chrome.
//! Render the body at `FocusStage::size` and apply its scale to the content in the same coordinate space as input.

use std::{rc::Rc, time::Instant};

use gpui::{
    AnyElement, App, AppContext as _, AvailableSpace, Bounds, Context, Div, Element, ElementId, FocusHandle,
    GlobalElementId, Hsla, InspectorElementId, InteractiveElement as _, IntoElement, LayoutId,
    ParentElement, Pixels, Render, ScrollHandle, SharedString, Size, StatefulInteractiveElement as _, Styled,
    WeakFocusHandle, Window, canvas, div, px, size,
};
use gpui_base::{Dialog, TextSelection};
use gpui_component::{ActiveTheme as _, button::{Button, ButtonVariants as _}};
use gpui_kit_assets::IconName;

use super::{Appearance, CODE_FONT, Palette};

const READER_WIDTH: Pixels = px(720.);
const READER_SIZE: Pixels = px(27.);
pub(crate) const WORK_RESTORE_FADE_MS: f32 = 160.;

#[derive(Clone, Copy)]
pub(crate) enum FocusMode {
    Element(Size<Pixels>),
    Fixed(Size<Pixels>),
    Fill,
    Text,
    MonoText,
    Editor,
    Log,
    Image {
        natural: Option<Size<Pixels>>,
        full_bleed: bool,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct FocusStage {
    pub(crate) size: Size<Pixels>,
    pub(crate) scale: f32,
    pub(crate) text_size: Option<Pixels>,
}

type BuildBody = Rc<dyn Fn(FocusStage, &mut Window, &mut App) -> AnyElement>;
type BuildSlot = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type OnClose = Box<dyn FnOnce(&mut Window, &mut App)>;
type OnCancel = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type Reveal = Box<dyn Fn(&App) -> bool>;

pub(crate) struct FocusOverlay {
    title: SharedString,
    palette: Palette,
    mode: FocusMode,
    body: BuildBody,
    actions: Option<BuildSlot>,
    footer: Option<BuildSlot>,
    scroll: Option<ScrollHandle>,
    on_close: Option<OnClose>,
    on_cancel: Option<OnCancel>,
    reveal: Option<Reveal>,
    replay: bool,
    work: bool,
}

impl FocusOverlay {
    pub(crate) fn new<E: IntoElement>(
        title: impl Into<SharedString>,
        palette: Palette,
        mode: FocusMode,
        body: impl Fn(FocusStage, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            palette,
            mode,
            body: Rc::new(move |stage, window, cx| body(stage, window, cx).into_any_element()),
            actions: None,
            footer: None,
            scroll: None,
            on_close: None,
            on_cancel: None,
            reveal: None,
            replay: false,
            work: false,
        }
    }

    pub(crate) fn actions<E: IntoElement>(
        mut self,
        build: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.actions = Some(Box::new(move |window, cx| {
            build(window, cx).into_any_element()
        }));
        self
    }

    pub(crate) fn footer<E: IntoElement>(
        mut self,
        build: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.footer = Some(Box::new(move |window, cx| {
            build(window, cx).into_any_element()
        }));
        self
    }

    pub(crate) fn track_scroll(mut self, scroll: ScrollHandle) -> Self {
        self.scroll = Some(scroll);
        self
    }

    pub(crate) fn on_close(mut self, close: impl FnOnce(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(close));
        self
    }

    /// Return false when an inner tool consumes dismissal.
    pub(crate) fn on_cancel(
        mut self,
        cancel: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_cancel = Some(Rc::new(cancel));
        self
    }

    pub(crate) fn replay(mut self) -> Self {
        self.replay = true;
        self
    }

    pub(crate) fn work(mut self) -> Self {
        self.work = true;
        self
    }

    pub(crate) fn reveal_when(mut self, ready: impl Fn(&App) -> bool + 'static) -> Self {
        self.reveal = Some(Box::new(ready));
        self
    }
}

struct ActiveFocus {
    overlay: FocusOverlay,
    focus: FocusHandle,
    opener: Option<WeakFocusHandle>,
    started: Instant,
}

#[derive(Default)]
pub(crate) struct FocusLayer {
    stack: Vec<ActiveFocus>,
    lite: bool,
}

struct FocusLayerGlobal(gpui::Entity<FocusLayer>);
impl gpui::Global for FocusLayerGlobal {}

/// Creates the window's single layer; the shell renders the returned entity above all content.
pub(crate) fn install_focus_layer(cx: &mut App) -> gpui::Entity<FocusLayer> {
    let layer = cx.new(|_| FocusLayer::default());
    cx.set_global(FocusLayerGlobal(layer.clone()));
    layer
}

/// Entry point for every full-screen view; a no-op until the shell installs the layer.
pub(crate) fn open_focus(overlay: FocusOverlay, window: &mut Window, cx: &mut App) {
    let Some(layer) = cx.try_global::<FocusLayerGlobal>().map(|global| global.0.clone()) else {
        return;
    };
    layer.update(cx, |layer, cx| layer.open(overlay, window, cx));
}

pub(crate) fn close_focus(window: &mut Window, cx: &mut App) {
    let Some(layer) = cx.try_global::<FocusLayerGlobal>().map(|global| global.0.clone()) else {
        return;
    };
    layer.update(cx, |layer, cx| layer.close(window, cx));
}

pub(crate) fn focus_open(cx: &App) -> bool {
    cx.try_global::<FocusLayerGlobal>().is_some_and(|global| global.0.read(cx).is_open())
}

pub(crate) fn focus_lite(cx: &App) -> bool {
    cx.try_global::<FocusLayerGlobal>().is_some_and(|global| global.0.read(cx).lite)
}

impl FocusLayer {
    pub(crate) fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    pub(crate) fn set_lite(&mut self, lite: bool) {
        self.lite = lite;
    }

    pub(crate) fn open(
        &mut self,
        overlay: FocusOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opener = window.focused(cx).map(|handle| handle.downgrade());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        TextSelection::clear(window, cx);
        self.stack.push(ActiveFocus {
            overlay,
            focus,
            opener,
            started: Instant::now(),
        });
        crate::live_frame::set_focus_open(true, cx);
        cx.notify();
    }

    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.stack.pop() else {
            return;
        };
        crate::live_frame::set_focus_open(!self.stack.is_empty(), cx);
        TextSelection::clear(window, cx);
        if let Some(opener) = active.opener.and_then(|handle| handle.upgrade()) {
            opener.focus(window, cx);
        } else if let Some(parent) = self.stack.last() {
            parent.focus.focus(window, cx);
        } else {
            window.blur(cx);
        }
        if let Some(close) = active.overlay.on_close {
            close(window, cx);
        }
        cx.notify();
    }
}

impl Render for FocusLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let top = self.stack.len();
        div()
            .absolute()
            .inset_0()
            .children(self.stack.iter_mut().enumerate().map(|(index, active)| {
                let topmost = index + 1 == top;
                if active.overlay.reveal.as_ref().is_some_and(|ready| ready(cx)) {
                    active.overlay.reveal = None;
                }
                if active.overlay.reveal.is_some() {
                    active.started = Instant::now();
                }
                let overlay = &active.overlay;
                let visible = overlay.reveal.is_none();
                let p = overlay.palette;
                let inset = px(if overlay.replay { 8. } else { 12. });
                let radius = px(if overlay.replay { 10. } else { 16. });
                // Scrim, frame and body share one clock and curve with the kit dialogs, so they arrive together.
                let enter = if topmost && !self.lite && !cx.reduce_motion() && window.is_visible() {
                    let motion = cx.theme().motion_tokens();
                    let duration = motion.duration_normal.as_secs_f32() * 1000.;
                    let elapsed = active.started.elapsed().as_secs_f32() * 1000.;
                    if elapsed < duration {
                        window.request_animation_frame();
                    }
                    motion.easing_enter.sample((elapsed / duration).clamp(0., 1.)).clamp(0., 1.)
                } else {
                    1.
                };
                let (scrim_opacity, body_opacity) = (enter, 1.);
                let scrim = match (overlay.mode, p.appearance) {
                    (FocusMode::Image { .. }, _) => Hsla::from(gpui::rgb(0x1e1d1b)).opacity(0.72),
                    (_, Appearance::Light) => Hsla::from(gpui::rgb(0x2b2a27)).opacity(0.22),
                    (_, Appearance::Dark) => gpui::black().opacity(0.35),
                    (_, Appearance::Carbon) => gpui::black().opacity(0.55),
                    (_, Appearance::Mist) => Hsla::from(gpui::rgb(0x1e2830)).opacity(0.16),
                    _ => gpui::black().opacity(0.5),
                };
                let cancel = overlay.on_cancel.clone();
                div().id(ElementId::from(&active.focus)).child(
                    Dialog::new(cx)
                        // Keep the base priority so kit dialogs queued after the shell can stack above Focus.
                        .layer(0, topmost)
                        .accessibility_label(overlay.title.clone())
                        .focus_handle(active.focus.clone())
                        .close_on_escape(topmost)
                        .on_ok(|_, _, _| false)
                        .on_cancel(move |_, window, cx| {
                            cx.stop_propagation();
                            topmost && cancel.as_ref().is_none_or(|cancel| cancel(window, cx))
                        })
                        .on_close(cx.listener(|layer, _, window, cx| layer.close(window, cx)))
                        .close_on_backdrop_press(false)
                        .backdrop(
                            div()
                                .absolute()
                                .inset_0()
                                .occlude()
                                .bg(scrim.opacity(if visible { scrim_opacity } else { 0. }))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |layer, _, window, cx| {
                                        cx.stop_propagation();
                                        if topmost {
                                            layer.close(window, cx);
                                        }
                                    }),
                                ),
                        )
                        .popup(
                            div()
                                .id("focus-overlay")
                                .occlude()
                                .opacity(if visible { enter } else { 0. })
                                .w((viewport.width - inset * 2.).max(px(0.)))
                                .h((viewport.height - inset * 2.).max(px(0.)))
                                .rounded(radius)
                                .border_1()
                                .border_color(p.line)
                                .bg(p.bg)
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .text_color(p.ink)
                                .children((!overlay.work).then(|| {
                                    div()
                                        .flex_none()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(10.))
                                        .py(px(12.))
                                        .pl(px(20.))
                                        .pr(px(14.))
                                        .text_size(px(14.))
                                        .text_color(p.muted)
                                        .opacity(body_opacity)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(overlay.title.clone()),
                                        )
                                        .children(
                                            overlay.actions.as_ref().map(|build| build(window, cx)),
                                        )
                                        .child(
                                            div().flex_none().child(super::tooltip::Tip::new(
                                                "focus-close-tip",
                                                crate::i18n::tr("Close"),
                                                Button::new("focus-close")
                                                    .cursor_pointer()
                                                    .ghost()
                                                    .icon(IconName::Close)
                                                    .size(px(32.))
                                                    .rounded(px(8.))
                                                    .text_color(p.muted)
                                                    .accessibility_label(crate::i18n::tr("Close"))
                                                    .on_click(cx.listener(
                                                        move |layer, _, window, cx| {
                                                            if topmost {
                                                                layer.close(window, cx);
                                                            }
                                                        },
                                                    )),
                                            )),
                                        )
                                }))
                                .child(StageElement {
                                    mode: overlay.mode,
                                    body: overlay.body.clone(),
                                    palette: p,
                                    replay: overlay.replay,
                                    opacity: body_opacity,
                                    scroll: overlay.scroll.clone(),
                                })
                                .children(overlay.footer.as_ref().map(|build| {
                                    div()
                                        .flex_none()
                                        .min_h(px(40.))
                                        .px(px(20.))
                                        .pt(px(10.))
                                        .pb(px(12.))
                                        .text_size(px(13.))
                                        .text_color(p.faint)
                                        .opacity(body_opacity)
                                        .child(build(window, cx))
                                })),
                        ),
                )
            }))
    }
}

struct StageElement {
    mode: FocusMode,
    body: BuildBody,
    palette: Palette,
    replay: bool,
    opacity: f32,
    scroll: Option<ScrollHandle>,
}

impl IntoElement for StageElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl StageElement {
    fn content(&self, room: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
        let stage = div().size_full().opacity(self.opacity);
        let viewport = window.viewport_size();
        let narrow = viewport.width < px(720.);
        let reader_top = viewport.height * if narrow { 0.04 } else { 0.06 };
        let reader = matches!(
            self.mode,
            FocusMode::Text | FocusMode::MonoText | FocusMode::Editor
        );
        let text_size = reader.then_some(if narrow { px(21.) } else { READER_SIZE });
        let (x, top, bottom) = match self.mode {
            FocusMode::Fill
            | FocusMode::Image {
                full_bleed: true, ..
            } => (0., 0., 0.),
            _ if self.replay || matches!(self.mode, FocusMode::Fixed(_)) => (16., 12., 16.),
            _ if reader && narrow => (14., 24., 24.),
            _ if reader => (24., 24., 24.),
            FocusMode::Element(_) if narrow => (12., 20., 20.),
            FocusMode::Element(_) => (48., 36., 36.),
            _ if narrow => (12., 16., 24.),
            _ => (48., 24., 48.),
        };
        let horizontal = px(x).min(room.width / 4.);
        let available = size(
            (room.width - horizontal * 2.).max(px(0.)),
            (room.height - px(top + bottom)).max(px(0.)),
        );
        let (content, scale) = match self.mode {
            FocusMode::Element(natural) => {
                let (mut content, scale) = fit(natural, available, 1., 2.2);
                content.width = content.width.min(available.width);
                (content, scale)
            }
            FocusMode::Fixed(natural) => fit(natural, available, 0., 3.),
            FocusMode::Image {
                natural: Some(natural),
                ..
            } => fit(natural, available, 0., f32::MAX),
            FocusMode::Image { natural: None, .. } | FocusMode::Fill => (available, 1.),
            FocusMode::Log => (size(available.width.min(px(1100.)), available.height), 1.),
            FocusMode::Editor => (
                size(
                    available.width.min(READER_WIDTH),
                    (room.height - reader_top - px(if narrow { 16. } else { 24. })).max(px(0.)),
                ),
                1.,
            ),
            FocusMode::Text | FocusMode::MonoText => (
                size(available.width.min(READER_WIDTH), available.height),
                1.,
            ),
        };
        let mut column = div().w(content.width).flex_none().child((self.body)(
            FocusStage {
                size: content,
                scale,
                text_size,
            },
            window,
            cx,
        ));
        if let Some(text_size) = text_size {
            column = column.text_size(text_size).line_height(text_size * 1.65);
            if matches!(self.mode, FocusMode::MonoText) {
                column = column.font_family(CODE_FONT);
            }
        }
        if matches!(self.mode, FocusMode::Log) {
            column = column
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(px(10.))
                .border_1()
                .border_color(self.palette.line)
                .bg(self.palette.surface);
        }
        if !matches!(
            self.mode,
            FocusMode::Element(_) | FocusMode::Text | FocusMode::MonoText
        ) {
            let top = match self.mode {
                FocusMode::Editor => reader_top,
                // Fitted stages sit in the middle of the room, like the web's centered Focus element.
                FocusMode::Fixed(_) | FocusMode::Image { natural: Some(_), full_bleed: false } => {
                    px(top) + ((available.height - content.height) / 2.).max(px(0.))
                }
                _ => px(top),
            };
            return stage
                .flex()
                .justify_center()
                .items_start()
                .pt(top)
                .child(column.h(content.height));
        }

        let mut child = column.into_any_element();
        let measure = child.layout_as_root(
            size(
                AvailableSpace::Definite(content.width),
                AvailableSpace::MinContent,
            ),
            window,
            cx,
        );
        let height = measure.height;
        let long_reader = reader && height > available.height;
        let top = if long_reader { reader_top } else { px(top) };
        let bottom = if long_reader {
            viewport.height * 0.30
        } else {
            px(bottom)
        };
        let spare = ((room.height - top - bottom - height) / 2.).max(px(0.));
        stage
            .relative()
            .child(
                self.scroll.as_ref().map_or_else(
                    || div().id("focus-scroll"),
                    |scroll| div().id("focus-scroll").track_scroll(scroll),
                )
                    .size_full()
                    .overflow_scroll()
                    .child(
                        div()
                            .w(room.width)
                            .flex()
                            .justify_center()
                            .pt(top + spare)
                            .pb(bottom + spare)
                            .child(MeasuredBody {
                                child,
                                size: size(content.width, height),
                            }),
                    ),
            )
            .children(long_reader.then(|| reader_fades(self.palette.bg, room.height)))
    }
}

fn fit(natural: Size<Pixels>, available: Size<Pixels>, min: f32, max: f32) -> (Size<Pixels>, f32) {
    let scale = (available.width / natural.width.max(px(1.)))
        .min(available.height / natural.height.max(px(1.)))
        .clamp(min, max);
    (size(natural.width * scale, natural.height * scale), scale)
}

fn reader_fades(bg: Hsla, height: Pixels) -> Div {
    let fade = px(48.).min(height / 2.);
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for (y, angle) in [(bounds.top(), 0.), (bounds.bottom() - fade, 180.)] {
                    let region =
                        Bounds::new(gpui::point(bounds.left(), y), size(bounds.size.width, fade));
                    window.paint_quad(gpui::fill(
                        region,
                        gpui::linear_gradient(
                            angle,
                            gpui::linear_color_stop(bg.opacity(0.), 0.),
                            gpui::linear_color_stop(bg, 1.),
                        ),
                    ));
                }
            },
        )
        .size_full(),
    )
}

impl Element for StageElement {
    type RequestLayoutState = ();
    type PrepaintState = AnyElement;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .into_any_element()
                .request_layout(window, cx),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut content = self.content(bounds.size, window, cx).into_any_element();
        content.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        content
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        content: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        content.paint(window, cx);
    }
}

struct MeasuredBody {
    child: AnyElement,
    size: Size<Pixels>,
}

impl IntoElement for MeasuredBody {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for MeasuredBody {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            div()
                .flex_none()
                .w(self.size.width)
                .h(self.size.height)
                .into_any_element()
                .request_layout(window, cx),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint_at(bounds.origin, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
