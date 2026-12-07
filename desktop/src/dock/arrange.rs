use super::{DockLayout, basename, chrome_icon, path_icon};
use crate::{
    i18n::{tr, trf},
    protocol::{DockState, SessionSummary},
    shell::Desktop,
    theme::TypeRole,
};
use gpui::{
    AnyElement, AppContext, Bounds, Context, ElementId, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, point, prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use std::{cell::{Cell, RefCell}, collections::HashMap, rc::Rc, time::Instant};

#[derive(Default)]
pub(super) struct Arrange {
    sidebar_trigger: Rc<Cell<Option<Bounds<Pixels>>>>,
    sidebar_focus: Option<FocusHandle>,
    pub(super) open: Option<ArrangeMenu>,
}

pub(super) struct ArrangeMenu {
    anchor: Point<Pixels>,
    trigger: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    restore: Option<FocusHandle>,
    focus: FocusHandle,
    rows: HashMap<String, FocusHandle>,
    scroll: ScrollHandle,
    reorder: ReorderPreview,
}

#[derive(Clone, Default)]
pub(super) struct ReorderPreview(Rc<RefCell<ReorderState>>);

#[derive(Default)]
struct ReorderState {
    bounds: Bounds<Pixels>,
    rows: HashMap<String, (bool, Bounds<Pixels>)>,
    source: Option<String>,
    insertion: Option<(Pixels, Pixels, Pixels)>,
    shifts: HashMap<String, (Pixels, Pixels, Instant)>,
}

impl ReorderState {
    fn target(&self, source: &str, at: Point<Pixels>) -> Option<(&str, Bounds<Pixels>, bool)> {
        let (group, _) = self.rows.get(source)?;
        if !self.bounds.contains(&at) {
            return None;
        }
        self.rows.iter()
            .find(|(id, (candidate, bounds))| id.as_str() != source && candidate == group && bounds.contains(&at))
            .map(|(id, (_, bounds))| (id.as_str(), *bounds, at.y >= bounds.center().y))
    }
}

#[derive(Clone)]
pub(super) struct ReorderDrag {
    pub id: String,
    title: SharedString,
    pub(super) preview: ReorderPreview,
    palette: crate::theme::Palette,
}

impl ReorderPreview {
    pub(super) fn drag(&self, id: String, title: SharedString, palette: crate::theme::Palette) -> ReorderDrag {
        ReorderDrag { id, title, preview: self.clone(), palette }
    }

    pub(super) fn measure(&self, bounds: Bounds<Pixels>) {
        self.0.borrow_mut().bounds = bounds;
    }

    pub(super) fn row_bounds(&self, id: &str, group: bool, mut bounds: Bounds<Pixels>, offset: Pixels) {
        bounds.origin.y -= offset;
        let mut state = self.0.borrow_mut();
        if let Some(entry) = state.rows.get_mut(id) {
            *entry = (group, bounds);
        } else {
            state.rows.insert(id.to_owned(), (group, bounds));
        }
    }

    pub(super) fn target(&self, drag: &ReorderDrag, at: Point<Pixels>) -> Option<(String, bool)> {
        if !Rc::ptr_eq(&self.0, &drag.preview.0) {
            return None;
        }
        self.0.borrow().target(&drag.id, at).map(|(id, _, after)| (id.to_owned(), after))
    }

    pub(super) fn update(&self, drag: &ReorderDrag, at: Point<Pixels>) -> bool {
        if !Rc::ptr_eq(&self.0, &drag.preview.0) {
            return false;
        }
        let mut state = self.0.borrow_mut();
        let Some(&(_, source)) = state.rows.get(&drag.id) else { return false; };
        let insertion = state.target(&drag.id, at).map(|(_, target, after)| {
            let edge = if after { target.bottom() } else { target.top() };
            (source.center().y, edge, source.size.height + px(2.))
        });
        if state.source.as_ref() == Some(&drag.id) && state.insertion == insertion {
            return false;
        }
        if state.source.as_ref() != Some(&drag.id) {
            state.source = Some(drag.id.clone());
        }
        state.insertion = insertion;
        true
    }

    pub(super) fn clear_if_idle(&self, cx: &gpui::App) {
        if !cx.has_active_drag() {
            let mut state = self.0.borrow_mut();
            if state.source.take().is_some() {
                state.insertion = None;
                state.shifts.clear();
            }
        }
    }

    pub(super) fn retain_rows(&self, keep: impl Fn(&str) -> bool) {
        self.0.borrow_mut().rows.retain(|id, _| keep(id));
    }

    pub(super) fn shift(&self, id: &str, group: bool, motion: bool, window: &Window) -> Pixels {
        let mut state = self.0.borrow_mut();
        let target = state.insertion.and_then(|(source, edge, step)| {
            let (row_group, bounds) = state.rows.get(id)?;
            let row = bounds.center().y;
            (*row_group == group && state.source.as_ref()
                .and_then(|source| state.rows.get(source)).is_some_and(|(source_group, _)| source_group == row_group))
                .then_some(if source < row && row < edge { -step } else if edge < row && row < source { step } else { px(0.) })
        }).unwrap_or(px(0.));
        if !motion || target == px(0.) && !state.shifts.contains_key(id) {
            return target;
        }
        let sample = |from: Pixels, to: Pixels, start: Instant| {
            from + (to - from) * super::css_out((start.elapsed().as_secs_f32() / 0.15).min(1.))
        };
        if !state.shifts.contains_key(id) {
            state.shifts.insert(id.to_owned(), (px(0.), target, Instant::now()));
        }
        let shift = state.shifts.get_mut(id).expect("measured drag row");
        if shift.1 != target {
            *shift = (sample(shift.0, shift.1, shift.2), target, Instant::now());
        }
        if shift.2.elapsed().as_millis() < 150 {
            window.request_animation_frame();
        }
        sample(shift.0, shift.1, shift.2)
    }

    pub(super) fn is_source(&self, id: &str) -> bool {
        self.0.borrow().source.as_deref() == Some(id)
    }
}

impl Render for ReorderDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let state = self.preview.0.borrow();
        div().px(px(10.)).h(px(34.)).flex().items_center().truncate().rounded(px(8.))
            .max_w(px(360.)).bg(self.palette.soft).text_color(self.palette.ink)
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(6.), gpui::black().opacity(0.28)).blur_radius(px(9.))])
            .opacity(if state.bounds.contains(&window.mouse_position()) { 1. } else { 0.45 })
            .child(self.title.clone())
    }
}

