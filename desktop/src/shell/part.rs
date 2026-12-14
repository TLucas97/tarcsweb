//! Cached sub-views of the window. On a frame driven only by the pulse clock (LEDs, work dots),
//! a part nobody notified replays last frame's layout and paint instead of rendering again.
//! Any other frame renders every part, so nothing outside the clock can go stale.

use super::Desktop;
use crate::theme::{
    backdrop::Backdrop,
    carbon::CarbonBackground,
    fades::{Edge, EdgeFades, Live},
};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, DispatchPhase, Entity, Hsla, IntoElement, KeyDownEvent,
    ModifiersChangedEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Render, ScrollEvent, SharedString, Size, Refineable as _, StyleRefinement, Styled, Subscription, Task,
    WeakEntity, Window, canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::FluentBuilder,
    px, size,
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

/// Windows whose next frame an ambient loop asked for (the robot walk, the queued bead).
#[derive(Default)]
struct AmbientFrames(std::collections::HashSet<gpui::WindowId>);

impl gpui::Global for AmbientFrames {}

/// Lets the next frame replay parts when the frame before rendered them, for a loop at display rate.
pub(crate) fn mark_ambient_frame(window: &Window, cx: &mut App) {
    cx.default_global::<AmbientFrames>().0.insert(window.window_handle().window_id());
}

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

struct WorkingSlot(WeakEntity<Desktop>);

impl Render for WorkingSlot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |desktop, cx| desktop.render_working_slot(cx).into_any_element())
            .unwrap_or_else(|_| gpui::Empty.into_any_element())
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl Part {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
    working: Entity<WorkingSlot>,
    views: Rc<RefCell<Vec<gpui::EntityId>>>,
    last_full: Instant,
    viewport: Size<Pixels>,
    used: RefCell<std::collections::HashSet<SharedString>>,
    pending: RefCell<Vec<SharedString>>,
    grid: Entity<Grid>,
    pub(crate) carbon: CarbonBackground,
    fades: EdgeFades,
    _observer: Subscription,
}

/// Glow redraws at most this often while the pointer moves.
const GRID_FRAME: Duration = Duration::from_millis(33);
const GRID_CELL: usize = 32;
const GRID_RADIUS: f32 = 180.;
const STREAK_LENGTH: f32 = 48.;

#[derive(Clone, Copy)]
struct GridStreak {
    start: Point<Pixels>,
    born: Instant,
    across: bool,
    distance: f32,
    duration: Duration,
}

impl GridStreak {
    fn new(now: Instant, viewport: Size<Pixels>) -> Self {
        let across = rand::random_bool(0.5);
        let length = (GRID_CELL * rand::random_range(5..15)) as f32;
        let direction = if rand::random_bool(0.5) { 1. } else { -1. };
        let cell = GRID_CELL as f32;
        let grid_line = |extent: Pixels| px((rand::random::<f32>() * f32::from(extent) / cell).floor() * cell);
        Self {
            start: point(grid_line(viewport.width), grid_line(viewport.height)),
            born: now,
            across,
            distance: length * direction,
            duration: Duration::from_secs_f32(length * 0.009),
        }
    }

    fn paint(self, bounds: Bounds<Pixels>, now: Instant, accent: Hsla, alpha: f32, window: &mut Window) {
        let time = (now.duration_since(self.born).as_secs_f32() / self.duration.as_secs_f32()).min(1.);
        let travel = time * time * (3. - 2. * time);
        let opacity = alpha * (time / 0.15).min(1.).min((1. - time) / 0.25);
        let shift = px(travel * self.distance - STREAK_LENGTH / 2.);
        let (offset, size, angle) = if self.across {
            (point(shift, px(0.)), size(px(STREAK_LENGTH), px(1.)), 90.)
        } else {
            (point(px(0.), shift), size(px(1.), px(STREAK_LENGTH)), 180.)
        };
        let angle = if self.distance > 0. { angle } else { (angle + 180.) % 360. };
        window.paint_quad(fill(Bounds::new(bounds.origin + self.start + offset, size), linear_gradient(
            angle, linear_color_stop(accent.opacity(0.), 0.), linear_color_stop(accent.opacity(0.9 * opacity), 1.),
        )));
    }
}

