use super::{ChromeMenu, DockItem, basename, chrome_icon, folder_path};
use crate::{
    protocol::{ClientMessage, DockState, PastSession, SearchHit, SessionKind, SessionSummary},
    shell::Desktop,
    theme::TypeRole,
};
use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, ElementId, Entity, Focusable, Hsla,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, RenderOnce, Role,
    StatefulInteractiveElement, Styled, Window, div, point,
    prelude::FluentBuilder, px, rgb,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::{CodePointMapData, props::{GeneralCategory, GeneralCategoryGroup}};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};

const COLORS: [(&str, u32); 6] = [
    ("Blue", 0x5d7fae),
    ("Violet", 0x8a75c0),
    ("Rose", 0xb0709f),
    ("Teal", 0x4f9aa8),
    ("Slate", 0x7c8496),
    ("Indigo", 0x6a6fd0),
];

const SIDEBAR_DEFAULT: f32 = 300.;
const SIDEBAR_MIN: f32 = 240.;
const SIDEBAR_MAX: f32 = 480.;
const SIDEBAR_INSET: f32 = 6.;
const RAIL_EDGE: f32 = 52.;
const DRAG_SLOP: f32 = 3.;

pub(crate) struct SidebarDragPreview {
    pub(crate) layout: DockLayout,
    pub(crate) width: Pixels,
    pub(crate) x: Pixels,
    pub(crate) opacity: f32,
    pub(crate) rail_opacity: f32,
}

struct SidebarDrag {
    from: DockLayout,
    pointer_start: f32,
    edge_start: f32,
    edge: f32,
    moved: bool,
    samples: VecDeque<(Instant, f32)>,
}

impl SidebarDrag {
    fn floor(&self, saved_width: f32) -> f32 {
        if self.from == DockLayout::Rail { saved_width } else { SIDEBAR_MIN }
    }

    fn track(&mut self, pointer: f32, max_width: f32, now: Instant) -> bool {
        let delta = pointer - self.pointer_start;
        if !self.moved && delta.abs() < DRAG_SLOP {
            return false;
        }
        let edge = (self.edge_start + delta).round().clamp(RAIL_EDGE, max_width + SIDEBAR_INSET);
        self.samples.push_back((now, self.edge_start + delta));
        while self.samples.len() > 2 && now.duration_since(self.samples[0].0).as_millis() > 80 {
            self.samples.pop_front();
        }
        let changed = !self.moved || self.edge != edge;
        self.edge = edge;
        self.moved = true;
        changed
    }

    fn settles_open(&self, floor: f32, now: Instant) -> bool {
        let (first, x0) = self.samples[0];
        let (last, x1) = self.samples[self.samples.len() - 1];
        let seconds = last.duration_since(first).as_secs_f32();
        let still = (1. - now.duration_since(last).as_secs_f32() / 0.1).max(0.);
        let velocity = if seconds > 0. { ((x1 - x0) / seconds * still).clamp(-3000., 3000.) } else { 0. };
        let projected = x1 + velocity * 0.2;
        projected >= (RAIL_EDGE + floor + SIDEBAR_INSET) / 2.
    }
}

struct SidebarResizeState {
    drag: Rc<RefCell<Option<SidebarDrag>>>,
    _escape: gpui::Subscription,
    _activation: gpui::Subscription,
}

#[derive(IntoElement)]
struct RecentMenuTrigger<A, M>
where
    A: Fn(gpui::Bounds<Pixels>, &App) -> Option<Point<Pixels>> + 'static,
    M: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
{
    id: ElementId,
    button: Button,
    anchor: A,
    menu: M,
}

impl<A, M> RenderOnce for RecentMenuTrigger<A, M>
where
    A: Fn(gpui::Bounds<Pixels>, &App) -> Option<Point<Pixels>> + 'static,
    M: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            (cx.focus_handle(), None::<(Point<Pixels>, Entity<PopupMenu>)>)
        });
        let (focus, menu) = state.read(cx).clone();
        let bounds = Rc::new(Cell::new(None));
        let measure = bounds.clone();
        let open = move |window: &mut Window, cx: &mut App| {
            let Some(anchor) = bounds.get().and_then(|bounds| (self.anchor)(bounds, cx)) else {
                return;
            };
            let focus = state.read(cx).0.clone();
            let menu = PopupMenu::build(window, cx, |menu, window, cx| {
                (self.menu)(menu.action_context(focus), window, cx)
            });
            let weak = state.downgrade();
            window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                let _ = weak.update(cx, |state, _| state.1 = None);
                window.refresh();
            }).detach();
            menu.focus_handle(cx).focus(window, cx);
            state.update(cx, |state, _| state.1 = Some((anchor, menu)));
            window.refresh();
        };
        let open = Rc::new(open);
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .justify_center()
            .w_full()
            .child(self.button.track_focus(&focus))
            .child(gpui::canvas(move |bounds, _, _| measure.set(Some(bounds)), |_, _, _, _| {})
                .absolute().inset_0())
            .on_mouse_up(gpui::MouseButton::Right, {
                let open = open.clone();
                move |_, window, cx| {
                    cx.stop_propagation();
                    open(window, cx);
                }
            })
            .capture_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if key.key == "menu" || key.key == "f10" && key.modifiers.shift {
                    cx.stop_propagation();
                    open(window, cx);
                }
            })
            .children(menu.map(|(anchor, menu)| {
                gpui::deferred(
                    gpui::anchored()
                        .position(anchor)
                        .snap_to_window_with_margin(px(12.))
                        .child(menu),
                ).with_priority(2)
            }))
    }
}

