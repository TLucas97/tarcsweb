//! Hover tooltip for icon-only controls, the same timing as the web client: the first opens after 500 ms,
//! a neighbour opens at once with no animation while one is open or within 300 ms of the last closing.

use super::Palette;
use gpui::{
    Anchor, Animation, AnimationExt as _, App, Bounds, DispatchPhase, ElementId,
    Entity, EntityId, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Task, WeakEntity, Window, WindowId,
    anchored, canvas, deferred, div, point, prelude::FluentBuilder as _, px, relative,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

const DELAY: Duration = Duration::from_millis(500);
const HANDOFF: Duration = Duration::from_millis(300);
const ENTER: Duration = Duration::from_millis(125);
// Above deferred popovers and the focus overlay's layers.
const LAYER: usize = 200;

gpui_kit_assets::icon_assets!(
    MediaIcons,
    [
        ArrowLeftRight,
        Columns2,
        CopyCheck,
        Diff,
        FileX,
        FlipHorizontal2,
        LayoutGrid,
        MapPin,
        Scan,
        ScanSearch,
        Shrink,
        SquareSplitHorizontal
    ]
);

/// Icons for media controls, including Lucide ones outside the kit's default set.
pub(crate) fn media_icon(icon: gpui_kit_assets::IconName) -> gpui_component::Icon {
    use gpui::AssetSource as _;
    match MediaIcons.load(&icon.path()) {
        Ok(Some(bytes)) => gpui_component::Icon::empty().data(&bytes),
        _ => gpui_component::Icon::new(icon),
    }
}

#[derive(Default)]
pub(crate) struct TipCell {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    hovered: bool,
    pressed: bool,
}

struct Open {
    id: EntityId,
    cell: WeakEntity<TipCell>,
    epoch: u64,
    instant: bool,
}

#[derive(Default)]
struct Hub {
    open: Option<Open>,
    closed_at: Option<Instant>,
    pending: Option<(EntityId, Task<()>)>,
    epoch: u64,
}

thread_local! {
    // One per window: the hand-off and the open tooltip never cross windows. Windows are few, so no cleanup.
    static HUBS: RefCell<HashMap<WindowId, Hub>> = RefCell::default();
}

fn with_hub<R>(window: WindowId, f: impl FnOnce(&mut Hub) -> R) -> R {
    HUBS.with_borrow_mut(|hubs| f(hubs.entry(window).or_default()))
}

fn open_now(win: WindowId, cell: &Entity<TipCell>, instant: bool, cx: &mut App) {
    let previous = with_hub(win, |hub| {
        hub.pending = None;
        hub.epoch += 1;
        let open = Open { id: cell.entity_id(), cell: cell.downgrade(), epoch: hub.epoch, instant };
        hub.open.replace(open).map(|open| open.cell)
    });
    if let Some(previous) = previous {
        let _ = previous.update(cx, |_, cx| cx.notify());
    }
    cell.update(cx, |_, cx| cx.notify());
}

fn hover(cell: Entity<TipCell>, hovered: bool, window: &mut Window, cx: &mut App) {
    let win = window.window_handle().window_id();
    cell.update(cx, |state, _| {
        state.hovered = hovered;
        if !hovered {
            state.pressed = false;
        }
    });
    if !hovered {
        close(win, cell.entity_id(), cx);
        return;
    }
    if cell.read(cx).pressed {
        return;
    }
    let warm = with_hub(win, |hub| {
        hub.open.as_ref().is_some_and(|open| open.cell.upgrade().is_some())
            || hub.closed_at.is_some_and(|at| at.elapsed() < HANDOFF)
    });
    if warm {
        open_now(win, &cell, true, cx);
        return;
    }
    let id = cell.entity_id();
    let weak = cell.downgrade();
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(DELAY).await;
        let _ = cx.update(|_, cx| {
            let current = with_hub(win, |hub| hub.pending.as_ref().is_some_and(|(pending, _)| *pending == id));
            if let Some(cell) = weak.upgrade().filter(|cell| current && cell.read(cx).hovered) {
                open_now(win, &cell, false, cx);
            }
        });
    });
    with_hub(win, |hub| hub.pending = Some((id, task)));
}