/// The background grid in its own view, so a glow frame re-renders it while every part replays.
pub(crate) struct Grid {
    desktop: WeakEntity<Desktop>,
    palette: crate::theme::Palette,
    light: bool,
    kind: Backdrop,
    lite: bool,
    elapsed: Duration,
    last: Rc<Cell<Option<Instant>>>,
    trailing: Rc<Cell<bool>>,
    lamp: Point<Pixels>,
    glow: f32,
    streaks: [Option<GridStreak>; 4],
    streak_timer: Option<Task<()>>,
    streak_due: bool,
    /// Whether the last frame moved, so the transcript fades repaint the same state.
    active: bool,
}

impl Grid {
    fn redraw(view: gpui::EntityId, window: &mut Window, cx: &mut gpui::App) {
        crate::dock::mark_clock_frame(window, cx);
        cx.notify(view);
    }

    fn motion_allowed(&self, window: &Window, cx: &App) -> bool {
        self.light && window.is_window_active() && window.is_visible() && !cx.reduce_motion()
            && self.desktop.read_with(cx, |app, _| {
                app.window_visible && !app.lite_mode() && app.panel_ui.preferences.backdrop == self.kind
                    && app.palette.appearance != crate::theme::Appearance::Carbon
                    && app.store.active.transcript.status != crate::protocol::Status::Working
            }).unwrap_or(false)
    }

    fn paint_lamp(bounds: Bounds<Pixels>, center: Point<Pixels>, glow: Hsla, window: &mut Window) {
        let radius = GRID_RADIUS;
        let core = 0.35 * radius;
        let center = center - bounds.origin;
        for (vertical, fixed, along, extent) in [
            (true, center.x, center.y, bounds.size.width),
            (false, center.y, center.x, bounds.size.height),
        ] {
            let start = ((f32::from(fixed) - radius).max(0.) / GRID_CELL as f32).ceil() as usize;
            let end = (f32::from(fixed) + radius).min(f32::from(extent));
            for line in (start * GRID_CELL..end.max(0.) as usize).step_by(GRID_CELL) {
                let distance = (line as f32 - f32::from(fixed)).abs();
                let outer = (radius * radius - distance * distance).max(0.).sqrt();
                let inner = (core * core - distance * distance).max(0.).sqrt();
                let peak = glow.opacity(((radius - distance) / (radius - core)).clamp(0., 1.));
                let clear = glow.opacity(0.);
                let segments = [(-outer, -inner, clear, peak), (-inner, inner, peak, peak), (inner, outer, peak, clear)];
                for (from, to, a, b) in segments {
                    if to - from < 1. {
                        continue;
                    }
                    let at = along + px(from);
                    let length = px(to - from);
                    let (origin, size, angle) = if vertical {
                        (point(px(line as f32), at), size(px(1.), length), 180.)
                    } else {
                        (point(at, px(line as f32)), size(length, px(1.)), 90.)
                    };
                    window.paint_quad(fill(Bounds::new(bounds.origin + origin, size), linear_gradient(
                        angle, linear_color_stop(a, 0.), linear_color_stop(b, 1.),
                    )));
                }
            }
        }
    }
}