fn reply_tail(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let line = line.trim_start();
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let line = if digits > 0 && line[digits..].starts_with('.') {
            &line[digits + 1..]
        } else {
            line.trim_start_matches(['#', '>', '*', '-', '•'])
        };
        let line = line.replace("**", "").replace("__", "").replace('`', "");
        let trimmed = line.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn fold_session_search(text: &str) -> String {
    let categories = CodePointMapData::<GeneralCategory>::new();
    DecomposingNormalizerBorrowed::new_nfd()
        .normalize(text)
        .chars()
        .filter(|&ch| !GeneralCategoryGroup::Mark.contains(categories.get(ch)))
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DockLayout {
    #[default]
    Top,
    Rail,
    Sidebar,
}

impl DockLayout {
    pub(crate) fn folder_focus(self, app: &Desktop) -> &gpui::FocusHandle {
        &app.dock_folder_focus[match self {
            Self::Top => 0,
            Self::Rail => 1,
            Self::Sidebar => 2,
        }]
    }

    pub(crate) fn width(self) -> Pixels {
        px(match self {
            Self::Top => 0.,
            Self::Rail => RAIL_EDGE,
            Self::Sidebar => SIDEBAR_DEFAULT,
        })
    }
}

struct SideControls<'a> {
    toggle: Button,
    all: Button,
    new: Button,
    folder: AnyElement,
    rail_fit: usize,
    rail_tabs: Vec<&'a SessionSummary>,
}

impl Desktop {
    pub(crate) fn sidebar_geometry(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (DockLayout, Pixels, Option<SidebarDragPreview>, Option<AnyElement>) {
        let viewport = f32::from(window.viewport_size().width);
        let layout = self.dock_layout(px(viewport));
        let share = (viewport * 0.4).round();
        let available = if viewport >= 1024. {
            share
        } else {
            viewport - 360. - crate::theme::GAP - 14. - 68.
        };
        let max_width = share.min(available).clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        let saved_width = self.panel_ui.preferences.sidebar_width.map_or(SIDEBAR_DEFAULT, f32::from);
        let saved_width = saved_width.clamp(SIDEBAR_MIN, max_width);
        if layout == DockLayout::Top {
            return (layout, px(saved_width), None, None);
        }

        let state = window.use_keyed_state("sidebar-resize", cx, |window, cx| {
            let drag = Rc::new(RefCell::new(None));
            let cancel = drag.clone();
            let id = window.window_handle().window_id();
            let escape = cx.intercept_keystrokes(move |event, window, cx| {
                if event.keystroke.key == "escape"
                    && window.window_handle().window_id() == id
                    && cancel.borrow_mut().take().is_some()
                {
                    cx.stop_propagation();
                    window.refresh();
                }
            });
            let cancel = drag.clone();
            let activation = cx.observe_window_activation(window, move |_, window, _| {
                if !window.is_window_active() && cancel.borrow_mut().take().is_some() {
                    window.refresh();
                }
            });
            SidebarResizeState { drag, _escape: escape, _activation: activation }
        });
        let drag = state.read(cx).drag.clone();
        let (width, edge, held, preview) = {
            let current = drag.borrow();
            let held = current.is_some();
            match current.as_ref().filter(|drag| drag.moved) {
                Some(drag) => {
                    let width = (drag.edge - SIDEBAR_INSET).clamp(drag.floor(saved_width), max_width);
                    let travel = drag.edge - RAIL_EDGE;
                    let opacity = ((travel - 10.) / 37.).clamp(0., 1.);
                    let preview = SidebarDragPreview {
                        layout: if opacity > 0. { DockLayout::Sidebar } else { DockLayout::Rail },
                        width: px((drag.edge - SIDEBAR_INSET).max(RAIL_EDGE)),
                        x: px(drag.edge - width),
                        opacity,
                        rail_opacity: (1. - travel / 32.).clamp(0., 1.),
                    };
                    (width, drag.edge, held, Some(preview))
                }
                None => {
                    let edge = if layout == DockLayout::Rail { RAIL_EDGE } else { saved_width + SIDEBAR_INSET };
                    (saved_width, edge, held, None)
                }
            }
        };

        let capture = drag.clone();
        let press = drag.clone();
        let release = drag.clone();
        let palette = self.palette;
        let move_pointer = cx.listener(move |_, event: &gpui::MouseMoveEvent, _, cx| {
            let mut drag = drag.borrow_mut();
            let Some(active) = drag.as_mut() else { return };
            cx.stop_propagation();
            if event.pressed_button != Some(gpui::MouseButton::Left) {
                *drag = None;
                cx.notify();
            } else if active.track(f32::from(event.position.x), max_width, Instant::now()) {
                cx.notify();
            }
        });
        let release_pointer = cx.listener(move |app, _: &gpui::MouseUpEvent, _, cx| {
            let Some(drag) = release.borrow_mut().take() else { return };
            cx.stop_propagation();
            if drag.moved {
                let floor = drag.floor(saved_width);
                if drag.settles_open(floor, Instant::now()) {
                    let width = (drag.edge - SIDEBAR_INSET).clamp(floor, max_width);
                    if drag.from == DockLayout::Rail || width != saved_width {
                        app.panel_ui.preferences.sidebar_width = Some(width as u16);
                        app.set_dock_layout(DockLayout::Sidebar, cx);
                        return;
                    }
                } else if drag.from == DockLayout::Sidebar {
                    app.set_dock_layout(DockLayout::Rail, cx);
                    return;
                }
            }
            cx.notify();
        });
        let grip = div()
            .id("sidebar-resize-grip")
            .w(px(3.))
            .h(px(32.))
            .rounded(px(2.))
            .when(held, |grip| grip.bg(palette.faint))
            .when(!held, |grip| grip.group_hover("sidebar-resize-edge", |grip| grip.bg(palette.line2)));
        let handle = div()
            .id("sidebar-resize-handle")
            .role(Role::Splitter)
            .aria_label("Resize session sidebar")
            .group("sidebar-resize-edge")
            .absolute()
            .left(px(edge - 4.))
            .top(px(16.))
            .bottom(px(crate::theme::GAP + 10.))
            .w(px(12.))
            .pl(px(5.))
            .flex()
            .items_center()
            .occlude()
            .cursor_col_resize()
            .child(grip)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |_, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let now = Instant::now();
                let pointer = f32::from(event.position.x);
                *press.borrow_mut() = Some(SidebarDrag {
                    from: layout,
                    pointer_start: pointer,
                    edge_start: edge,
                    edge,
                    moved: false,
                    samples: VecDeque::from([(now, edge)]),
                });
                cx.notify();
            }))
            .child(gpui::canvas(|_, _, _| (), move |_, _, window, _| {
                if held {
                    window.set_window_cursor_style(gpui::CursorStyle::ResizeColumn);
                }
                let moving = capture.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture && moving.borrow().is_some() {
                        move_pointer(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture
                        && event.button == gpui::MouseButton::Left
                        && capture.borrow().is_some()
                    {
                        release_pointer(event, window, cx);
                    }
                });
            }).absolute().inset_0())
            .into_any_element();
        (layout, px(width), preview, Some(handle))
    }

    pub(crate) fn dock_layout(&self, width: Pixels) -> DockLayout {
        if width < px(720.)
            || self
                .store
                .selected()
                .is_some_and(|s| s.kind == Some(SessionKind::Commander))
        {
            DockLayout::Top
        } else {
            self.panel_ui.preferences.dock_layout
        }
    }

    fn set_dock_layout(&mut self, layout: DockLayout, cx: &mut Context<Self>) {
        self.panel_ui.preferences.dock_layout = layout;
        if layout != DockLayout::Top {
            self.panel_ui.preferences.dock_side_large = layout == DockLayout::Sidebar;
        }
        self.dock_open = false;
        self.save_native_preferences();
        cx.notify();
    }

    pub(super) fn dock_mode_button(&self, side: bool, cx: &Context<Self>) -> Button {
        let label = if side {
            "Tabs on top"
        } else {
            "Show tabs in a sidebar"
        };
        Button::new("dock-mode").cursor_pointer()
            .small()
            .ghost()
            .tooltip(label)
            .text_color(self.palette.muted)
            .accessibility_label(label)
            .child(super::path_icon(14, if side {
                "M3.5 2.5h7a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2zM1.5 5.5h11"
            } else {
                "M3.5 2.5h7a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2zM5.4 2.5v9"
            }).size(px(14.)))
            .on_click(cx.listener(move |app, _, _, cx| {
                let layout = if side {
                    DockLayout::Top
                } else if app.panel_ui.preferences.dock_side_large {
                    DockLayout::Sidebar
                } else {
                    DockLayout::Rail
                };
                app.set_dock_layout(layout, cx);
            }))
    }

    pub(crate) fn folder_color(&self, path: &str) -> Option<Hsla> {
        let index = *self.panel_ui.preferences.folder_colors.get(path)?;
        COLORS.get(index).map(|(_, color)| rgb(*color).into())
    }

    pub(crate) fn session_color(&self, session: &SessionSummary) -> Hsla {
        self.panel_ui
            .preferences
            .session_colors
            .get(&session.id)
            .and_then(|&index| COLORS.get(index))
            .map(|(_, color)| rgb(*color).into())
            .or_else(|| self.folder_color(folder_path(session)))
            .unwrap_or_else(|| {
                let index = self
                    .store
                    .roster
                    .iter()
                    .position(|entry| entry.id == session.id)
                    .unwrap_or(0);
                rgb(COLORS[index % COLORS.len()].1).into()
            })
    }

    pub(crate) fn folder_color_menu(
        path: String,
        desktop: gpui::WeakEntity<Self>,
    ) -> impl Fn(PopupMenu, &mut gpui::Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        move |menu, _, cx| {
            let active = desktop.upgrade().and_then(|app| {
                app.read(cx)
                    .panel_ui
                    .preferences
                    .folder_colors
                    .get(&path)
                    .copied()
            });
            Self::color_menu(menu, "Folder color", active, |color| {
                let desktop = desktop.clone();
                let path = path.clone();
                move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                    let _ = desktop.update(cx, |app, cx| {
                        if let Some(color) = color {
                            app.panel_ui
                                .preferences
                                .folder_colors
                                .insert(path.clone(), color);
                        } else {
                            app.panel_ui.preferences.folder_colors.remove(&path);
                        }
                        app.save_native_preferences();
                        cx.notify();
                    });
                }
            })
        }
    }

    fn color_menu<F>(
        mut menu: PopupMenu,
        title: &'static str,
        active: Option<usize>,
        callback: impl Fn(Option<usize>) -> F,
    ) -> PopupMenu
    where
        F: Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    {
        menu = menu.label(title).item(
            PopupMenuItem::new("Automatic")
                .checked(active.is_none())
                .on_click(callback(None)),
        );
        for (index, (name, color)) in COLORS.into_iter().enumerate() {
            menu = menu.item(
                PopupMenuItem::new(name)
                    .icon(chrome_icon(IconName::Circle).text_color(rgb(color)))
                    .checked(active == Some(index))
                    .on_click(callback(Some(index))),
            );
        }
        menu
    }

    pub(super) fn robot_swatches(&self, id: &str, cx: &Context<Self>) -> gpui::Div {
        let forced = self.panel_ui.preferences.session_colors.get(id).copied();
        let current = self
            .store
            .roster
            .iter()
            .find(|session| session.id == id)
            .map(|session| self.session_color(session));
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(4.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child("Colour"),
            )
            .children(
                COLORS
                    .into_iter()
                    .enumerate()
                    .map(|(index, (name, color))| {
                        let id = id.to_owned();
                        let base: Hsla = rgb(color).into();
                        let selected =
                            forced.map_or(current == Some(base), |active| active == index);
                        let shade: Hsla = rgb(0x1e1d1a).into();
                        Button::new(name).cursor_pointer()
                            .ghost()
                            .size(px(20.))
                            .rounded(px(6.))
                            .bg(shade.blend(base.opacity(0.62)))
                            .tooltip(name)
                            .accessibility_label(name)
                            // A 2 px ring with a 2 px gap, as the web's selected swatch.
                            .when(selected, |button| button.shadow(vec![
                                gpui::BoxShadow::new(px(0.), px(0.), p.ink).spread_radius(px(4.)),
                                gpui::BoxShadow::new(px(0.), px(0.), p.surface).spread_radius(px(2.)),
                            ]))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.panel_ui
                                    .preferences
                                    .session_colors
                                    .insert(id.clone(), index);
                                app.save_native_preferences();
                                if !app.dismiss_folder_color(cx) {
                                    app.close_chrome_menu(window, cx);
                                }
                            }))
                    }),
            )
    }

    pub(crate) fn init_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.sidebar_search.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search sessions").clean_on_escape());
            cx.subscribe_in(&input, window, |app, input, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value().trim().to_owned();
                        if query != app.dock_motion.sidebar_query {
                            app.dock_motion.sidebar_query.clone_from(&query);
                            app.dock_motion.sidebar_hits = None;
                            app.dock_motion.sidebar_indexing = false;
                            app.schedule_sidebar_search(query, Duration::from_millis(180), cx);
                        }
                        app.sidebar_scroll.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let query = input.read(cx).value().trim().to_owned();
                        if !query.is_empty() {
                            let (open, closed) = app.sidebar_matches(&query);
                            if let Some(id) = open.first().map(|session| &session.id)
                                .or_else(|| closed.first().map(|session| &session.id))
                                .or_else(|| app.sidebar_conversation_matches(&query).next().map(|hit| &hit.id))
                            {
                                app.open_session(id.clone(), window, cx);
                            }
                        }
                    }
                    _ => {}
                }
            }).detach();
            self.dock_motion.sidebar_search = Some(input);
        }
    }

    pub(super) fn schedule_sidebar_search(&mut self, query: String, delay: Duration, cx: &mut Context<Self>) {
        self.dock_motion.sidebar_search_task = (query.chars().count() >= 2).then(|| {
            let timer = cx.background_executor().timer(delay);
            cx.spawn(async move |app, cx| {
                timer.await;
                let _ = app.update(cx, |app, cx| {
                    if app.store.connected() && app.dock_motion.sidebar_query == query {
                        app.request(ClientMessage::Search { query, cwd: None });
                        cx.notify();
                    }
                });
            })
        });
    }

    fn sidebar_conversation_matches<'a>(&'a self, query: &str) -> impl Iterator<Item = &'a SearchHit> {
        self.dock_motion.sidebar_hits.as_deref()
            .filter(|_| self.dock_motion.sidebar_query == query)
            .unwrap_or_default().iter().filter(|hit| !hit.archived)
    }

    fn sidebar_matches(&self, query: &str) -> (Vec<&SessionSummary>, Vec<&crate::protocol::PastSession>) {
        let query = fold_session_search(query);
        let matches = |name: &str, branch: Option<&str>, cwd: &str, parent: &str| {
            let text = fold_session_search(&format!("{name} {} {} {}", branch.unwrap_or(""), basename(cwd), basename(parent)));
            query.split_whitespace().all(|word| text.contains(word))
        };
        let open = self.store.roster.iter().filter(|session| {
            session.kind != Some(SessionKind::Commander)
                && matches(&session.name, session.branch.as_deref(), &session.cwd, self.picker_folder(session))
        }).collect();
        let closed = self.store.past.iter().filter(|session| {
            !session.archived
                && !self.store.roster.iter().any(|live| live.id == session.id)
                && matches(&session.name, session.branch.as_deref(), &session.cwd, "")
        }).take(30).collect();
        (open, closed)
    }

    /// The side dock's buttons; parts of the sidebar rebuild them on their own.
    fn side_dock_controls(&self, layout: DockLayout, height: Pixels, cx: &Context<Self>) -> SideControls<'_> {
        let p = self.palette;
        let large = layout == DockLayout::Sidebar;
        let active_folder = self.store.selected().map(folder_path);
        let folder_label = active_folder.map_or("Folders", basename);
        let toggle_label = if large {
            "Collapse sidebar"
        } else {
            "Expand sidebar"
        };
        let toggle = Button::new("dock-side-size").cursor_pointer()
            .ghost()
            .small()
            .child(super::path_icon(12, if large { "M7 3l-3 3 3 3" } else { "M5 3l3 3-3 3" })
                .size(px(12.)).text_color(if large { p.faint } else { p.muted }))
            .accessibility_label(toggle_label)
            .tooltip(toggle_label)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.set_dock_layout(
                    if large {
                        DockLayout::Rail
                    } else {
                        DockLayout::Sidebar
                    },
                    cx,
                );
            }));
        let rail_fit = ((f32::from(height) - 428.) / 38.).floor().clamp(3., 9.) as usize;
        let rail_tabs = self.fitted_tabs(rail_fit);
        let all = self.all_sessions_button(&rail_tabs, cx);
        let new = Button::new("side-new-session").cursor_pointer()
            .ghost()
            .small()
            .size(px(if large { 36. } else { 34. }))
            .rounded(px(if large { 8. } else { 17. }))
            .child(super::path_icon(12, "M6 1.5v9M1.5 6h9").size(px(12.)).text_color(p.muted))
            .tooltip("New session")
            .accessibility_label("New session")
            .disabled(!self.store.connected() || self.stress.is_some())
            .on_click(cx.listener(|app, _, window, cx| {
                if let Some(folder) = app.store.selected().map(|session| session.cwd.clone()) {
                    app.open_folder(folder);
                } else {
                    app.open_all_folders(window, cx);
                }
                cx.notify();
            }));
        let folder = Button::new("side-folders").cursor_pointer()
            .track_focus(layout.folder_focus(self))
            .ghost()
            .small()
            .justify_start()
            .tooltip(format!("{folder_label} · Folders"))
            .accessibility_label(format!("Folders, {folder_label}"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .when(!large, |chip| chip.justify_center())
                    .gap(px(9.))
                    .child(super::folder_icon().text_color(if large { p.amber } else { p.ink }))
                    .when(large, |chip| chip.child(
                            div()
                                .min_w_0()
                                .max_w(px(176.))
                                .truncate()
                                .text_size(self.text_scale.shell(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(folder_label.to_owned()),
                        )
                        .child(self.chrome_chevron(ChromeMenu::Folders, 200, 11., cx).text_color(p.faint))
                        .children(self.folder_attention_badge().map(|badge| badge.ml(px(3.))))
                        .children(self.folder_done_badge().map(|badge| badge.flex_none()))),
            )
            .when(large, |button| button.h(px(36.)).pl(px(9.)).pr(px(10.)))
            .when(!large, |button| button.w(px(32.)).h(px(27.)).justify_center().px_0())
            .when_some(
                active_folder.and_then(|folder| self.folder_color(folder)),
                |button, tint| button.text_color(tint),
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                let Some(anchor) = app.dock_motion.folder_menu_anchor(layout) else {
                    return;
                };
                app.toggle_dock_trigger(ChromeMenu::Folders, anchor,
                    layout.folder_focus(app).clone(), window, cx);
            }));
        let folder = if let Some(path) = active_folder {
            folder
                .context_menu(Self::folder_color_menu(path.to_owned(), cx.weak_entity()))
                .into_any_element()
        } else {
            folder.into_any_element()
        };
        let folder = self.dock_motion.measure_chrome_trigger(ChromeMenu::Folders, folder);
        SideControls { toggle, all, new, folder, rail_fit, rail_tabs }
    }

    pub(crate) fn render_side_dock(&self, layout: DockLayout, width: Pixels, height: Pixels, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let large = layout == DockLayout::Sidebar;
        let active_folder = self.store.selected().map(folder_path);
        let SideControls { toggle, all, new, folder, rail_fit, rail_tabs } = self.side_dock_controls(layout, height, cx);
        let side = div()
            .id(if large { "side-session-sidebar" } else { "side-session-rail" })
            .role(Role::Group)
            .aria_label(if large {
                "Session sidebar"
            } else {
                "Session rail"
            })
            .w(if large { width } else { px(56.) })
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(5.))
            .when(large, |side| {
                side
                    .relative()
                    .p(px(4.))
                    .child(
                        div().absolute().inset_0().rounded(px(12.))
                            .bg(p.surface)
                            .opacity(self.dock_flight_to(false).map_or(1., super::DockFlight::frame_opacity))
                            .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.))]),
                    )
            });
        if !large {
            let panel_edge = Rc::new(Cell::new(None));
            let measure_edge = panel_edge.clone();
            return side
                .relative()
                .items_center()
                .justify_center()
                .child(
                    div().absolute().top(px(10.)).left(px(11.)).child(
                        div()
                            .relative()
                            .rounded(px(9.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.line)
                            .child(folder)
                            .children(self.folder_done_badge().map(|badge| {
                                div().absolute().bottom(px(-3.)).right(px(-4.)).child(
                                    badge.h(px(14.)).px(px(4.)),
                                )
                            }))
                            .children(self.folder_attention_badge().map(|badge| {
                                div().absolute().top(px(-4.)).right(px(-4.)).child(badge)
                            })),
                    ),
                )
                .child(
                    div()
                        .id("rail-tabs")
                        .relative()
                        .w(px(46.))
                        .role(Role::TabList)
                        .aria_label("Open sessions")
                        .max_h(gpui::relative(0.72))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .items_center()
                        .p(px(3.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.surface)
                        .children(self.commander_control(true, cx))
                        .children(
                            rail_tabs
                                .iter()
                                .map(|session| self.rail_tile(session, panel_edge.clone(), cx)),
                        )
                        .children(self.recent_clocks(rail_fit.min(3).saturating_sub(rail_tabs.len()), cx)
                            .into_iter().map(|(clock, session)| {
                                let edge = panel_edge.clone();
                                RecentMenuTrigger {
                                    id: format!("rail-recent-menu-{}", session.id).into(),
                                    button: clock.size(px(36.)),
                                    anchor: move |bounds: gpui::Bounds<Pixels>, _: &App| {
                                        edge.get().map(|right| point(right + px(10.), bounds.top()))
                                    },
                                    menu: self.recent_session_menu(session.id.clone(), cx),
                                }
                            }))
                        .child(div().h(px(1.)).w(px(22.)).bg(p.line).my(px(4.)))
                        .child(all.size(px(36.)))
                        .child(toggle.size(px(36.)))
                        .child(self.dock_mode_button(true, cx).size(px(36.)))
                        .child(gpui::canvas(move |bounds, _, _| measure_edge.set(Some(bounds.right())),
                            |_, _, _, _| {}).absolute().inset_0()),
                )
                .child(
                    div().absolute().bottom(px(76.)).child(
                        div()
                            .rounded_full()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.line)
                            .child(new.size(px(32.))),
                    ),
                )
                .into_any_element();
        }
        let mut groups: BTreeMap<&str, Vec<&SessionSummary>> = BTreeMap::new();
        let search = self.dock_motion.sidebar_search.as_ref();
        let query = search
            .map(|search| search.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        for session in self
            .store
            .tab_order
            .iter()
            .filter_map(|id| self.store.roster.iter().find(|s| s.id == *id))
        {
            if session.kind != Some(SessionKind::Commander)
                && !(session.group.is_none() && self.panel_ui.pinned.contains(&session.id))
            {
                groups
                    .entry(self.picker_folder(session))
                    .or_default()
                    .push(session);
            }
        }
        let pinned_top: Vec<&SessionSummary> = self.panel_ui.pinned.iter()
            .filter_map(|id| self.store.roster.iter().find(|s| &s.id == id))
            .filter(|s| s.group.is_none() && s.kind != Some(SessionKind::Commander))
            .collect();
        for sessions in groups.values_mut() {
            sessions.sort_by_key(|session| {
                let busy = session.background || matches!(session.state, DockState::Working | DockState::Waiting);
                let pin = self.panel_ui.pinned.iter().position(|id| id == &session.id);
                (
                    !busy,
                    if busy { None } else { Some(pin.unwrap_or(usize::MAX)) },
                    std::cmp::Reverse(if busy || pin.is_some() { 0 } else { session.last_active }),
                )
            });
        }
        let current = active_folder
            .and_then(|path| groups.remove(path))
            .unwrap_or_default();
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_cached_key(|(_, sessions)| {
            let busy = sessions.iter().any(|session| session.background || matches!(session.state, DockState::Working | DockState::Waiting));
            (!busy, std::cmp::Reverse(sessions.iter().map(|session| session.last_active).max()))
        });
        let nested = self.nested_recent_ids();
        let open: HashSet<_> = self
            .store
            .roster
            .iter()
            .map(|session| session.id.as_str())
            .collect();
        let mut recent: Vec<_> = self
            .store
            .past
            .iter()
            .filter(|s| {
                // Like the web dock, Recent lists only the current folder's sessions.
                active_folder == Some(s.cwd.as_str())
                    && !s.archived
                    && !open.contains(s.id.as_str())
                    && !nested.contains(s.id.as_str())
            })
            .collect();
        recent.sort_by(|a, b| b.last_modified.total_cmp(&a.last_modified));
        let scroll = self.sidebar_scroll.clone();
        let list_opacity = self.dock_flight_to(false).map_or(1., super::DockFlight::list_opacity);
        let numbered = self.numbered_tabs();
        let numbered = &numbered[..numbered.len().min(9)];
        let section = |label| div().px(px(10.)).pt(px(12.)).pb(px(4.))
            .text_size(self.text_scale.size(TypeRole::Caption)).text_color(p.faint).child(label);
        // A cached frame replays the parts that measured these bounds, so keep them.
        if !self.parts.reusing() {
            self.side_dock_bounds.clear();
        }
        drop((folder, new, all, toggle));
        let fixed = |h: f32| crate::shell::part::Fit::Fill(gpui::StyleRefinement::default().flex_none().h(px(h)));
        let head = self.parts.place("side-head", fixed(42.), move |app, _, cx| app.sidebar_head(height, cx))
            .unwrap_or_else(|| self.sidebar_head(height, cx));
        let side = side.child(head)
        .children(search.map(|_| {
            self.parts.place("side-search", fixed(32.), |app, _, cx| app.sidebar_search(cx))
                .unwrap_or_else(|| self.sidebar_search(cx))
        }))
        .child(
            div()
                .relative().flex().flex_col().flex_1().min_h_0()
                .opacity(list_opacity)
                .child(div()
                .id("sidebar-sessions")
                .flex_1()
                .min_h_0()
                .ml(px(-4.))
                .pl(px(4.))
                .overflow_x_hidden()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .flex()
                .flex_col()
                .gap(px(2.))
                .when(!query.is_empty(), |list| {
                    let (open, closed) = self.sidebar_matches(&query);
                    let matched: HashSet<_> = open.iter().map(|session| session.id.as_str())
                        .chain(closed.iter().map(|session| session.id.as_str())).collect();
                    let hits: Vec<_> = self.sidebar_conversation_matches(&query)
                        .filter(|hit| !matched.contains(hit.id.as_str())).collect();
                    let empty = open.is_empty() && closed.is_empty() && hits.is_empty();
                    let status = if query.chars().count() < 2 || !self.store.connected() {
                        "No sessions match."
                    } else if self.dock_motion.sidebar_indexing {
                        "Indexing past conversations…"
                    } else if self.dock_motion.sidebar_hits.is_none() {
                        "Searching…"
                    } else {
                        "No sessions match."
                    };
                    list.child(div().id("sidebar-search-results").role(Role::Group).aria_label("Search results")
                        .when(!open.is_empty(), |list| list.child(section("Open")))
                        .children(open.into_iter().map(|session| self.live_picker_row(session, Some((numbered, true)), cx)))
                        .when(!closed.is_empty(), |list| list.child(section("Closed")))
                        .children(closed.into_iter().map(|session| self.render_recent(session, true, cx)))
                        .when(!hits.is_empty(), |list| list.child(section("In conversations")))
                        .children(hits.into_iter().map(|hit| {
                            let row = if let Some(session) = self.store.roster.iter().find(|session| session.id == hit.id) {
                                self.live_picker_row(session, Some((numbered, true)), cx)
                            } else {
                                self.render_recent(&PastSession {
                                    id: hit.id.clone(), name: hit.name.clone(), cwd: hit.cwd.clone(),
                                    branch: hit.branch.clone(), last_modified: hit.last_modified,
                                    archived: hit.archived, provider: hit.provider.clone(),
                                }, true, cx)
                            };
                            div().flex().flex_col().child(row).child(
                                div().ml(px(38.)).mr(px(8.)).pb(px(4.)).text_size(self.text_scale.size(TypeRole::Caption))
                                    .text_color(p.muted).truncate().child(hit.snippet.replace('\u{2}', "")),
                            )
                        }))
                        .when(empty, |list| list.child(section(status))))
                })
                // Like the web dock, a pinned session outside a group leaves its folder for this top section.
                .when(query.is_empty() && !pinned_top.is_empty(), |list| {
                    list.child(section("Pinned")).children(pinned_top.iter().map(|session| {
                        let brief = active_folder != Some(self.picker_folder(session));
                        self.live_picker_row(session, Some((numbered, brief)), cx)
                    }))
                })
                .when(query.is_empty(), |list| list.children(
                    active_folder.map(|folder| {
                        self.render_folder_sessions(folder, current, Some((numbered, false)), cx)
                    }),
                )
                .when(!groups.is_empty(), |list| {
                    list.child(
                        div()
                            .text_size(self.text_scale.size(TypeRole::Caption))
                            .text_color(p.faint)
                            .px(px(10.))
                            .pt(px(12.))
                            .pb(px(4.))
                            .line_height(px(18. * self.text_scale.shell_ratio().max(1.)))
                            .child("Other folders"),
                    )
                })
                .children(groups.into_iter().enumerate().map(|(index, (path, sessions))| {
                    div().flex_none()
                        .when(index > 0, |group| group.mt(px(4.)))
                        .child(self.render_folder_sessions(path, sessions, Some((numbered, true)), cx))
                }))
                .when(!self.store.terminal.is_empty(), |list| {
                    list.child(section("In a terminal"))
                        .children(self.store.terminal.iter().map(|session| {
                            let id = session.id.clone();
                            let name = session.name.as_deref()
                                .or_else(|| self.store.past.iter().find(|past| past.id == id).map(|past| past.name.as_str()))
                                .unwrap_or_else(|| basename(&session.cwd));
                            let status = if session.asks.is_empty() {
                                crate::state::dock_status(&session.state)
                            } else {
                                "Needs you"
                            };
                            Button::new((ElementId::from("sidebar-terminal-session"), gpui::SharedString::from(id.clone()))).cursor_pointer()
                                .ghost().small().w_full().justify_start()
                                .icon(chrome_icon(IconName::Terminal))
                                .accessibility_label(format!("{name}, in a terminal, {status}"))
                                .child(div().min_w_0().flex_1().truncate().child(name.to_owned()))
                                .child(div().flex_none().text_color(p.faint).child(status))
                                .disabled(!self.can_write())
                                .on_click(cx.listener(move |app, _, window, cx| app.open_session(id.clone(), window, cx)))
                        }))
                })
                .when(!recent.is_empty(), |list| {
                    let recent: Vec<PastSession> = recent.into_iter().take(16).cloned().collect();
                    let part = {
                        let recent = recent.clone();
                        self.parts.place("side-recent", crate::shell::part::Fit::Measured, move |app, _, cx| {
                            app.sidebar_recent_section(&recent, cx)
                        })
                    };
                    list.child(part.unwrap_or_else(|| self.sidebar_recent_section(&recent, cx)))
                })),
                )
                .child(gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                    let max = f32::from(scroll.max_offset().y);
                    if max > 0. {
                        let remaining = max + f32::from(scroll.offset().y);
                        let opacity = (remaining / (max * 0.08)).clamp(0., 1.);
                        let fade = gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(p.surface.opacity(0.), 0.),
                            gpui::linear_color_stop(p.surface.opacity(opacity), 1.),
                        );
                        window.paint_quad(gpui::fill(bounds, fade));
                    }
                }).absolute().bottom_0().left_0().right_0().h(px(44.))),
        )
        .child(
            self.parts.place("side-bottom", crate::shell::part::Fit::Measured, move |app, _, cx| app.sidebar_bottom(height, cx))
                .unwrap_or_else(|| self.sidebar_bottom(height, cx)),
        );
        self.side_dock_bounds.measure(DockItem::Frame, side)
    }

    fn sidebar_head(&self, height: Pixels, cx: &Context<Self>) -> AnyElement {
        let SideControls { folder, new, .. } = self.side_dock_controls(DockLayout::Sidebar, height, cx);
        div()
            .flex()
            .items_center()
            .h(px(42.))
            .flex_none()
            .gap(px(2.))
            .border_b_1()
            .border_color(self.palette.line)
            .pb(px(5.))
            .child(div().flex_1().min_w_0().child(self.place_dock_control(false, DockItem::Folder, folder)))
            .children(self.commander_control(true, cx))
            .child(self.place_dock_control(false, DockItem::New, new))
            .child(self.arrange_trigger(true, cx))
            .into_any_element()
    }

    fn sidebar_search(&self, _: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let list_opacity = self.dock_flight_to(false).map_or(1., super::DockFlight::list_opacity);
        let Some(search) = self.dock_motion.sidebar_search.as_ref() else {
            return gpui::Empty.into_any_element();
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .flex_none()
            .pl(px(10.))
            .rounded(px(8.))
            .bg(p.soft)
            .opacity(list_opacity)
            .text_color(p.faint)
            .child(chrome_icon(IconName::Search).size(px(13.)).text_color(p.faint))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(search).small().appearance(false).cleanable(true)
                        .aria_label("Search all sessions").pl(px(2.)).pr(px(4.))),
            )
            .into_any_element()
    }

    fn sidebar_bottom(&self, height: Pixels, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let list_opacity = self.dock_flight_to(false).map_or(1., super::DockFlight::list_opacity);
        let SideControls { all, toggle, .. } = self.side_dock_controls(DockLayout::Sidebar, height, cx);
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(2.))
            .border_t_1()
            .border_color(p.line)
            .pt(px(5.))
            .child(self.place_dock_control(false, DockItem::All, all.size(px(36.)).text_color(p.faint)))
            .child(self.place_dock_control(false, DockItem::Mode, self.dock_mode_button(true, cx).size(px(36.)).text_color(p.faint)))
            .child(toggle.size(px(36.)).opacity(list_opacity))
            .into_any_element()
    }

    fn sidebar_recent_section(&self, recent: &[PastSession], cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .id("sidebar-recent")
            .role(Role::Group)
            .aria_label("Recent")
            .child(
                div()
                    .px(px(10.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .text_size(self.text_scale.size(TypeRole::Caption))
                    .text_color(self.palette.faint)
                    .child("Recent"),
            )
            .children(recent.iter().map(|session| self.sidebar_recent_row(session, cx)))
            .into_any_element()
    }

    fn sidebar_recent_row(&self, session: &PastSession, cx: &Context<Self>) -> impl IntoElement {
        let id = session.id.clone();
        let p = self.palette;
        let age = super::popover::relative_activity(session.last_modified as i64);
        let provider = match session.provider {
            crate::protocol::Provider::Codex => Some("Codex"),
            crate::protocol::Provider::Opencode => Some("OpenCode"),
            _ => None,
        };
        let button = Button::new(format!("recent-{id}")).cursor_pointer()
            .ghost()
            .small()
            .accessibility_label(format!("{}, {age}", session.name))
            .disabled(!self.store.connected() || self.stress.is_some())
            .w_full()
            .h(px(32.))
            .px(px(8.))
            .rounded(px(8.))
            .text_color(p.muted)
            .child(div().w_full().min_w_0().flex().items_center().gap(px(10.))
                .child(div().size(px(20.)).flex_none().flex().items_center().justify_center()
                    .child(chrome_icon(IconName::Clock).size(px(12.)).text_color(p.faint)))
                .child(div().flex_1().min_w_0().flex().items_center().gap(px(6.))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).child(session.name.clone()))
                    .children(provider.map(|provider| {
                        div().flex_none().px(px(6.)).rounded(px(4.)).border_1().border_color(p.line2)
                            .text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).child(provider)
                    }))
                    .child(div().flex_none().max_w(gpui::relative(0.48)).truncate()
                        .text_size(px(13.)).text_color(p.faint).child(age))))
            .on_click(cx.listener(move |app, _, window, cx| app.open_session(id.clone(), window, cx)));
        let desktop = cx.weak_entity();
        RecentMenuTrigger {
            id: format!("sidebar-recent-menu-{}", session.id).into(),
            button,
            anchor: move |bounds: gpui::Bounds<Pixels>, cx: &App| {
                desktop.read_with(cx, |app, _| app.side_dock_bounds.frame())
                    .ok().flatten().map(|frame| point(frame.right() + px(10.), bounds.top()))
            },
            menu: self.recent_session_menu(session.id.clone(), cx),
        }
    }

    pub(super) fn sidebar_session_row(
        &self,
        session: &SessionSummary,
        brief: bool,
        number: Option<usize>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let id = session.id.clone();
        let selected = self.is_selected(&id);
        let needs = session.needs_you || session.state == DockState::Waiting;
        let unread = !selected && !needs && session.state == DockState::Done;
        let green = p.appearance.color("--green").unwrap_or(p.muted);
        let wash = p.appearance.color("--greenT").unwrap_or(green.opacity(0.10));
        let status = match session.state {
            _ if needs => "needs you".to_owned(),
            DockState::Working => "working".to_owned(),
            _ if unread => "done".to_owned(),
            _ if session.background => "agents running".to_owned(),
            _ => super::popover::relative_activity(session.last_active),
        };
        let place = session.branch.is_some() || session.cost.flatten().is_some() || session.worktree.is_some();
        let preview = (!brief).then(|| {
            session.activity.as_ref().filter(|activity| session.state == DockState::Working && !session.needs_you && !activity.is_empty())
                .cloned().or_else(|| session.last_reply.as_deref().and_then(reply_tail))
        }).flatten();
        // The web centers the Alt+digit number on the second line; a lone number takes its own 14 px line.
        let number_line = if place || preview.is_some() { 18. } else { 14. };
        // Sizes follow the text-size setting, matching the web's px values at the default size.
        let ts = |size: f32| self.text_scale.shell(size);
        let line = |height: f32| px(height * self.text_scale.shell_ratio().max(1.));
        let row_id = id.clone();
        let row = div().id((ElementId::from("sidebar-session"), gpui::SharedString::from(id.clone()))).role(Role::Button)
            .aria_label(format!("{}, {status}", session.name)).aria_selected(selected).focusable().tab_stop(true)
            .relative().flex().items_start().gap(px(10.)).px(px(8.)).py(px(7.)).rounded(px(8.))
            .cursor_pointer().when(!selected, |row| row.hover(|row| {
                row.bg(if unread { wash.blend(p.ink.opacity(0.06)) } else { p.soft })
            }))
            .when(selected, |row| row.bg(p.appearance.color("--track").unwrap_or(p.soft))
                .child(div().absolute().left(px(-4.)).top(px(12.)).w(px(3.)).h(px(16.)).rounded(px(2.)).bg(p.ink)))
            .when(!selected && needs, |row| row.bg(p.amber.opacity(0.10)))
            .when(unread, |row| row.bg(wash))
            .child(div().w(px(20.)).flex_none().flex().flex_col().items_center()
                .child(div().relative().size(px(20.)).flex().items_center().justify_center()
                    .child(self.status_dot(session))
                    .when(unread, |tile| tile.child(
                        div().absolute().right_0().bottom_0().size(px(10.)).rounded_full()
                            .bg(green).text_color(p.surface).flex().items_center().justify_center()
                            .child(chrome_icon(IconName::Check).size(px(7.))),
                    )))
                .children(number.map(|number| div().h(line(number_line)).line_height(line(number_line)).text_size(ts(11.)).text_color(p.faint).child((number + 1).to_string()))))
            .child(div().flex_1().min_w_0().flex().flex_col()
                .child(div().flex().items_center().gap(px(6.)).h(line(20.))
                    .child(div().id("sidebar-title").flex_1().min_w_0().truncate().text_size(ts(14.))
                        .group_hover("session-picker-item", |title| title.text_overflow(gpui::TextOverflow::Truncate("".into())))
                        .child(session.name.clone()))
                    .child(div().id("sidebar-status").max_w(px(105.)).truncate().flex_none()
                        .group_hover("session-picker-item", |status| status.absolute().opacity(0.))
                        .text_size(ts(13.)).text_color(if needs { p.accent_text } else if unread { green } else if session.background || session.state == DockState::Working { p.muted } else { p.faint })
                        .child(status)))
                .children(place.then(|| {
                    div().flex().h(line(18.)).items_center().gap(px(5.)).text_size(ts(13.)).text_color(p.faint)
                        .when(session.worktree.is_some(), |line| line.child(div().px(px(5.)).rounded(px(4.)).border_1().border_color(p.line2).text_size(ts(11.)).child("worktree")))
                        .when(session.branch.is_some(), |line| line.child(chrome_icon(IconName::GitBranch).size(px(12.))))
                        .children(session.branch.as_ref().map(|branch| div().flex_1().min_w_0().truncate().child(branch.clone())))
                        .children(session.cost.flatten().map(|cost| div().ml_auto().flex_none().text_color(p.muted).child(if cost > 0. && cost < 0.005 { "<$0.01".into() } else { format!("${cost:.2}") })))
                }))
                .children(preview.map(|reply| {
                    div().h(line(18.)).line_height(line(18.)).truncate().text_size(ts(13.)).text_color(p.faint).child(reply)
                })))
            .on_click(cx.listener(move |app, event, window, cx| app.select_clicked(id.clone(), event, window, cx)));
        Self::sidebar_context_trigger(row, row_id, |app| {
            app.side_dock_bounds.frame().map(|bounds| bounds.right())
        }, cx)
    }

    fn rail_tile(&self, session: &SessionSummary, panel_edge: Rc<Cell<Option<Pixels>>>, cx: &Context<Self>) -> AnyElement {
        let id = session.id.clone();
        let status = crate::state::dock_status(&session.state);
        let selected = self.is_selected(&id);
        let folder = basename(folder_path(session));
        let name = &session.name;
        let p = self.palette;
        let row_id = id.clone();
        let children = self.store.groups.iter().find(|group| group.main.id == id)
            .map_or(0, |group| group.children.len());
        let row = div().id((ElementId::from("rail-row"), gpui::SharedString::from(id.clone())))
        .child(Button::new((
            ElementId::from("rail-tile"),
            gpui::SharedString::from(id.clone()),
        )).cursor_pointer()
        .ghost()
        .small()
        .size(px(36.))
        .toggled(selected)
        .when(selected, |tile| tile.bg(p.appearance.color("--track").unwrap_or(p.soft)))
        .tooltip(format!("{name} · {folder} · {status}"))
        .accessibility_label(format!("{name}, {folder}, {status}"))
        .child(
            div()
                .relative()
                .size(px(22.)).flex().items_center().justify_center()
                .child(self.status_dot(session))
                .when(
                    !session.needs_you && session.state == DockState::Done,
                    |tile| {
                        tile.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .right_0()
                                .text_size(px(9.))
                                .text_color(p.ink)
                                .child("✓"),
                        )
                    },
                ),
        )
        .on_click(cx.listener(move |app, event, window, cx| {
            app.select_clicked(id.clone(), event, window, cx);
            app.dock_open = false;
            cx.notify();
        })))
        .when(selected, |row| row.relative().child(div().absolute().left(px(-4.)).top(px(9.))
            .w(px(3.)).h(px(18.)).rounded(px(2.)).bg(p.ink)))
        .when(children > 0, |row| row.relative().child(
            Button::new("expand-subsessions").cursor_pointer().ghost().xsmall().absolute().right_0().bottom_0()
                .h(px(16.)).min_w(px(16.)).px(px(3.)).rounded_full()
                .bg(p.surface).text_color(p.muted).text_size(px(10.))
                .label(children.to_string())
                .accessibility_label(format!("Show {} sub-sessions of {name}", children))
                .on_click(cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.set_dock_layout(DockLayout::Sidebar, cx);
                })),
        ));
        Self::sidebar_context_trigger(row, row_id, move |_| panel_edge.get(), cx)
    }

    fn sidebar_context_trigger(
        row: gpui::Stateful<gpui::Div>,
        id: String,
        panel_edge: impl Fn(&Self) -> Option<Pixels> + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row_top = Rc::new(Cell::new(None));
        let measure_top = row_top.clone();
        row.relative()
            .child(gpui::canvas(move |bounds, _, _| measure_top.set(Some(bounds.top())),
                |_, _, _, _| {}).absolute().inset_0())
            .on_aux_click(cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                match event {
                    gpui::ClickEvent::Mouse(mouse) if mouse.up.button == gpui::MouseButton::Middle => {
                        app.close_session(id.clone(), window, cx);
                    }
                    gpui::ClickEvent::Mouse(mouse) if mouse.up.button != gpui::MouseButton::Right => {}
                    _ => {
                        if let Some((edge, top)) = panel_edge(app).zip(row_top.get()) {
                            app.toggle_chrome_menu(ChromeMenu::Tab(id.clone()), point(edge + px(10.), top), window, cx);
                        }
                    }
                }
            }))
            .into_any_element()
    }
}
