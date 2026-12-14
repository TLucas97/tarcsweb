use crate::i18n::tr;
use super::DictationPhase;
use crate::shell::Desktop;
use gpui::{
    AnyElement, App, Bounds, Context, Element, ElementId, Focusable as _, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement as _, LayoutId, ParentElement as _,
    Pixels, Point, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};
use std::{rc::Rc, time::Instant};

pub(super) struct MovingPrompt {
    pub(super) child: AnyElement,
    pub(super) anchors: Rc<super::Anchors>,
    pub(super) motion: Option<(Point<Pixels>, f32)>,
}

impl gpui::IntoElement for MovingPrompt {
    type Element = Self;

    fn into_element(self) -> Self { self }
}

impl Element for MovingPrompt {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> { None }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let offset = self.motion.map_or(Point::default(), |(from, progress)| {
            (from - bounds.origin) * (1. - progress)
        });
        self.anchors.painted_prompt.set(Some(bounds.origin + offset));
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

pub(super) const COMPACT_TEXT_MAX: f32 = 208.;
// The toggle is 22px at 4px from the corner; the text keeps clear of it.
pub(super) const TOGGLE_CLEAR: f32 = 30.;
pub(super) const TOGGLE_INSET: f32 = 4.;
// Share of the window the focused composer takes (web `.input[data-focus]`), 30% under the old half.
const FOCUS_HEIGHT: f32 = 0.35;
pub(super) const SCRIM_LAYER: usize = 3;
pub(super) const PANEL_LAYER: usize = 4;

const OPEN_MS: f32 = 400.;
const CLOSE_MS: f32 = 240.;
const CLOSE_DELAY_MS: f32 = 35.;
const SPRING_SAMPLES: f32 = 24.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Compact,
    Expanded,
    Dismissed,
}

struct Transition {
    start: Instant,
    height: Pixels,
    scrim: f32,
}

#[derive(Default)]
pub(super) struct FocusMode {
    mode: Mode,
    overflows: bool,
    transition: Option<Transition>,
    compact_chrome: Option<Pixels>,
}

impl FocusMode {
    pub(super) fn is_moving(&self) -> bool {
        self.transition.is_some()
    }

    fn set(&mut self, mode: Mode, height: Pixels, animate: bool) {
        if (self.mode == Mode::Expanded) != (mode == Mode::Expanded) {
            let scrim = self.scrim();
            self.transition = animate.then(|| Transition {
                start: Instant::now(),
                height,
                scrim,
            });
        }
        self.mode = mode;
    }

    fn elapsed(&self) -> Option<f32> {
        self.transition.as_ref().map(|motion| {
            let duration = if self.mode == Mode::Expanded { OPEN_MS } else { CLOSE_MS };
            motion.start.elapsed().as_secs_f32() * 1000. / duration
        })
    }

    fn scrim(&self) -> f32 {
        let target = if self.mode == Mode::Expanded { 1. } else { 0. };
        match (&self.transition, self.elapsed()) {
            (Some(motion), Some(t)) if t < 1. => {
                motion.scrim + (target - motion.scrim) * crate::dock::css_out(t)
            }
            _ => target,
        }
    }

    pub(super) fn show_toggle(&self) -> bool {
        self.mode == Mode::Expanded || self.mode == Mode::Dismissed && self.overflows
    }
}

impl Desktop {
    pub(crate) fn composer_focus_open(&self) -> bool {
        self.composer_ui.focus.mode == Mode::Expanded
    }

    pub(crate) fn composer_focus_layered(&self) -> bool {
        self.composer_focus_open() || self.composer_ui.focus.transition.is_some()
    }

    fn composer_focus_animated(&self, cx: &Context<Self>) -> bool {
        !cx.reduce_motion() && !self.lite_mode()
    }