impl Render for Grid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity_id();
        let (last, trailing) = (self.last.clone(), self.trailing.clone());
        let active = self.motion_allowed(window, cx);
        self.active = active;
        let kind = self.kind;
        let now = Instant::now();
        if active {
            for streak in &mut self.streaks {
                if streak.is_some_and(|streak| now.duration_since(streak.born) >= streak.duration) {
                    *streak = None;
                }
            }
            if std::mem::take(&mut self.streak_due)
                && let Some(slot) = self.streaks.iter_mut().find(|streak| streak.is_none())
            {
                *slot = Some(GridStreak::new(now, window.viewport_size()));
            }
            if self.streak_timer.is_none() {
                let grid = cx.weak_entity();
                self.streak_timer = Some(window.spawn(cx, async move |cx| {
                    let pause = Duration::from_millis(rand::random_range(500..1900));
                    cx.background_executor().timer(pause).await;
                    cx.update(|window, cx| {
                        let _ = grid.update(cx, |grid, cx| {
                            grid.streak_timer = None;
                            if grid.motion_allowed(window, cx) {
                                grid.streak_due = true;
                                Self::redraw(view, window, cx);
                            }
                        });
                    }).ok();
                }));
            }

            let elapsed = last.replace(Some(now)).map_or(GRID_FRAME, |last| now.duration_since(last));
            self.elapsed += elapsed.min(GRID_FRAME * 4);
            let frames = (elapsed.as_secs_f32() * 60.).clamp(0., 4.);
            let cursor = window.mouse_position();
            let inside = window.is_window_hovered() && Bounds::new(point(px(0.), px(0.)), window.viewport_size()).contains(&cursor);
            if inside {
                self.lamp = if self.glow < 0.02 { cursor } else { self.lamp + (cursor - self.lamp) * (1. - 0.8_f32.powf(frames)) };
            }
            let target = f32::from(inside);
            self.glow += (target - self.glow) * (1. - 0.9_f32.powf(frames));
            let remaining = if inside { cursor - self.lamp } else { point(px(0.), px(0.)) };
            let settled = f32::from(remaining.x.abs() + remaining.y.abs()) < 0.3 && (target - self.glow).abs() < 0.005;
            if settled {
                self.glow = target;
                if inside {
                    self.lamp = cursor;
                }
            }
            if !settled || self.streaks.iter().any(Option::is_some) {
                crate::dock::pulse_step(window, cx, GRID_FRAME.as_millis() as u64);
            }
        } else {
            self.glow = 0.;
            self.streak_timer = None;
            self.streak_due = false;
            self.streaks = [None; 4];
            last.set(None);
        }

        let lamp = self.lamp;
        let accent = self.palette.accent;
        let lit = if self.palette.appearance.is_light() { 0.13 } else { 0.08 };
        let glow = self.glow;
        let streaks = self.streaks;
        let effects = canvas(|_, _, _| (), move |bounds, _, window, _| {
            if glow > 0. {
                Self::paint_lamp(bounds, lamp, accent.opacity(lit * glow), window);
            }
            for streak in streaks.into_iter().flatten() {
                streak.paint(bounds, now, accent, 1., window);
            }
        }).absolute().inset_0();
        let grid = cx.weak_entity();
        let follow = canvas(|_, _, _| (), move |_, _, window, _| {
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || trailing.get() {
                    return;
                }
                let wait = last.get().map_or(Duration::ZERO, |at| GRID_FRAME.saturating_sub(at.elapsed()));
                if wait.is_zero() {
                    Grid::redraw(view, window, cx);
                    return;
                }
                // One trailing frame lands the glow where the pointer stopped.
                trailing.set(true);
                let trailing = trailing.clone();
                let grid = grid.clone();
                window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(wait).await;
                    trailing.set(false);
                    cx.update(|window, cx| {
                        if grid.read_with(cx, |grid, cx| grid.motion_allowed(window, cx)).unwrap_or(false) {
                            Grid::redraw(view, window, cx);
                        }
                    }).ok();
                }).detach();
            });
        });
        div().absolute().top_0().left_0().size_full().overflow_hidden()
            .child(kind.layer(self.palette, GRID_CELL))
            .when(active && kind == Backdrop::Grid, |grid| grid.child(effects).child(follow.absolute().size(px(0.))))
    }
}

