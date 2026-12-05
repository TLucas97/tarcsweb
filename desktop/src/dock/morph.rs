use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, ScrollHandle, Window, point, px,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Instant,
};

const MORPH_MS: f32 = 420.;
const STAGGER_MS: f32 = 14.;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(crate) enum DockItem {
    Frame,
    Folder,
    New,
    All,
    Mode,
    Title,
}

pub(super) struct SidebarShift {
    pub id: ElementId,
    pub child: AnyElement,
    pub scroll: ScrollHandle,
    pub lite: bool,
}

#[derive(Default)]
struct SidebarPosition {
    top: Option<Pixels>,
    travel: Option<(Instant, Pixels, f32)>,
}

impl IntoElement for SidebarShift {
    type Element = Self;

    fn into_element(self) -> Self { self }
}

impl Element for SidebarShift {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> { Some(self.id.clone()) }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let viewport = self.scroll.bounds();
        let top = bounds.top() - viewport.top() - self.scroll.offset().y;
        let state = window.use_keyed_state("sidebar-shift", cx, |_, _| SidebarPosition::default());
        let animate = !self.lite && !cx.reduce_motion() && window.is_visible()
            && bounds.bottom() > viewport.top() - px(120.)
            && bounds.top() < viewport.bottom() + px(120.);
        let travel = state.update(cx, |state, _| {
            let previous = state.top.replace(top);
            if !animate {
                state.travel = None;
                return px(0.);
            }
            let sample = |(started, distance, duration): (Instant, Pixels, f32)| {
                distance * (1. - super::css_out((started.elapsed().as_secs_f32() / duration).min(1.)))
            };
            match previous {
                Some(previous) if (previous - top).abs() > px(1.) => {
                    let remaining = state.travel.map_or(px(0.), sample);
                    state.travel = Some((Instant::now(), previous - top + remaining, 0.28));
                }
                None => state.travel = Some((Instant::now(), px(-4.), 0.20)),
                _ => {}
            }
            let travel = state.travel.map_or(px(0.), sample);
            if travel.abs() < px(0.25) {
                state.travel = None;
                px(0.)
            } else {
                travel
            }
        });
        if travel != px(0.) {
            window.request_animation_frame();
        }
        window.with_element_offset(point(px(0.), travel), |window| self.child.prepaint(window, cx));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

type ItemBounds = HashMap<DockItem, Bounds<Pixels>>;

/// Where the shared controls sit in one dock layout, read when the other layout takes over.
#[derive(Default, Clone)]
pub(crate) struct DockBounds(Rc<RefCell<ItemBounds>>);

impl DockBounds {
    pub(crate) fn clear(&self) {
        self.0.borrow_mut().retain(|key, _| *key == DockItem::Frame);
    }

    pub(crate) fn frame(&self) -> Option<Bounds<Pixels>> {
        self.0.borrow().get(&DockItem::Frame).copied()
    }

    pub(crate) fn measure(&self, key: DockItem, child: impl IntoElement) -> AnyElement {
        DockItemElement {
            placement: Placement::Measure(self.clone(), key),
            child: Some(child.into_any_element()),
        }
        .into_any_element()
    }

    pub(crate) fn flight(&self, to_top: bool) -> DockFlight {
        DockFlight {
            origins: Rc::new(self.0.borrow().clone()),
            stagger: Rc::default(),
            elapsed: 0.,
            to_top,
        }
    }
}

pub(crate) struct DockFlight {
    origins: Rc<ItemBounds>,
    stagger: Rc<Cell<usize>>,
    elapsed: f32,
    to_top: bool,
}

impl DockFlight {
    pub(crate) fn to_top(&self) -> bool {
        self.to_top
    }

    /// The old box's corner radius: the sidebar's 12px or the top dock's 11px.
    pub(crate) fn old_radius(&self) -> f32 {
        if self.to_top { 12. } else { 11. }
    }

    pub(crate) fn tick(&mut self, elapsed: f32) {
        self.elapsed = elapsed;
        self.stagger.set(0);
    }

    pub(crate) fn old_frame(&self) -> Option<(Bounds<Pixels>, f32)> {
        let opacity = 1. - super::css_ease((self.elapsed / 200.).clamp(0., 1.));
        self.origins
            .get(&DockItem::Frame)
            .copied()
            .zip((opacity > 0.).then_some(opacity))
    }

    pub(crate) fn frame_opacity(&self) -> f32 {
        ((self.elapsed - 220.) / 240.).clamp(0., 1.)
    }

    pub(crate) fn list_opacity(&self) -> f32 {
        ((self.elapsed - 210.) / 220.).clamp(0., 1.)
    }

    pub(super) fn place(&self, key: DockItem, child: impl IntoElement) -> AnyElement {
        let child = child.into_any_element();
        let Some(origin) = self.origins.get(&key).copied() else {
            return child;
        };
        DockItemElement {
            placement: Placement::Fly {
                origin,
                elapsed: self.elapsed,
                stagger: self.stagger.clone(),
                title: key == DockItem::Title,
            },
            child: Some(child),
        }
        .into_any_element()
    }
}

enum Placement {
    Measure(DockBounds, DockItem),
    Fly {
        origin: Bounds<Pixels>,
        elapsed: f32,
        stagger: Rc<Cell<usize>>,
        title: bool,
    },
}

struct DockItemElement {
    placement: Placement,
    child: Option<AnyElement>,
}

impl IntoElement for DockItemElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for DockItemElement {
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
            self.child
                .as_mut()
                .expect("dock item")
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
        match &self.placement {
            Placement::Measure(measured, key) => {
                if bounds.size.width > gpui::px(0.) {
                    let old = measured.0.borrow_mut().insert(key.clone(), bounds);
                    if *key == DockItem::Frame && old.map(|old| old.right()) != Some(bounds.right()) {
                        window.request_animation_frame();
                    }
                }
            }
            Placement::Fly {
                origin,
                elapsed,
                stagger,
                title,
            } => {
                let delta = origin.origin - bounds.origin;
                if f32::from(delta.x).abs() < 0.5 && f32::from(delta.y).abs() < 0.5 {
                    self.child.as_mut().expect("dock item").prepaint(window, cx);
                    return;
                }
                let progress = if *title {
                    elapsed / (MORPH_MS + 4. * STAGGER_MS)
                } else {
                    let index = stagger.get();
                    stagger.set(index + 1);
                    (elapsed - index as f32 * STAGGER_MS) / MORPH_MS
                }
                .clamp(0., 1.);
                if progress < 1. {
                    let remaining = 1. - crate::theme::bezier([0.16, 1., 0.30, 1.], progress);
                    let travel = delta * remaining;
                    let mut clip = bounds;
                    clip.origin += travel;
                    // Only the title and shared controls leave their destination bounds.
                    window.defer_draw(
                        self.child.take().expect("dock item"),
                        window.element_offset() + travel,
                        1,
                        Some(ContentMask { bounds: clip }),
                    );
                    return;
                }
            }
        }
        if let Some(child) = &mut self.child {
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