    pub(super) fn fit_composer_focus(
        &mut self,
        compact: bool,
        text_height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.composer.read(cx);
        let empty = editor.text().chars().all(char::is_whitespace);
        let focused = editor.focus_handle(cx).is_focused(window);
        let height = self.composer_triggers.composer_height();
        let animate = self.composer_focus_animated(cx);
        let can_enter = !crate::shell::modal_open(window, cx);
        let focus = &mut self.composer_ui.focus;
        let was_card = !self.composer_ui.compact;
        if focus.mode != Mode::Expanded && focus.transition.is_none() && was_card && !compact {
            if let Some(text) = self.composer_triggers.anchors.text_height.get() {
                focus.compact_chrome = Some(height - text);
            }
        }
        focus.overflows = !compact && !empty && text_height > COMPACT_TEXT_MAX;
        let mode = match focus.mode {
            _ if empty => Mode::Compact,
            Mode::Compact if focus.overflows && was_card && can_enter => Mode::Expanded,
            Mode::Expanded if !focus.overflows => Mode::Compact,
            mode => mode,
        };
        let entering = focus.mode != Mode::Expanded && mode == Mode::Expanded;
        focus.set(mode, height, animate && !empty);
        if !animate || focus.elapsed().is_some_and(|t| t >= 1.) {
            focus.transition = None;
        }
        if entering && !focused && !self.has_open_composer_picker() {
            let desktop = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    if app.composer_focus_open() && !crate::shell::modal_open(window, cx) {
                        app.focus_composer(window, cx);
                    }
                });
            });
        }
    }

    pub(super) fn composer_focus_height(
        &self,
        compact: bool,
        text_height: f32,
        window: &Window,
    ) -> Option<Pixels> {
        let focus = &self.composer_ui.focus;
        let viewport = window.viewport_size().height;
        let expanded = self.composer_focus_open();
        let target = if expanded {
            (viewport * FOCUS_HEIGHT).min(viewport - px(96. + crate::theme::GAP))
        } else if compact {
            px(52.)
        } else {
            focus.compact_chrome.unwrap_or(px(64.)) + px(text_height)
        };
        let target = target.max(px(52.));
        match (&focus.transition, focus.elapsed()) {
            (Some(motion), Some(t)) => {
                let t = if expanded {
                    t
                } else {
                    (t * CLOSE_MS - CLOSE_DELAY_MS) / (CLOSE_MS - CLOSE_DELAY_MS)
                };
                // The web samples springEasing(535) across 399 ms for its CSS linear() easing.
                let sample = |i: f32| {
                    if i >= SPRING_SAMPLES {
                        return 1.;
                    }
                    let x = 535_f32.sqrt() * 0.399 * i / SPRING_SAMPLES;
                    ((1. - (1. + x) * (-x).exp()) * 10_000.).round() / 10_000.
                };
                let step = t.clamp(0., 1.) * SPRING_SAMPLES;
                let lower = sample(step.floor());
                let progress = lower + (sample(step.ceil()) - lower) * step.fract();
                Some(motion.height + (target - motion.height) * progress)
            }
            _ => expanded.then_some(target),
        }
    }

    pub(super) fn dismiss_composer_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_composer_focus(Mode::Dismissed, window, cx);
    }

    pub(super) fn escape_composer_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.composer_focus_open()
            || crate::shell::modal_open(window, cx)
            || matches!(
                self.composer_ui.dictation.phase(),
                Some(DictationPhase::Starting | DictationPhase::Listening)
            )
        {
            return false;
        }
        self.dismiss_composer_focus(window, cx);
        true
    }

    fn set_composer_focus(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let height = self.composer_triggers.composer_height();
        let animate = self.composer_focus_animated(cx);
        self.composer_ui.focus.set(mode, height, animate);
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub(super) fn render_composer_focus_toggle(&self, cx: &Context<Self>) -> Button {
        let expanded = self.composer_focus_open();
        let path = if expanded {
            "M4.5 1v3.5H1M7.5 1v3.5H11M4.5 11V7.5H1M7.5 11V7.5H11"
        } else {
            "M1 4.5V1h3.5M11 4.5V1H7.5M1 7.5V11h3.5M11 7.5V11H7.5"
        };
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"#);
        let palette = self.palette;
        let label = if expanded { tr("Exit focus mode") } else { tr("Expand composer") };
        Button::new("composer-focus-toggle")
            .cursor_pointer()
            .accessibility_label(label)
            .tooltip(if expanded { tr("Exit focus mode (Esc)") } else { label })
            .small()
            .size(px(22.))
            .p_0()
            .rounded(px(6.))
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(palette.muted)
                    .hover(palette.soft)
                    .active(palette.soft),
            )
            .child(gpui_component::Icon::empty().data(svg.as_bytes()).size(px(11.)))
            .on_click(cx.listener(move |app, _, window, cx| {
                if expanded {
                    app.dismiss_composer_focus(window, cx);
                } else {
                    app.set_composer_focus(Mode::Expanded, window, cx);
                }
            }))
    }

    pub(super) fn render_composer_focus_scrim(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let opacity = self.composer_ui.focus.scrim();
        let expanded = self.composer_focus_open();
        if !expanded && opacity <= 0. {
            return None;
        }
        let size = window.viewport_size();
        let p = self.palette;
        let scrim = if self.lite_mode() {
            div().size_full().bg(self.chrome_scrim(0.28).opacity(opacity))
        } else {
            let gradient = |top: gpui::Hsla, bottom: gpui::Hsla| {
                gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(top.opacity(opacity), 0.),
                    gpui::linear_color_stop(bottom.opacity(opacity), 1.),
                )
            };
            if !p.appearance.is_light() && p.appearance != crate::theme::Appearance::Carbon {
                div().size_full().bg(gradient(gpui::black().opacity(0.24), gpui::black().opacity(0.48)))
            } else {
                let middle = p.bg.opacity(0.28);
                div().size_full().flex().flex_col()
                    .child(div().h(gpui::relative(0.52)).bg(gradient(p.ink.opacity(0.15), middle)))
                    .child(div().flex_1().bg(gradient(middle, p.ink.opacity(0.26))))
            }
        };
        Some(gpui::deferred(
            gpui::anchored().position(gpui::point(px(0.), px(0.))).child(
                div()
                    .id("composer-focus-scrim")
                    .w(size.width)
                    .h(size.height)
                    .child(scrim)
                    .when(expanded, |scrim| {
                        scrim.occlude()
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.dismiss_composer_focus(window, cx);
                            }))
                    }),
            ),
        ).with_priority(SCRIM_LAYER).into_any_element())
    }
}
