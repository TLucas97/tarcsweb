//! Cached sub-views of the window. On a frame driven only by the pulse clock (LEDs, work dots),
//! a part nobody notified replays last frame's layout and paint instead of rendering again.
//! Any other frame renders every part, so nothing outside the clock can go stale.

use super::Desktop;
use gpui::{
    AnyElement, AppContext as _, Context, DispatchPhase, Entity, IntoElement, KeyDownEvent, ModifiersChangedEvent,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, ScrollEvent, SharedString, Size,
    Refineable as _, StyleRefinement, Styled, Subscription, WeakEntity, Window, canvas, div, prelude::FluentBuilder,
    px,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

type Body = Rc<dyn Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) -> AnyElement>;

/// A full frame at least this often while the clock runs, so nothing can stay stale for longer.
const FULL_EVERY: Duration = Duration::from_secs(1);

/// How a part takes its size and whether it can reuse layout and paint.
#[derive(Clone)]
pub(crate) enum Fit {
    /// Sized by its parent through these styles, never by its content.
    Fill(StyleRefinement),
    /// Sized by its content; a cached frame keeps the last measured size.
    Measured,
    /// Sized by its content on every frame.
    Live,
}

struct Slot {
    body: Option<Body>,
    fit: Fit,
    cached: bool,
    size: Option<Size<Pixels>>,
}

pub(crate) struct Part {
    desktop: WeakEntity<Desktop>,
    slot: Rc<RefCell<Slot>>,
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (body, fit, cached) = {
            let slot = self.slot.borrow();
            (slot.body.clone(), slot.fit.clone(), slot.cached)
        };
        let content = body.and_then(|body| self.desktop.update(cx, |app, cx| body(app, window, cx)).ok());
        // Cached, the part is laid out as a root at the bounds its slot already holds.
        let mut root = div();
        match (&fit, cached) {
            (_, true) => root = root.size_full(),
            (Fit::Fill(style), false) => root.style().refine(style),
            (Fit::Measured | Fit::Live, false) => root = root.flex_none(),
        }
        let slot = self.slot.clone();
        root.relative().flex().flex_col().children(content).when(!matches!(fit, Fit::Fill(_)), |root| {
            root.child(canvas(move |bounds, _, _| slot.borrow_mut().size = Some(bounds.size), |_, _, _, _| {})
                .absolute().inset_0())
        })
    }
}

pub(crate) struct Parts {
    map: HashMap<SharedString, (Entity<Part>, Rc<RefCell<Slot>>)>,
    /// Content-sized parts replay only on clock frames; parent-sized ones also when every part was notified.
    reuse: bool,
    reuse_fill: bool,
    /// Set when the shell or input notified every part.
    dirty: Rc<Cell<bool>>,
    views: Rc<RefCell<Vec<gpui::EntityId>>>,
    last_full: Instant,
    viewport: Size<Pixels>,
    used: RefCell<std::collections::HashSet<SharedString>>,
    pending: RefCell<Vec<SharedString>>,
    grid: Entity<Grid>,
    _observer: Subscription,
}

/// Glow redraws at most this often while the pointer moves.
const GRID_FRAME: Duration = Duration::from_millis(33);

/// The background grid in its own view, so a glow frame re-renders it while every part replays.
pub(crate) struct Grid {
    palette: crate::theme::Palette,
    light: bool,
    last: Rc<Cell<Option<Instant>>>,
    trailing: Rc<Cell<bool>>,
}

impl Grid {
    fn redraw(view: gpui::EntityId, window: &mut Window, cx: &mut gpui::App) {
        crate::dock::mark_clock_frame(window, cx);
        cx.notify(view);
    }
}

impl Render for Grid {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity_id();
        let (last, trailing) = (self.last.clone(), self.trailing.clone());
        let follow = canvas(|_, _, _| (), move |_, _, window, _| {
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || trailing.get() {
                    return;
                }
                let wait = last.get().map_or(Duration::ZERO, |at| GRID_FRAME.saturating_sub(at.elapsed()));
                if wait.is_zero() {
                    last.set(Some(Instant::now()));
                    Grid::redraw(view, window, cx);
                    return;
                }
                // One trailing frame lands the glow where the pointer stopped.
                trailing.set(true);
                let (last, trailing) = (last.clone(), trailing.clone());
                window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(wait).await;
                    trailing.set(false);
                    last.set(Some(Instant::now()));
                    cx.update(|window, cx| Grid::redraw(view, window, cx)).ok();
                }).detach();
            });
        });
        div().absolute().top_0().left_0().size_full()
            .child(crate::panels::background_grid(self.palette, 32, self.light))
            .when(self.light, |grid| grid.child(follow.absolute().size(px(0.))))
    }
}