impl Parts {
    pub(crate) fn new(cx: &mut Context<Desktop>) -> Self {
        crate::dock::pulse_root(cx.entity_id(), cx);
        let dirty = Rc::new(Cell::new(true));
        let views: Rc<RefCell<Vec<gpui::EntityId>>> = Rc::default();
        let (flag, notify) = (dirty.clone(), views.clone());
        let desktop = cx.weak_entity();
        let working = cx.new(|_| WorkingSlot(desktop.clone()));
        let grid = cx.new(|_| Grid {
            desktop,
            palette: crate::theme::Palette::new(crate::theme::Appearance::Dark),
            light: false,
            kind: Backdrop::Grid,
            lite: false,
            elapsed: Duration::ZERO,
            last: Rc::default(),
            trailing: Rc::default(),
            lamp: Point::default(),
            glow: 0.,
            streaks: [None; 4],
            streak_timer: None,
            streak_due: false,
            active: false,
        });
        Self {
            grid,
            carbon: CarbonBackground::default(),
            fades: EdgeFades::default(),
            map: HashMap::new(),
            reuse: false,
            reuse_fill: false,
            dirty,
            working,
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
        let id = window.window_handle().window_id();
        let ambient = cx.default_global::<AmbientFrames>().0.remove(&id);
        let viewport = window.viewport_size();
        // A frame with neither cause came from something unknown, so it renders everything.
        // gpui rebuilds the accessibility tree from painted nodes only, so replay is off while it is read.
        let known = (ticked || dirty || ambient)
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
        *self.views.borrow_mut() = self.map.values().map(|(view, _)| view.entity_id())
            .chain(std::iter::once(self.working.entity_id())).collect();
    }

    pub(crate) fn working_slot(&self) -> impl IntoElement + use<> {
        self.working.clone()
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

    /// The same view owns each backdrop so switching can't leave a second clock running.
    pub(crate) fn grid(&self, palette: crate::theme::Palette, kind: Backdrop, light: bool, lite: bool, cx: &mut Context<Desktop>) -> AnyElement {
        self.grid.update(cx, |grid, _| {
            grid.palette = palette;
            grid.kind = kind;
            grid.lite = lite;
            grid.light = light;
        });
        self.grid.clone().into_any_element()
    }

    /// The transcript's top and bottom fades, painted after the conversation part from the edges it laid out.
    /// Outside the part, so a replayed conversation still gets the backdrop's current frame.
    pub(crate) fn edge_fades(
        &self,
        palette: crate::theme::Palette,
        backdrop: Option<Backdrop>,
        edges: Rc<Cell<[Option<Edge>; 2]>>,
    ) -> AnyElement {
        let grid = self.grid.clone();
        let carbon = (palette.appearance == crate::theme::Appearance::Carbon).then(|| self.carbon.clone());
        let fades = self.fades.clone();
        canvas(|_, _, _| (), move |_, _, window, cx| {
            let root = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
            let grid = grid.read(cx);
            let active = grid.active;
            let live = backdrop.map(|kind| Live { kind, cell: GRID_CELL });
            let (lamp, glow, streaks, accent) = (grid.lamp, grid.glow, grid.streaks, palette.accent);
            let lit = if palette.appearance.is_light() { 0.13 } else { 0.08 };
            let lights = active && backdrop == Some(Backdrop::Grid);
            let now = Instant::now();
            let effects = move |_: Bounds<Pixels>, alpha: f32, window: &mut Window| {
                if !lights {
                    return;
                }
                if glow > 0. {
                    Grid::paint_lamp(root, lamp, accent.opacity(lit * glow * alpha), window);
                }
                for streak in streaks.into_iter().flatten() {
                    streak.paint(root, now, accent, alpha, window);
                }
            };
            for edge in edges.get().into_iter().flatten() {
                if carbon.as_ref().is_some_and(|carbon| carbon.paint_fade(edge.band, edge.opaque_top, window)) {
                    continue;
                }
                fades.paint(edge, root, palette, live, &effects, window);
            }
        })
        .absolute()
        .inset_0()
        .into_any_element()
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