impl Desktop {
    pub(super) fn arrange_trigger(&self, sidebar: bool, cx: &Context<Self>) -> AnyElement {
        let arrange = &self.dock_motion.arrange;
        let bounds = if sidebar {
            arrange.sidebar_trigger.clone()
        } else {
            Rc::new(Cell::new(None))
        };
        let measured = bounds.clone();
        let opened = arrange.open.is_some();
        let button = Button::new(if sidebar {
            "sidebar-arrange"
        } else {
            "arrange-tabs"
        }).cursor_pointer()
        .ghost()
            .when(opened, |button| button.bg(self.palette.soft))
        .accessibility_label(tr("Arrange sessions"))
        .tooltip(tr("Arrange sessions"))
        .when(sidebar, |button| {
            button.size(px(36.)).rounded(px(8.)).child(
                path_icon(
                    14,
                    "M4 2.5v9M1.8 4.7 4 2.5l2.2 2.2M10 11.5v-9M7.8 9.3l2.2 2.2 2.2-2.2",
                )
                .size(px(14.))
                .text_color(if opened {
                    self.palette.ink
                } else {
                    self.palette.faint
                }),
            )
        })
        .when(!sidebar, |button| {
            button
                .small()
                .icon(chrome_icon(IconName::ArrowUpDown))
                .label(tr("Arrange sessions"))
        })
        .when_some(
            arrange.sidebar_focus.as_ref().filter(|_| sidebar),
            |button, focus| button.track_focus(focus),
        )
        .on_click(
            cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                if app.close_arrange(window, cx) {
                    return;
                }
                let at = bounds.get().map_or(event.position(), |rect| {
                    point(
                        rect.right() + px(if sidebar { 14. } else { 8. }),
                        rect.top() - px(6.),
                    )
                });
                let restore = if sidebar {
                    app.dock_motion.arrange.sidebar_focus.clone()
                } else {
                    window.focused(cx)
                };
                app.open_arrange(at, Some(bounds.clone()), restore, window, cx);
            }),
        );
        div()
            .relative()
            .flex_none()
            .child(button)
            .child(
                gpui::canvas(move |rect, _, _| measured.set(Some(rect)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .into_any_element()
    }

    pub(crate) fn init_arrange_trigger(&mut self, cx: &mut Context<Self>) {
        self.dock_motion
            .arrange
            .sidebar_focus
            .get_or_insert_with(|| cx.focus_handle());
    }

    pub(crate) fn open_arrange_from_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sidebar = self.dock_layout(window.viewport_size().width) == DockLayout::Sidebar;
        let bounds = sidebar.then(|| self.dock_motion.arrange.sidebar_trigger.clone());
        let at = bounds
            .as_ref()
            .and_then(|bounds| bounds.get())
            .map_or(at, |rect| {
                point(rect.right() + px(14.), rect.top() - px(6.))
            });
        let restore = if sidebar {
            self.dock_motion.arrange.sidebar_focus.clone()
        } else {
            window.focused(cx)
        };
        self.open_arrange(at, bounds, restore, window, cx);
    }

    fn open_arrange(
        &mut self,
        anchor: Point<Pixels>,
        trigger: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
        restore: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_chrome_menu(window, cx);
        self.dismiss_composer_overlay(cx);
        let tabs = self.numbered_tabs();
        let rows: HashMap<_, _> = tabs
            .iter()
            .map(|tab| (tab.id.clone(), cx.focus_handle()))
            .collect();
        let focus = cx.focus_handle();
        // Keep the first row visible when the popover opens, even when the current session is far down.
        tabs.first()
            .and_then(|tab| rows.get(&tab.id))
            .unwrap_or(&focus)
            .focus(window, cx);
        self.dock_motion.arrange.open = Some(ArrangeMenu {
            anchor,
            trigger,
            restore,
            focus,
            rows,
            scroll: ScrollHandle::new(),
            reorder: ReorderPreview::default(),
        });
        cx.notify();
    }

    pub(crate) fn close_arrange(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.dock_motion.arrange.open.take() else {
            return false;
        };
        cx.stop_active_drag(window);
        if let Some(focus) = menu.restore {
            focus.focus(window, cx);
        }
        cx.notify();
        true
    }

    pub(crate) fn render_arrange(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.dock_motion.arrange.open.as_mut()?;
        open.rows.retain(|id, _| self.store.tab_order.contains(id));
        for id in &self.store.tab_order {
            open.rows
                .entry(id.clone())
                .or_insert_with(|| cx.focus_handle());
        }
        let menu = self.dock_motion.arrange.open.as_ref()?;
        let reorder = menu.reorder.clone();
        reorder.clear_if_idle(cx);
        reorder.retain_rows(|id| menu.rows.contains_key(id) && !self.panel_ui.pinned.iter().any(|pin| pin == id));
        let p = self.palette;
        let viewport = window.viewport_size();
        let edge = px(12.);
        let width = px(320.).min((viewport.width - edge * 2.).max(px(0.)));
        let left = menu
            .anchor
            .x
            .clamp(edge, (viewport.width - width - edge).max(edge));
        let top = menu
            .anchor
            .y
            .clamp(edge, (viewport.height - px(132.)).max(edge));
        let tabs = self.numbered_tabs();
        let popover = div()
            .id("arrange-sessions")
            .role(Role::Group)
            .aria_label(tr("Arrange sessions"))
            .track_focus(&menu.focus)
            .absolute()
            .left(left)
            .top(top)
            .w(width)
            .max_h((viewport.height - top - edge).max(px(0.)))
            .p(px(6.))
            .rounded(px(12.))
            .bg(p.surface)
            .text_color(p.ink)
            .text_size(self.text_scale.size(TypeRole::Ui))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)),
                gpui::BoxShadow::new(px(0.), px(18.), gpui::black().opacity(0.25))
                    .blur_radius(px(20.))
                    .spread_radius(px(-18.)),
            ])
            .occlude()
            .child({
                let measure = reorder.clone();
                gpui::canvas(move |bounds, _, _| measure.measure(bounds), |_, _, _, _| {}).absolute().inset_0()
            })
            .on_drag_move(cx.listener({
                let reorder = reorder.clone();
                move |_, event: &gpui::DragMoveEvent<ReorderDrag>, _, cx| {
                    if reorder.update(event.drag(cx), event.event.position) {
                        cx.notify();
                    }
                }
            }))
            .on_drop(cx.listener(move |app, drag: &ReorderDrag, window, cx| {
                if let Some((id, after)) = reorder.target(drag, window.mouse_position()) {
                    app.place_tab(&drag.id, &id, Some(after));
                    cx.notify();
                }
            }))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(
                cx.listener(|app, event: &gpui::MouseDownEvent, window, cx| {
                    let on_trigger = app
                        .dock_motion
                        .arrange
                        .open
                        .as_ref()
                        .and_then(|menu| menu.trigger.as_ref())
                        .and_then(|bounds| bounds.get())
                        .is_some_and(|bounds| bounds.contains(&event.position));
                    if !on_trigger {
                        app.close_arrange(window, cx);
                    }
                }),
            )
            .child(
                div()
                    .id("arrange-scroll")
                    .flex()
                    .flex_col()
                    .max_h((viewport.height - top - edge - px(12.)).max(px(0.)))
                    .overflow_y_scroll()
                    .track_scroll(&menu.scroll)
                    .child(
                        div()
                            .px(px(10.))
                            .pt(px(8.))
                            .pb(px(4.))
                            .text_size(self.text_scale.size(TypeRole::Caption))
                            .line_height(px(18.))
                            .text_color(p.faint)
                            .child(tr("Session order")),
                    )
                    .children(
                        tabs.iter()
                            .enumerate()
                            .map(|(index, tab)| self.arrange_row(tab, index, menu, window, cx)),
                    )
                    .when(tabs.is_empty(), |pop| {
                        pop.child(
                            div()
                                .p(px(10.))
                                .text_color(p.muted)
                                .child(tr("No open sessions.")),
                        )
                    })
                    .child(
                        div()
                            .mt(px(6.))
                            .pt(px(8.))
                            .pb(px(4.))
                            .px(px(10.))
                            .border_t_1()
                            .border_color(p.line)
                            .text_size(self.text_scale.size(TypeRole::Meta))
                            .line_height(self.text_scale.size(TypeRole::Meta) * 1.5)
                            .text_color(p.faint)
                            .child(trf("{key}+1–9 switches to that session", &[("key", &"Alt")])),
                    ),
            );
        Some(gpui::deferred(popover).with_priority(2).into_any_element())
    }

    fn arrange_row(
        &self,
        tab: &SessionSummary,
        index: usize,
        menu: &ArrangeMenu,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let current = self.is_selected(&tab.id);
        let pinned = self.panel_ui.pinned.contains(&tab.id);
        let movable = self.stress.is_none() && !pinned;
        let busy = tab.background || matches!(tab.state, DockState::Working | DockState::Waiting);
        let id = tab.id.clone();
        let key_id = id.clone();
        let reorder = menu.reorder.clone();
        let motion = !self.lite_mode() && !cx.reduce_motion() && window.is_visible();
        let shift = reorder.shift(&id, false, motion, window);
        let held = reorder.is_source(&id);
        let tooltip = if pinned {
            trf("{name} · Pinned, stays on top", &[("name", &tab.name)])
        } else {
            tab.name.clone()
        };
        div()
            .id((
                ElementId::from("arrange-session"),
                gpui::SharedString::from(id.clone()),
            ))
            .role(Role::Button)
            .aria_label(tab.name.clone())
            .tab_stop(true)
            .when_some(menu.rows.get(&id), |row, focus| row.track_focus(focus))
            .group("arrange-row")
            .relative()
            .top(shift)
            .when(held, |row| row.opacity(0.))
            .flex()
            .items_center()
            .h(px(34.))
            .flex_none()
            .when(index > 0, |row| row.mt(px(2.)))
            .gap(px(8.))
            .pl(px(4.))
            .pr(px(10.))
            .rounded(px(8.))
            .when(current, |row| {
                row.bg(p.appearance.color("--track").unwrap_or(p.soft))
            })
            .when(!current, |row| row.hover(|style| style.bg(p.soft)))
            .focus_visible(|style| style.border_2().border_color(p.accent))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .child(
                div()
                    .relative()
                    .w(px(18.))
                    .h(px(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(p.faint)
                    .when(index < 9, |slot| {
                        slot.child(
                            div()
                                .id("arrange-number")
                                .when(movable, |number| {
                                    number.group_hover("arrange-row", |s| s.invisible())
                                })
                                .child((index + 1).to_string()),
                        )
                    })
                    .when(movable, |slot| {
                        slot.child(
                            div()
                                .id("arrange-grip")
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover("arrange-row", |s| s.visible())
                                .child(
                                    path_icon(12, "M4 3h.2M8 3h.2M4 6h.2M8 6h.2M4 9h.2M8 9h.2")
                                        .size(px(13.)),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .size(px(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if busy {
                        chrome_icon(IconName::Bot)
                            .size(px(14.))
                            .text_color(self.session_color(tab))
                            .into_any_element()
                    } else {
                        self.status_dot(tab).into_any_element()
                    })
                    .when(tab.needs_you || tab.state == DockState::Waiting, |tile| {
                        tile.child(
                            div()
                                .absolute()
                                .top(px(-2.))
                                .right(px(-2.))
                                .size(px(7.))
                                .rounded_full()
                                .bg(p.appearance.color("--coral").unwrap_or(p.amber)),
                        )
                    })
                    .when(!tab.needs_you && tab.state == DockState::Done, |tile| {
                        tile.child(
                            div()
                                .absolute()
                                .bottom(px(-3.))
                                .right(px(-3.))
                                .size(px(12.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(p.appearance.color("--green").unwrap_or(p.ink))
                                .text_color(p.surface)
                                .text_size(px(9.))
                                .child("✓"),
                        )
                    }),
            )
            .child(div().min_w_0().flex_1().truncate().child(tab.name.clone()))
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.38))
                    .truncate()
                    .text_color(p.faint)
                    .text_size(self.text_scale.size(TypeRole::Meta))
                    .child(basename(&tab.cwd).to_owned()),
            )
            .when(pinned, |row| {
                row.child(chrome_icon(IconName::Pin).size(px(12.)).text_color(p.muted))
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                app.close_arrange(window, cx);
                if !app.is_selected(&id) {
                    app.select(id.clone(), window, cx);
                }
            }))
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, window, cx| {
                let direction = match event.keystroke.key.as_str() {
                    "up" => -1,
                    "down" => 1,
                    _ => return,
                };
                let tabs = app.numbered_tabs();
                let Some(index) = tabs.iter().position(|tab| tab.id == key_id) else {
                    return;
                };
                let next = index as isize + direction;
                if event.keystroke.modifiers.alt {
                    let scroll = app
                        .dock_motion
                        .arrange
                        .open
                        .as_ref()
                        .map(|menu| menu.scroll.clone());
                    if app.stress.is_none()
                        && let Some(to) = tabs.get(next as usize)
                    {
                        let to = to.id.clone();
                        if app.place_tab(&key_id, &to, Some(direction > 0)) {
                            if let Some(scroll) = scroll {
                                scroll.scroll_to_item(next as usize + 1);
                            }
                            cx.notify();
                        }
                    }
                } else if let Some(menu) = &app.dock_motion.arrange.open {
                    let next = next.rem_euclid(tabs.len() as isize) as usize;
                    if let Some(focus) = menu.rows.get(&tabs[next].id) {
                        focus.focus(window, cx);
                        menu.scroll.scroll_to_item(next + 1);
                        window.refresh();
                    }
                }
                cx.stop_propagation();
            }))
            .when(movable, |row| {
                let id = tab.id.clone();
                let drag = reorder.drag(id.clone(), tab.name.clone().into(), p);
                row.cursor_grab()
                    .child(gpui::canvas(move |bounds, _, _| reorder.row_bounds(&id, false, bounds, shift),
                        |_, _, _, _| {}).absolute().inset_0())
                    .on_drag(drag, |drag, _, window, cx| {
                        drag.preview.update(drag, window.mouse_position());
                        cx.new(|_| drag.clone())
                    })
            })
    }
}