impl Parts {
    pub(crate) fn new(cx: &mut Context<Desktop>) -> Self {
        crate::dock::pulse_root(cx.entity_id(), cx);
        let dirty = Rc::new(Cell::new(true));
        let views: Rc<RefCell<Vec<gpui::EntityId>>> = Rc::default();
        let (flag, notify) = (dirty.clone(), views.clone());
        let grid = cx.new(|_| Grid {
            palette: crate::theme::Palette::new(crate::theme::Appearance::Dark),
            light: false,
            last: Rc::default(),
            trailing: Rc::default(),
        });
        Self {
            grid,
            map: HashMap::new(),
            reuse: false,
            reuse_fill: false,
            dirty,
            views,
            last_full: Instant::now(),
            viewport: Size::default(),
            used: RefCell::default(),
            pending: RefCell::default(),
            _observer: cx.observe_self(move |_, cx| {
                flag.set(true);
                notify.borrow().iter().for_each(|view| gpui::App::notify(cx, *view));
            }),
        }
    }

    /// Decides whether this frame may replay parts, and makes sure each key has its view.
    pub(crate) fn begin_frame(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        let ticked = crate::dock::take_pulse_tick(window, cx);
        let dirty = self.dirty.replace(false);
        let viewport = window.viewport_size();
        // A frame with neither cause came from something unknown, so it renders everything.
        // gpui rebuilds the accessibility tree from painted nodes only, so replay is off while it is read.
        let known = (ticked || dirty)
            && !window.is_a11y_active()
            && viewport == self.viewport
            && self.last_full.elapsed() < FULL_EVERY;
        self.reuse = known && !dirty;
        self.reuse_fill = known;
        self.viewport = viewport;
        if !known {
            self.last_full = Instant::now();
        }
        // The shell places every part each frame, cached or not, so unplaced ones are gone.
        let used = std::mem::take(self.used.get_mut());
        self.map.retain(|key, _| used.contains(key));
        for key in std::mem::take(self.pending.get_mut()) {
            self.map.entry(key.clone()).or_insert_with(|| {
                let slot = Rc::new(RefCell::new(Slot { body: None, fit: Fit::Measured, cached: false, size: None }));
                let desktop = cx.weak_entity();
                let view = cx.new(|_| Part { desktop, slot: slot.clone() });
                (view, slot)
            });
        }
        *self.views.borrow_mut() = self.map.values().map(|(view, _)| view.entity_id()).collect();
    }

    pub(crate) fn mode(&self) -> &'static str {
        match (self.reuse, self.reuse_fill) {
            (true, _) => "replay",
            (false, true) => "notified",
            _ => "full",
        }
    }

    /// True while this frame replays cached parts.
    pub(crate) fn reusing(&self) -> bool {
        self.reuse
    }

    /// The part for `key` drawing `body`, or `None` when no view was prepared for that key.
    pub(crate) fn place(
        &self,
        key: &str,
        fit: Fit,
        body: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) -> AnyElement + 'static,
    ) -> Option<AnyElement> {
        let Some((view, slot)) = self.map.get(key) else {
            self.pending.borrow_mut().push(key.into());
            return None;
        };
        self.used.borrow_mut().insert(key.into());
        let mut slot = slot.borrow_mut();
        let style = match &fit {
            Fit::Fill(style) => Some(style.clone()).filter(|_| self.reuse_fill),
            Fit::Measured => slot.size.filter(|_| self.reuse)
                .map(|size| StyleRefinement::default().flex_none().w(size.width).h(size.height)),
            Fit::Live => None,
        };
        slot.body = Some(Rc::new(body));
        slot.fit = fit;
        slot.cached = style.is_some();
        Some(match style {
            Some(style) => view.clone().cached(style).into_any_element(),
            None => view.clone().into_any_element(),
        })
    }

    /// The background grid; `light` turns on the pointer glow.
    pub(crate) fn grid(&self, palette: crate::theme::Palette, light: bool, cx: &mut Context<Desktop>) -> AnyElement {
        self.grid.update(cx, |grid, _| {
            grid.palette = palette;
            grid.light = light;
        });
        self.grid.clone().into_any_element()
    }

    /// Input marks the next frame full; painted once per frame from the window root.
    /// A bare pointer move does not: gpui notifies the view whose hover state flipped, and drags refresh.
    pub(crate) fn watch_input(&self) -> AnyElement {
        let dirty = self.dirty.clone();
        let views = self.views.clone();
        canvas(|_, _, _| (), move |_, _, window, _| {
            let mark = |dirty: &Rc<Cell<bool>>| {
                let (dirty, views) = (dirty.clone(), views.clone());
                move |phase: DispatchPhase, cx: &mut gpui::App| if phase == DispatchPhase::Capture {
                    dirty.set(true);
                    views.borrow().iter().for_each(|view| cx.notify(*view));
                }
            };
            let on = mark(&dirty);
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| on(phase, cx));
            let on = mark(&dirty);
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| on(phase, cx));
            let on = mark(&dirty);
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| on(phase, cx));
            let on = mark(&dirty);
            window.on_key_event(move |_: &KeyDownEvent, phase, _, cx| on(phase, cx));
            let on = mark(&dirty);
            window.on_modifiers_changed(move |_: &ModifiersChangedEvent, _, cx| on(DispatchPhase::Capture, cx));
        })
        .absolute()
        .size(px(0.))
        .into_any_element()
    }
}
