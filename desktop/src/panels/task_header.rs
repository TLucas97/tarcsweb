use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    Hsla, LayoutId, ParentElement, Pixels, RenderOnce, ScrollHandle, Styled, Window, canvas, div,
    percentage, point, px,
};
use gpui_component::Sizable as _;
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(IntoElement)]
pub(super) struct TaskCheck {
    pub done: bool,
    pub lite: bool,
}

impl RenderOnce for TaskCheck {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("task-check", cx, |_, _| Cell::new((self.done, None)));
        let state = state.read(cx);
        let (was_done, mut changed) = state.get();
        if self.done != was_done {
            changed = Some(Instant::now());
            state.set((self.done, changed));
        }
        let mut progress = if self.done { 1. } else { 0. };
        if self.done && !self.lite && !cx.reduce_motion() && window.is_visible() {
            if let Some(changed) = changed {
                progress = (changed.elapsed().as_secs_f32() / 0.16).min(1.);
                if progress < 1. {
                    window.request_animation_frame();
                }
            }
        }
        div().opacity(progress).child(
            crate::dock::chrome_icon(gpui_kit_assets::IconName::Check)
                .with_size(gpui_component::Size::Size(px(6. + 4. * crate::dock::css_out(progress)))),
        )
    }
}

#[derive(IntoElement)]
pub(super) struct TaskDisclosure {
    pub open: bool,
    pub lite: bool,
}

impl RenderOnce for TaskDisclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("task-disclosure", cx, |_, _| Cell::new((self.open, None)));
        let state = state.read(cx);
        let (previous, mut changed) = state.get();
        if self.open != previous {
            changed = Some(Instant::now());
            state.set((self.open, changed));
        }
        let mut angle = if self.open { 0.25 } else { 0. };
        if !self.lite && !cx.reduce_motion() && window.is_visible()
            && let Some(changed) = changed
        {
            let progress = (changed.elapsed().as_secs_f32() / 0.2).min(1.);
            if progress < 1. {
                let remaining = (1. - crate::dock::css_out(progress)) * 0.25;
                angle += if self.open { -remaining } else { remaining };
                window.request_animation_frame();
            }
        }
        crate::dock::chrome_icon(gpui_kit_assets::IconName::ChevronRight)
            .with_size(px(12.)).rotate(percentage(angle))
    }
}

pub(super) struct TaskScrollMotion {
    pub scroll: ScrollHandle,
    pub from: Pixels,
    pub to: Pixels,
    pub last: Pixels,
    pub start: Instant,
    pub seen: Rc<std::cell::RefCell<Option<(String, String, usize)>>>,
    pub key: (String, String, usize),
}

impl TaskScrollMotion {
    pub(super) fn step(mut self, window: &mut Window, cx: &App) {
        let offset = self.scroll.offset();
        if self.seen.borrow().as_ref() != Some(&self.key) || (offset.y - self.last).abs() > px(1.) {
            return;
        }
        let progress = if cx.reduce_motion() || !window.is_visible() { 1. }
            else { (self.start.elapsed().as_secs_f32() / 0.2).min(1.) };
        self.last = self.from + (self.to - self.from) * crate::dock::css_out(progress);
        self.scroll.set_offset(point(offset.x, self.last));
        if progress < 1. {
            window.on_next_frame(move |window, cx| self.step(window, cx));
        }
        window.refresh();
    }
}

#[derive(IntoElement)]
pub(super) struct ProgressDot {
    pub index: usize,
    pub done: bool,
    pub current: bool,
    pub lite: bool,
    pub coral: Hsla,
    pub wash: Hsla,
}

impl RenderOnce for ProgressDot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(("agent-progress", self.index), cx, |_, _| {
            Cell::new((self.done, self.current, None))
        });
        let state = state.read(cx);
        let (done, current, mut changed) = state.get();
        let animated = !self.lite && !cx.reduce_motion() && window.is_visible();
        if done != self.done || current != self.current {
            changed = Some(Instant::now());
            state.set((self.done, self.current, changed));
        }
        let elapsed = changed.map_or(0., |at| at.elapsed().as_secs_f32());
        let mut opacity = if self.current { 0.6 } else { 1. };
        if animated && self.current {
            opacity = 0.575 - 0.325 * (std::f32::consts::PI * elapsed / 1.4).cos();
        }
        let mut dot = div().size(px(5.)).flex_none().relative().rounded_full()
            .bg(if self.done || self.current { self.coral.opacity(opacity) } else { self.wash });
        let landing = animated && self.done && changed.is_some() && elapsed < 0.46;
        if landing {
            let remaining = 1. - crate::dock::css_out(elapsed / 0.46);
            let spread = px(2.25 * remaining);
            dot = dot.child(div().absolute().inset(-spread).rounded_full()
                .bg(self.coral.opacity(remaining * 0.55)));
        }
        if landing || animated && self.current {
            dot = dot.child(canvas(|_, _, _| (), |bounds, _, window, _| {
                if bounds.intersects(&window.content_mask().bounds) {
                    window.request_animation_frame();
                }
            }).absolute().inset_0());
        }
        dot
    }
}

pub(super) fn scroll_top_fade(scroll: ScrollHandle, surface: Hsla) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        if scroll.offset().y < px(-2.) {
            let fade = gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(surface, 0.),
                gpui::linear_color_stop(surface.opacity(0.), 1.),
            );
            window.paint_quad(gpui::fill(bounds, fade));
        }
    }).absolute().top_0().left_0().right_0().h(px(28.))
}

pub(super) struct TaskHeader {
    pub child: Option<AnyElement>,
    pub group_bottom: Rc<Cell<Pixels>>,
    pub scroll: ScrollHandle,
}

impl IntoElement for TaskHeader {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TaskHeader {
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
        let child = self
            .child
            .as_mut()
            .expect("task header requested layout before prepaint");
        (child.request_layout(window, cx), ())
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
        let mask = window.content_mask();
        let top = self.scroll.bounds().top().max(mask.bounds.top());
        let room = (self.group_bottom.get() - bounds.bottom()).max(px(0.));
        let shift = (top - bounds.top()).clamp(px(0.), room);
        if shift > px(0.) {
            let child = self.child.take().expect("task header can be deferred once");
            let offset = window.element_offset() + point(px(0.), shift);
            window.defer_draw(child, offset, 0, Some(mask));
        } else if let Some(child) = &mut self.child {
            child.prepaint(window, cx);
        }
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
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}