/// Closes the tooltip of `id` (or any open one with `None`) and starts the hand-off window.
fn close_where(win: WindowId, id: Option<EntityId>, cx: &mut App) {
    let closed = with_hub(win, |hub| {
        if hub.pending.as_ref().is_some_and(|(pending, _)| id.is_none_or(|id| *pending == id)) {
            hub.pending = None;
        }
        let open = hub.open.take_if(|open| id.is_none_or(|id| open.id == id))?;
        hub.closed_at = Some(Instant::now());
        Some(open.cell)
    });
    if let Some(cell) = closed {
        let _ = cell.update(cx, |_, cx| cx.notify());
    }
}

fn close(win: WindowId, id: EntityId, cx: &mut App) {
    close_where(win, Some(id), cx);
}

fn bubble(label: SharedString, (ink, paper): (Hsla, Hsla), epoch: u64, instant: bool, reduce: bool) -> impl IntoElement {
    // GPUI has no element scale, so the surface grows from a 1.5% inset to its edges while the text fades in.
    let surface = div().absolute().inset_0().rounded(px(8.)).bg(ink);
    let text = div()
        .relative()
        .px(px(9.))
        .py(px(5.))
        .max_w(px(320.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(paper)
        .whitespace_nowrap()
        .child(label);
    let body = div().relative();
    if instant {
        return body.child(surface).child(text).into_any_element();
    }
    let ease = gpui_component::animation::cubic_bezier(0.23, 1., 0.32, 1.);
    let animation = Animation::new(ENTER).with_easing(move |t| ease(t));
    let inset = if reduce { 0. } else { 0.015 };
    body.child(surface.with_animation(("tip-surface", epoch), animation.clone(), move |el, t| {
        let edge = relative(inset * (1. - t));
        el.top(edge).bottom(edge).left(edge).right(edge).opacity(t)
    }))
    .child(text.with_animation(("tip-text", epoch), animation, |el, t| el.opacity(t)))
    .into_any_element()
}

/// Wraps an icon-only control with the shared tooltip. The control keeps its own accessible name;
/// pass the same `tr()` string as `label`.
pub(crate) fn tip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Palette,
    control: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    tip_colored(id, label, (p.ink, p.bg), control, window, cx)
}

/// `tip` for places that only know the kit theme, such as card header buttons.
#[derive(IntoElement)]
pub(crate) struct Tip {
    id: ElementId,
    label: SharedString,
    control: gpui::AnyElement,
}

impl Tip {
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self { id: id.into(), label: label.into(), control: control.into_any_element() }
    }
}

impl gpui::RenderOnce for Tip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_component::ActiveTheme as _;
        let colors = (cx.theme().foreground, cx.theme().background);
        tip_colored(self.id, self.label, colors, self.control, window, cx)
    }
}

fn tip_colored(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    colors: (Hsla, Hsla),
    control: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let id = id.into();
    let label = label.into();
    let cell = window.use_keyed_state(SharedString::from(format!("tip:{id}")), cx, |_, _| TipCell::default());
    let win = window.window_handle().window_id();
    let shown = with_hub(win, |hub| {
        hub.open.as_ref().filter(|open| open.id == cell.entity_id()).map(|open| (open.epoch, open.instant))
    });
    let bounds = cell.read(cx).bounds.clone();
    let measure = bounds.clone();
    let reduce = cx.reduce_motion();
    let (on_hover, on_press, on_scroll) = (cell.clone(), cell.clone(), cell.entity_id());
    div()
        .id(id)
        .relative()
        .flex_none()
        .child(control)
        .child(canvas(move |b, _, _| measure.set(b), |_, _, _, _| {}).absolute().inset_0())
        .on_hover(move |hovered, window, cx| hover(on_hover.clone(), *hovered, window, cx))
        .capture_any_mouse_down(move |_, window, cx| {
            on_press.update(cx, |state, _| state.pressed = true);
            // After the press reaches the control, so the repaint never lands between its down and up.
            let id = on_press.entity_id();
            window.defer(cx, move |_, cx| close(win, id, cx));
        })
        .on_scroll(move |_, _, cx| close(win, on_scroll, cx))
        .when_some(shown, |el, (epoch, instant)| {
            let escape = canvas(|_, _, _| {}, move |_, _, window, _| {
                window.on_key_event(move |event: &KeyDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.keystroke.key == "escape" {
                        close_where(win, None, cx);
                    }
                });
            });
            el.child(
                deferred(
                    anchored()
                        .attach(bounds.get(), Anchor::TopCenter)
                        .anchor(Anchor::BottomCenter)
                        .offset(point(px(0.), px(-6.)))
                        .child(bubble(label, colors, epoch, instant, reduce))
                        .child(escape),
                )
                .with_priority(LAYER),
            )
        })
}
