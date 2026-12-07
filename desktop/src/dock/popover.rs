use std::{cell::{Cell, RefCell}, rc::Rc, time::{Duration, Instant}};

use gpui::{
    AnyElement, AppContext, Bounds, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Point, Role, ScrollHandle, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, FocusableExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};
use gpui_kit_assets::IconName;

use super::{DockLayout, arrange::{ReorderDrag, ReorderPreview}, basename, chrome_icon, folder_path};
use crate::{
    i18n::{tr, trf},
    protocol::{ClientMessage, CommanderLogEntry, DockState, SearchHit, ServerMessage, SessionKind, SessionSummary},
    shell::Desktop,
    theme::TypeRole,
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ChromeMenu {
    App,
    Tab(String),
    Folders,
    Browser,
    Remote,
    Link,
}

#[derive(gpui::IntoElement)]
struct AppMenuDot {
    focus: FocusHandle,
    hovered: bool,
    lite: bool,
    color: gpui::Hsla,
}

impl gpui::RenderOnce for AppMenuDot {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let shown = self.hovered || self.focus.is_focused(window) && window.last_input_was_keyboard();
        let (opacity, scale) = if self.lite || !window.is_visible() {
            (f32::from(shown), f32::from(shown))
        } else {
            let state = window.use_keyed_state("app-menu-dot", cx, |_, _| {
                (crate::theme::HoverFade::default(), crate::theme::HoverFade::default())
            });
            state.update(cx, |(fade, scale), cx| {
                (fade.opacity_over(shown, 0.12, window, cx), scale.opacity_over(shown, 0.16, window, cx))
            })
        };
        div().size(px(6.)).flex_none().flex().items_center().justify_center().child(
            div().size(px(6. * (0.4 + 0.6 * scale))).rounded_full().bg(self.color).opacity(opacity),
        )
    }
}

struct Menu {
    kind: ChromeMenu,
    anchor: Point<Pixels>,
    changed: Instant,
    closing: bool,
    // Rows show a focus ring only after arrow keys, like the web's :focus-visible.
    keyboard: bool,
    focus: FocusHandle,
    app_rows: std::collections::HashMap<&'static str, FocusHandle>,
    app_hover: Option<gpui::SharedString>,
    first_row: Option<FocusHandle>,
    last_row: Option<FocusHandle>,
    restore_focus: Option<FocusHandle>,
    scroll: ScrollHandle,
    height: Rc<Cell<Pixels>>,
    folder_page: Option<String>,
    folder_page_changed: Option<Instant>,
    reorder: ReorderPreview,
    folder_color: Option<(String, Point<Pixels>)>,
    folder_color_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    folder_root_scroll: Point<Pixels>,
    folder_root_focus: Option<(String, FocusHandle)>,
}

#[derive(Default)]
pub(crate) struct DockMotion {
    pub(super) arrange: super::arrange::Arrange,
    menu: Option<Menu>,
    app_trigger: Option<FocusHandle>,
    browser_trigger: Option<FocusHandle>,
    remote_trigger: Option<FocusHandle>,
    pub(super) remote_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    link_trigger: Option<FocusHandle>,
    pub(super) link: super::link::LinkUi,
    pub(super) hover: Option<(Instant, f32, bool)>,
    pub(super) close_hover: Option<(String, Instant, bool)>,
    pub(super) tab_close_armed: Option<String>,
    pub(super) tab_close_timer: Option<gpui::Task<()>>,
    pub(crate) last_closed: Option<String>,
    pub(super) app_menu_anchor: std::rc::Rc<std::cell::Cell<Option<Point<Pixels>>>>,
    browser_menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    folder_menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) sidebar_search: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub(super) sidebar_query: String,
    pub(super) sidebar_hits: Option<Vec<SearchHit>>,
    pub(super) sidebar_indexing: bool,
    pub(super) sidebar_search_task: Option<gpui::Task<()>>,
    pub(super) sidebar_recent_limit: Rc<Cell<usize>>,
    pub(super) rail_marker: Rc<RefCell<super::appearance::RailMarker>>,
    pub(super) rail_hover: Option<String>,
    commander_log: Option<Vec<CommanderLogEntry>>,
    pub(crate) rename: Option<super::menu::InlineRename>,
    // The tab-menu row waiting for its second click, as the web `useArm` key.
    pub(super) menu_armed: Option<String>,
}

pub(super) fn bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let coordinate = |s: f32, a, b| {
        let inv = 1. - s;
        3. * inv * inv * s * a + 3. * inv * s * s * b + s * s * s
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..12 {
        let middle = (low + high) / 2.;
        if coordinate(middle, x1, x2) < t {
            low = middle;
        } else {
            high = middle;
        }
    }
    coordinate((low + high) / 2., y1, y2)
}

pub(crate) fn css_ease(t: f32) -> f32 {
    bezier(t, 0.25, 0.1, 0.25, 1.)
}

pub(crate) fn css_out(t: f32) -> f32 {
    bezier(t, 0.23, 1., 0.32, 1.)
}

pub(crate) fn chrome_ease(t: f32) -> f32 {
    bezier(t, 0.4, 0., 0.2, 1.)
}

pub(super) fn popover_progress(progress: f32) -> (f32, f32) {
    (css_ease((progress * 1.2).min(1.)), css_out(progress))
}

pub(crate) fn menu_bottom_fade(scroll: ScrollHandle, surface: gpui::Hsla, height: f32) -> impl IntoElement {
    gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
        let max = f32::from(scroll.max_offset().y);
        if max > 0. {
            let remaining = max + f32::from(scroll.offset().y);
            let opacity = (remaining / (max * 0.06)).clamp(0., 1.);
            let fade = gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(surface.opacity(0.), 0.),
                gpui::linear_color_stop(surface.opacity(opacity), 1.),
            );
            window.paint_quad(gpui::fill(bounds, fade));
        }
    }).absolute().bottom_0().left_0().right_0().h(px(height))
}

// Fades rows scrolled under the top edge, so a half-cut row never sits flush against it.
fn menu_top_fade(scroll: ScrollHandle, surface: gpui::Hsla, height: f32) -> impl IntoElement {
    gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
        let scrolled = -f32::from(scroll.offset().y);
        if scrolled > 0. {
            let opacity = (scrolled / height).clamp(0., 1.);
            let fade = gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(surface.opacity(opacity), 0.),
                gpui::linear_color_stop(surface.opacity(0.), 1.),
            );
            window.paint_quad(gpui::fill(bounds, fade));
        }
    }).absolute().top_0().left_0().right_0().h(px(height))
}

impl DockMotion {
    pub(super) fn tab_menu_id(&self) -> Option<&str> {
        match self.menu.as_ref().filter(|menu| !menu.closing).map(|menu| &menu.kind) {
            Some(ChromeMenu::Tab(id)) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn measure_chrome_trigger(&self, kind: ChromeMenu, child: impl IntoElement) -> AnyElement {
        let bounds = match kind {
            ChromeMenu::Browser => self.browser_menu_bounds.clone(),
            ChromeMenu::Folders => self.folder_menu_bounds.clone(),
            _ => return child.into_any_element(),
        };
        let follow = self.menu_open(&kind);
        div().relative().child(child).child(
            gpui::canvas(move |measured, window, _| {
                if bounds.replace(Some(measured)) != Some(measured) && follow {
                    window.on_next_frame(|window, _| window.refresh());
                }
            }, |_, _, _, _| {}).absolute().inset_0(),
        ).into_any_element()
    }

    pub(crate) fn browser_menu_anchor(&self) -> Option<Point<Pixels>> {
        let bounds = self.browser_menu_bounds.get()?;
        Some(point(bounds.right(), bounds.bottom() + px(8.)))
    }

    pub(super) fn folder_menu_anchor(&self, layout: DockLayout) -> Option<Point<Pixels>> {
        let bounds = self.folder_menu_bounds.get()?;
        Some(if layout == DockLayout::Top {
            point(bounds.left() - px(3.), bounds.bottom() + px(11.))
        } else {
            point(bounds.right() + px(10.), bounds.top() - px(6.))
        })
    }

    pub(crate) fn chrome_trigger(&self, kind: &ChromeMenu) -> Option<&FocusHandle> {
        match kind {
            ChromeMenu::App => self.app_trigger.as_ref(),
            ChromeMenu::Browser => self.browser_trigger.as_ref(),
            ChromeMenu::Remote => self.remote_trigger.as_ref(),
            ChromeMenu::Link => self.link_trigger.as_ref(),
            _ => None,
        }
    }
    pub(crate) fn hover_dock(&mut self, open: bool, cx: &mut Context<Desktop>) {
        if self.hover.is_some_and(|(_, _, current)| current == open)
            || (self.hover.is_none() && !open)
        {
            return;
        }
        let (_, current, _) = self.hover_values();
        self.hover = Some((Instant::now(), current, open));
        cx.notify();
    }

    pub(super) fn hover_values(&self) -> (f32, f32, bool) {
        let Some((started, from, open)) = self.hover else {
            return (0., 0., false);
        };
        let elapsed = started.elapsed().as_secs_f32() * 1000.;
        let time = (elapsed - if open && from == 0. { 90. } else { 0. }).max(0.);
        let target = f32::from(open);
        let width = from + (target - from) * css_out((time / 220.).min(1.));
        let opacity = from + (target - from) * css_ease((time / 160.).min(1.));
        if time >= 220. {
            (target, target, false)
        } else {
            (opacity, width, true)
        }
    }

    pub(crate) fn menu_open(&self, kind: &ChromeMenu) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|menu| !menu.closing && &menu.kind == kind)
    }

    pub(crate) fn has_open_menu(&self) -> bool {
        self.arrange.open.is_some() || self.menu.as_ref().is_some_and(|menu| !menu.closing)
    }

    pub(crate) fn hover_tab(&mut self, id: &str, open: bool, cx: &mut Context<Desktop>) {
        if !open
            && self
                .close_hover
                .as_ref()
                .is_none_or(|(current, _, _)| current != id)
        {
            return;
        }
        self.close_hover = Some((id.to_owned(), Instant::now(), open));
        cx.notify();
    }
}

impl Desktop {
    pub(crate) fn observe_dock_response(&mut self, message: &ServerMessage, cx: &mut Context<Self>) {
        match message {
            ServerMessage::SearchFound { query, cwd: None, hits, indexing }
                if query == &self.dock_motion.sidebar_query =>
            {
                self.dock_motion.sidebar_hits = Some(hits.clone());
                self.dock_motion.sidebar_indexing = *indexing;
                if *indexing {
                    self.schedule_sidebar_search(query.clone(), Duration::from_secs(2), cx);
                }
                cx.notify();
            }
            ServerMessage::CommanderLog { entries } => {
                self.dock_motion.commander_log = Some(entries.clone());
                cx.notify();
            }
            _ => {}
        }
    }

    pub(crate) fn overlay_list_fade(scroll: ScrollHandle, surface: gpui::Hsla, height: f32) -> impl IntoElement {
        menu_bottom_fade(scroll, surface, height)
    }

    pub(crate) fn chrome_menu_capture_state(&self) -> Option<&'static str> {
        self.dock_motion.menu.as_ref().filter(|menu| !menu.closing).map(|menu| match menu.kind {
            ChromeMenu::App => "dock:app-menu",
            ChromeMenu::Tab(_) => "dock:tab-menu",
            ChromeMenu::Folders => "dock:folders",
            ChromeMenu::Browser => "header:globe",
            ChromeMenu::Remote => "title:remote",
            ChromeMenu::Link => "title:link",
        })
    }
    pub(super) fn chrome_chevron(
        &self,
        kind: ChromeMenu,
        duration: u128,
        size: f32,
        cx: &Context<Self>,
    ) -> gpui_component::Icon {
        let progress = self
            .dock_motion
            .menu
            .as_ref()
            .filter(|menu| menu.kind == kind)
            .map_or(0., |menu| {
                let elapsed = if cx.reduce_motion() {
                    1.
                } else {
                    (menu.changed.elapsed().as_millis() as f32 / duration as f32).min(1.)
                };
                let progress = css_out(elapsed);
                if menu.closing {
                    1. - progress
                } else {
                    progress
                }
            });
        chrome_icon(IconName::ChevronDown)
            .size(px(size))
            .transform(gpui::Transformation::rotate(gpui::radians(
                progress * std::f32::consts::PI,
            )))
    }

    pub(crate) fn capture_chrome_menu(
        &mut self,
        kind: ChromeMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desktop = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                let anchor = match kind {
                    // The chip anchors its own popover once it is laid out.
                    ChromeMenu::Link => return app.capture_link_popover(false, window, cx),
                    ChromeMenu::Folders => {
                        let layout = app.dock_layout(window.viewport_size().width);
                        let Some(anchor) = app.dock_motion.folder_menu_anchor(layout) else { return };
                        anchor
                    }
                    ChromeMenu::App => {
                        let Some(anchor) = app.dock_motion.app_menu_anchor.get() else { return };
                        anchor
                    }
                    ChromeMenu::Browser => {
                        let Some(anchor) = app.dock_motion.browser_menu_anchor() else { return };
                        anchor
                    }
                    ChromeMenu::Remote => {
                        let Some(bounds) = app.dock_motion.remote_bounds.get() else { return; };
                        point(bounds.center().x, bounds.bottom() + px(8.))
                    }
                    ChromeMenu::Tab(_) => std::env::var("TARCSWEB_GPUI_CAPTURE_POINTER")
                        .ok()
                        .and_then(|position| {
                            let (x, y) = position.split_once(',')?;
                            Some(point(px(x.parse::<f32>().ok()? - 12.), px(y.parse::<f32>().ok()? + 24.)))
                        })
                        .unwrap_or(point(px(188.), px(56.))),
                };
                // Open as a click on the trigger would, so Esc returns focus to it.
                let trigger = match &kind {
                    ChromeMenu::Folders => Some(
                        app.dock_layout(window.viewport_size().width).folder_focus(app).clone(),
                    ),
                    ChromeMenu::Tab(id) => app.dock_tab_focus.get(id).cloned(),
                    _ => None,
                };
                match trigger {
                    Some(focus) => app.toggle_dock_trigger(kind, anchor, focus, window, cx),
                    None => app.toggle_chrome_menu(kind, anchor, window, cx),
                }
            });
        });
    }

    pub(crate) fn dock_trigger_name(&self, focus: &FocusHandle, window: &Window) -> Option<&'static str> {
        if self.dock_layout(window.viewport_size().width).folder_focus(self) == focus {
            Some("folder-chip")
        } else if focus == &self.rename_title_focus {
            Some("rename-title")
        } else if focus == &self.all_sessions_focus {
            Some("all-sessions")
        } else if self.dock_tab_focus.values().any(|tab| tab == focus) {
            Some("tab-trigger")
        } else {
            None
        }
    }

    pub(crate) fn toggle_chrome_menu(
        &mut self,
        kind: ChromeMenu,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_arrange(window, cx);
        let tab = matches!(kind, ChromeMenu::Tab(_));
        // A right-click on the tab reopens its menu at the pointer, as the web does.
        if tab && let Some(menu) = self.dock_motion.menu.as_mut().filter(|menu| menu.kind == kind && !menu.closing) {
            menu.anchor = anchor;
            menu.changed = Instant::now();
            cx.notify();
            return;
        }
        if self.dock_motion.menu_open(&kind) {
            self.close_chrome_menu(window, cx);
            return;
        }
        if !tab && self.dock_motion.menu.as_ref().is_some_and(|menu| {
            menu.kind == kind && menu.closing && menu.changed.elapsed() < Duration::from_millis(80)
        }) {
            return;
        }
        let focus = cx.focus_handle();
        let trigger = match kind {
            ChromeMenu::App => Some(&mut self.dock_motion.app_trigger),
            ChromeMenu::Browser => Some(&mut self.dock_motion.browser_trigger),
            ChromeMenu::Remote => Some(&mut self.dock_motion.remote_trigger),
            ChromeMenu::Link => Some(&mut self.dock_motion.link_trigger),
            _ => None,
        }.map(|slot| slot.get_or_insert_with(|| cx.focus_handle()).clone());
        let restore_focus = trigger.or_else(|| self
            .dock_motion
            .menu
            .as_ref()
            .and_then(|menu| menu.restore_focus.clone())
            .or_else(|| window.focused(cx)));
        self.close_project_commands();
        self.dismiss_composer_overlay(cx);
        self.close_heads_up_stack(cx);
        self.close_conversation_find(window, cx);
        let first_row = matches!(kind, ChromeMenu::Tab(_) | ChromeMenu::Folders)
            .then(|| cx.focus_handle());
        let last_row = (kind == ChromeMenu::Folders).then(|| cx.focus_handle());
        first_row.as_ref().unwrap_or(&focus).focus(window, cx);
        self.dock_open = false;
        self.dock_motion.menu_armed = None;
        if kind == ChromeMenu::Folders && self.store.connected() && self.store.past.is_empty() {
            self.request(ClientMessage::ListPast { fresh: None });
        }
        if self.dock_motion.menu_open(&ChromeMenu::Link) {
            self.dismiss_link_ui();
        }
        self.dock_motion.menu = Some(Menu {
            app_rows: if kind == ChromeMenu::App {
                ["Back to Start", "Commander log", "Settings", "Bubble mode", "Quit tarcsweb…"]
                    .into_iter().map(|label| (label, cx.focus_handle())).collect()
            } else {
                Default::default()
            },
            app_hover: None,
            kind,
            anchor,
            changed: Instant::now(),
            closing: false,
            keyboard: false,
            focus,
            first_row,
            last_row,
            restore_focus,
            scroll: ScrollHandle::new(),
            height: Rc::default(),
            folder_page: None,
            folder_page_changed: None,
            reorder: ReorderPreview::default(),
            folder_color: None,
            folder_color_bounds: Rc::default(),
            folder_root_scroll: point(px(0.), px(0.)),
            folder_root_focus: None,
        });
        cx.notify();
    }

    pub(crate) fn scroll_chrome_menu_to_end(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = &self.dock_motion.menu {
            menu.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    fn show_folder_menu_page(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.dock_motion.menu else { return };
        if let Some(path) = &path {
            menu.folder_root_scroll = menu.scroll.offset();
            menu.folder_root_focus = Some((path.clone(), cx.focus_handle()));
        }
        menu.folder_page = path;
        menu.folder_page_changed = Some(Instant::now());
        menu.folder_color = None;
        let root = menu.folder_page.is_none();
        let offset = if root { menu.folder_root_scroll } else { point(px(0.), px(0.)) };
        menu.scroll.set_offset(offset);
        let restore = menu.folder_root_focus.as_ref().filter(|_| root).map(|(_, focus)| focus);
        restore.or(menu.first_row.as_ref()).unwrap_or(&menu.focus).focus(window, cx);
        cx.notify();
    }

    pub(crate) fn dismiss_folder_color(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.dock_motion.menu.as_mut().filter(|menu| !menu.closing) else {
            return false;
        };
        if menu.folder_color.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    pub(crate) fn close_chrome_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_arrange(window, cx);
        let Some(menu) = &mut self.dock_motion.menu else {
            return;
        };
        if menu.closing {
            return;
        }
        if menu.focus.contains_focused(window, cx)
            && let Some(focus) = &menu.restore_focus
        {
            focus.focus(window, cx);
        }
        menu.closing = true;
        menu.changed = Instant::now();
        if menu.kind == ChromeMenu::Link {
            self.dismiss_link_ui();
        }
        cx.notify();
    }

    pub(crate) fn render_chrome_menu(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.dock_motion.menu.as_ref()?;
        let age = menu.changed.elapsed();
        let p = self.palette;
        let chat = if menu.kind == ChromeMenu::Link { self.link_chat_mode() } else { None };
        let expanded = chat == Some(true);
        let width = px(match menu.kind {
            ChromeMenu::App => 240.,
            ChromeMenu::Tab(_) => 272.,
            ChromeMenu::Folders => 400.,
            ChromeMenu::Browser => 360.,
            ChromeMenu::Remote => 320.,
            ChromeMenu::Link => match chat {
                Some(true) => super::link::EXPANDED_WIDTH,
                Some(false) => super::link::CHAT_WIDTH,
                None => super::link::POPOVER_WIDTH,
            },
        })
        .min(window.viewport_size().width - px(if expanded { 48. } else { 24. }));
        let animate = !cx.reduce_motion();
        if menu.closing && (!animate || age >= Duration::from_millis(180)) {
            return None;
        }
        if animate && age < Duration::from_millis(180) {
            window.request_animation_frame();
        }
        let (opacity, offset) = if animate {
            popover_progress((age.as_secs_f32() / 0.180).min(1.))
        } else {
            (1., 1.)
        };
        let opacity = if menu.closing { 1. - opacity } else { opacity };
        let shift = if menu.closing { offset } else { 1. - offset };
        let viewport = window.viewport_size();
        let edge = px(12.);
        let folder = menu.kind == ChromeMenu::Folders;
        let rail = folder && self.dock_layout(viewport.width) != DockLayout::Top;
        let height_px = menu.height.get();
        let below = |trigger: Bounds<Pixels>, gap: Pixels| {
            let bottom = trigger.bottom() + gap;
            let above = trigger.top() - gap;
            if bottom + height_px > viewport.height - edge && above - edge > viewport.height - edge - bottom {
                above - height_px
            } else {
                bottom
            }
        };
        let (left, top) = match menu.kind {
            ChromeMenu::App => {
                let anchor = self.dock_motion.app_menu_anchor.get().unwrap_or(menu.anchor);
                (anchor.x - width / 2., anchor.y)
            }
            ChromeMenu::Browser => self.dock_motion.browser_menu_bounds.get()
                .map_or((menu.anchor.x - width, menu.anchor.y), |trigger| {
                    (trigger.right() - width, below(trigger, px(8.)))
                }),
            ChromeMenu::Folders => self.dock_motion.folder_menu_bounds.get()
                .map_or((menu.anchor.x, menu.anchor.y), |trigger| {
                    if rail {
                        let right = trigger.right() + px(10.);
                        let left = trigger.left() - px(10.);
                        let x = if right + width > viewport.width - edge && left - edge > viewport.width - edge - right {
                            left - width
                        } else {
                            right
                        };
                        (x, trigger.top() - px(6.))
                    } else {
                        (trigger.left() - px(3.), below(trigger, px(11.)))
                    }
                }),
            ChromeMenu::Tab(_) => (menu.anchor.x, menu.anchor.y),
            ChromeMenu::Remote => self.dock_motion.remote_bounds.get()
                .map_or((menu.anchor.x - width / 2., menu.anchor.y), |trigger| {
                    (trigger.center().x - width / 2., below(trigger, px(8.)))
                }),
            // The expanded chat is an in-app dialog centred in the window.
            ChromeMenu::Link if expanded => {
                let height = (viewport.height - px(48.)).min(px(super::link::EXPANDED_HEIGHT));
                ((viewport.width - width) / 2., (viewport.height - height) / 2.)
            }
            // Web `place()`: centred under the chip, 8px below it; the ring sits 1px outside the web box.
            ChromeMenu::Link => {
                let chip = self.dock_motion.link.anchor.get()?;
                (chip.center().x - width / 2., chip.bottom() + px(7.))
            }
        };
        let link = menu.kind == ChromeMenu::Link;
        let reorder = (folder && menu.folder_page.is_none()).then(|| {
            menu.reorder.clear_if_idle(cx);
            menu.reorder.retain_rows(|id| self.store.tab_order.iter().any(|tab| tab == id)
                && !self.panel_ui.pinned.iter().any(|pin| pin == id));
            menu.reorder.clone()
        });
        let edge_x = if link { edge - px(1.) } else { edge };
        let left = left.clamp(edge_x, (viewport.width - width - edge_x).max(edge_x));
        // The link popover keeps its place and caps its height instead, as the web's maxHeight does.
        let top = if link { top } else { top.clamp(edge, (viewport.height - height_px - edge).max(edge)) };
        let max_height = if expanded {
            (viewport.height - px(48.)).min(px(super::link::EXPANDED_HEIGHT))
        } else if link {
            (viewport.height - top - px(11.)).max(px(162.))
        } else {
            viewport.height - px(if folder { 90. } else { 24. })
        };
        let shrink = width * (0.02 * shift);
        let height = menu.height.clone();
        let navigate = matches!(menu.kind, ChromeMenu::App | ChromeMenu::Tab(_) | ChromeMenu::Folders);
        let (content, folder_footer) = match &menu.kind {
            ChromeMenu::App => (self.app_menu(cx), None),
            ChromeMenu::Tab(id) => (self.tab_menu(id, cx), None),
            ChromeMenu::Folders => match &menu.folder_page {
                Some(path) => self.folder_menu_page(path, window, cx),
                None => (self.folder_menu(window, cx), None),
            },
            ChromeMenu::Browser => (self.render_header_browser_menu(cx), None),
            ChromeMenu::Remote => (self.render_remote_menu(cx)?, None),
            ChromeMenu::Link => (self.render_link_popover(window, cx), None),
        };
        let content = if folder {
            let page_progress = menu.folder_page_changed
                .filter(|_| !self.lite_mode() && !cx.reduce_motion() && window.is_visible())
                .map(|at| (at.elapsed().as_secs_f32() / 0.20).min(1.))
                .unwrap_or(1.);
            if page_progress < 1. {
                window.request_animation_frame();
            }
            let eased = css_out(page_progress);
            let travel = if menu.folder_page.is_some() { 28. } else { -28. };
            div().relative().flex_1().min_h_0()
                .child(div().id("folder-menu-scroll").size_full()
                    .track_scroll(&menu.scroll).overflow_y_scroll().child(
                        div().relative().left(px(travel * (1. - eased))).opacity(eased).child(content)
                    ))
                .child(menu_top_fade(menu.scroll.clone(), p.surface, 24.))
                .child(Self::overlay_list_fade(menu.scroll.clone(), p.surface, if folder_footer.is_some() { 28. } else { 32. }))
                .into_any_element()
        } else {
            content
        };
        // The chat keeps a fixed height so the feed, not the popover, grows and scrolls.
        let chat_height = chat.map(|expanded| if expanded { max_height } else { max_height.min(px(super::link::CHAT_HEIGHT)) });
        let scrim = expanded.then(|| div().id("link-wide-scrim").absolute().inset_0().occlude().bg(self.chrome_scrim(0.18)).opacity(opacity));
        let popup =
            div()
                .id("chrome-menu")
                .role(if link { Role::Dialog } else { Role::Menu })
                .aria_label(match &menu.kind {
                    ChromeMenu::App => tr("Session tools").to_owned(),
                    ChromeMenu::Tab(_) => tr("Session").to_owned(),
                    ChromeMenu::Folders => menu.folder_page.as_deref().map_or_else(
                        || tr("Folders").to_owned(),
                        |path| trf("Sessions in {folder}", &[("folder", &basename(path))]),
                    ),
                    ChromeMenu::Browser => tr("Open in Chrome").to_owned(),
                    ChromeMenu::Remote => tr("Remote Control").to_owned(),
                    ChromeMenu::Link => tr("Session link").to_owned(),
                })
                .track_focus(&menu.focus)
                .tab_group()
                .absolute()
                .top(
                    // App and tab menus close toward the base `.pop` state, 4px down.
                    top + px(if rail {
                        0.
                    } else if menu.closing && matches!(menu.kind, ChromeMenu::App | ChromeMenu::Tab(_)) {
                        4.
                    } else {
                        -4.
                    } * shift),
                )
                .left(left + match menu.kind {
                    ChromeMenu::Folders if rail => px(-4. * shift),
                    ChromeMenu::App | ChromeMenu::Link | ChromeMenu::Remote => shrink / 2.,
                    ChromeMenu::Browser | ChromeMenu::Tab(_) => shrink,
                    _ => px(0.),
                })
                .w(width - shrink)
                .max_h(max_height)
                .when_some(chat_height, |popup, height| popup.h(height))
                .when(folder || link, |popup| popup.flex().flex_col().overflow_hidden())
                .when(!folder && !link, |popup| popup.track_scroll(&menu.scroll).overflow_y_scroll())
                .p(px(if menu.kind == ChromeMenu::Remote { 12. } else if chat.is_some() { 0. } else if link { 10. } else { 6. }))
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .shadow(vec![gpui::BoxShadow {
                    color: gpui::black().opacity(0.25),
                    offset: point(px(0.), px(18.)),
                    blur_radius: px(40.),
                    spread_radius: px(-18.),
                    inset: false,
                }])
                .bg(p.surface)
                .text_color(p.ink)
                .text_size(self.text_scale.size(TypeRole::Ui))
                .opacity(opacity)
                .occlude()
                .when_some(reorder, |popup, reorder| {
                    popup.child({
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
                })
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .when(menu.kind == ChromeMenu::App, |popup| {
                    // Ctrl+F leaves the open app menu alone and does not open Find, as on the web.
                    popup.capture_action(cx.listener(|_, _: &crate::shell::FindInConversation, _, cx| {
                        cx.stop_propagation();
                    }))
                })
                .when(!menu.closing, |popup| {
                    popup
                        .on_mouse_down_out(cx.listener(
                            |app, event: &gpui::MouseDownEvent, window, cx| {
                                if app.dock_motion.menu.as_ref().is_some_and(|menu| {
                                    menu.folder_color.is_some() && menu.folder_color_bounds.get()
                                        .is_some_and(|bounds| bounds.contains(&event.position))
                                }) {
                                    return;
                                }
                                app.close_chrome_menu(window, cx);
                            },
                        ))
                        .on_key_down(cx.listener(move |app, key: &KeyDownEvent, window, cx| {
                            if key.keystroke.key == "escape" {
                                if !link || !app.cancel_link_env(cx) {
                                    app.close_chrome_menu(window, cx);
                                }
                                cx.stop_propagation();
                            } else if folder && matches!(key.keystroke.key.as_str(), "left" | "backspace")
                                && app.dock_motion.menu.as_ref().is_some_and(|menu| menu.folder_page.is_some())
                            {
                                app.show_folder_menu_page(None, window, cx);
                                cx.stop_propagation();
                            } else if folder && matches!(key.keystroke.key.as_str(), "home" | "end")
                                && let Some(menu) = app.dock_motion.menu.as_mut()
                            {
                                let first = key.keystroke.key == "home";
                                let target = if first { &menu.first_row } else { &menu.last_row };
                                if let Some(target) = target {
                                    target.focus(window, cx);
                                }
                                if first {
                                    menu.scroll.set_offset(point(px(0.), px(0.)));
                                } else {
                                    menu.scroll.scroll_to_bottom();
                                }
                                menu.keyboard = true;
                                cx.stop_propagation();
                                cx.notify();
                            } else if navigate && matches!(key.keystroke.key.as_str(), "down" | "up") {
                                if key.keystroke.key == "down" {
                                    window.focus_next(cx);
                                } else {
                                    window.focus_prev(cx);
                                }
                                if let Some(menu) = app.dock_motion.menu.as_mut() {
                                    menu.keyboard = true;
                                }
                                cx.stop_propagation();
                                cx.notify();
                            } else if key.keystroke.key == "tab"
                                && let Some(menu) = app.dock_motion.menu.as_mut()
                            {
                                menu.keyboard = true;
                                cx.notify();
                            }
                        }))
                })
                .child(content)
                .children(folder_footer)
                .child(gpui::canvas(move |bounds, window, _| {
                    let outer_height = bounds.size.height + px(2.);
                    if height.replace(outer_height) != outer_height {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                }, |_, _, _, _| {}).absolute().inset_0())
                .when(folder && menu.folder_page.is_none(), |popup| popup.child(
                    div().flex_none().child(self.menu_separator()).child(self.chrome_menu_row(
                        "All folders…", IconName::Folder, None, Some("alt N"), true, cx,
                        |app, window, cx| app.open_all_folders(window, cx),
                    ).when_some(menu.last_row.as_ref(), |button, focus| button.track_focus(focus)))
                ))
                .when_some(menu.folder_color.as_ref().filter(|_| !menu.closing), |popup, (id, at)| {
                    let bounds = menu.folder_color_bounds.clone();
                    popup.child(deferred(
                        anchored().position(*at + point(px(0.), px(8.)))
                            .snap_to_window_with_margin(px(12.))
                            .child(div().id("folder-session-colors")
                                .role(Role::Group).aria_label(tr("Session colors"))
                                .relative().occlude()
                                .on_scroll(|_, _, cx| cx.stop_propagation())
                                .p(px(4.)).rounded(px(12.)).border_1().border_color(p.line)
                                .bg(p.surface)
                                .child(self.robot_swatches(id, cx))
                                .child(gpui::canvas(move |measured, _, _| bounds.set(Some(measured)),
                                    |_, _, _, _| {}).absolute().inset_0())),
                    ))
                });
        Some(match scrim {
            Some(scrim) => div().absolute().inset_0().child(scrim).child(popup).into_any_element(),
            None => popup.into_any_element(),
        })
    }

    // Plays the open motion again when the link popover turns into the expanded chat and back.
    pub(super) fn replay_chrome_menu_entry(&mut self) {
        if let Some(menu) = self.dock_motion.menu.as_mut().filter(|menu| !menu.closing) {
            menu.changed = Instant::now();
        }
    }

    /// The English label is the row's id; the row shows its translation.
    pub(super) fn chrome_menu_row(
        &self,
        label: &'static str,
        icon: IconName,
        detail: Option<&'static str>,
        side: Option<&str>,
        enabled: bool,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        self.chrome_menu_item(label.into(), tr(label).into(), icon, detail, side, enabled, None, cx)
            .on_click(cx.listener(move |app, _, window, cx| {
                app.close_chrome_menu(window, cx);
                action(app, window, cx);
            }))
    }

    /// A row whose text is already in its final form, such as a session name.
    pub(super) fn chrome_menu_text_row(
        &self,
        label: String,
        icon: IconName,
        enabled: bool,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let label = gpui::SharedString::from(label);
        self.chrome_menu_item(label.clone(), label, icon, None, None, enabled, None, cx)
            .on_click(cx.listener(move |app, _, window, cx| {
                app.close_chrome_menu(window, cx);
                action(app, window, cx);
            }))
    }

    /// A menu row without its click handler. `id` stays put while the label changes, so focus survives;
    /// `danger` is the web `.ctx .mi.danger` pair (tint, text).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn chrome_menu_item(
        &self,
        id: gpui::SharedString,
        label: gpui::SharedString,
        icon: IconName,
        detail: Option<&'static str>,
        side: Option<&str>,
        enabled: bool,
        danger: Option<(gpui::Hsla, gpui::Hsla)>,
        cx: &Context<Self>,
    ) -> Button {
        let p = self.palette;
        let tone = danger.map(|(_, text)| text);
        let first_row = self.dock_motion.menu.as_ref().and_then(|menu| {
            (matches!(menu.kind, ChromeMenu::Tab(_)) && id.as_ref() == "Close")
                .then(|| menu.first_row.as_ref()).flatten()
        });
        let move_link = id.starts_with("link-move-");
        let accessible = match side {
            Some(peer) if move_link => format!("{label}, {peer}").into(),
            _ => label.clone(),
        };
        let glyph = match id.as_ref() {
            "Bubble mode" => super::path_icon(14, "M7.6 2.5H3a1 1 0 0 0-1 1v7a1 1 0 0 0 1 1h4.6M12.2 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0z"),
            "Regenerate title" => super::path_icon(12, "M1.6 3.4h5M1.6 6h3.4M1.6 8.6h2.6M8.8 5.2l.5 1.4 1.4.5-1.4.5-.5 1.4-.5-1.4-1.4-.5 1.4-.5z"),
            "Pin" | "Unpin" => super::path_icon(12, "M4.4 1.2h3.2M5 1.2v3.4L3 6.8h6L7 4.6V1.2M6 6.8v4"),
            "Widgets in web" => super::path_icon(12, "M3.2 1.8h5.6a2 2 0 0 1 2 2v4.4a2 2 0 0 1-2 2H3.2a2 2 0 0 1-2-2V3.8a2 2 0 0 1 2-2zM3.6 4.4h4.8M3.6 6.4h2.8"),
            "Hand off now" | "Take to a new session…" => super::path_icon(12, "M2.8 1.2h3.9l2.5 2.4v7.2H2.8zM6.6 1.2v2.4h2.6M4.4 6.2h3M4.4 8.2h3"),
            "Link with someone" => super::link::link_menu_icon(),
            _ if move_link => super::link::link_menu_icon(),
            _ => chrome_icon(icon),
        };
        let keyboard = self.dock_motion.menu.as_ref().is_some_and(|menu| menu.keyboard);
        let app_row = self.dock_motion.menu.as_ref().and_then(|menu| {
            menu.app_rows.get(id.as_ref()).map(|focus| (focus.clone(), menu.app_hover.as_ref() == Some(&id)))
        });
        let hover_id = id.clone();
        Button::new(id).cursor_pointer()
            .when_some(first_row, |button, focus| button.track_focus(focus))
            .when_some(app_row.as_ref(), |button, (focus, _)| {
                button.track_focus(focus).on_hover(cx.listener(move |app, hovered, _, cx| {
                    if let Some(menu) = app.dock_motion.menu.as_mut() {
                        if *hovered {
                            menu.app_hover = Some(hover_id.clone());
                        } else if menu.app_hover.as_ref() == Some(&hover_id) {
                            menu.app_hover = None;
                        }
                        cx.notify();
                    }
                }))
            })
            .focus_ring(keyboard)
            .ghost()
            .when_some(danger, |button, (tint, text)| {
                button.custom(ButtonCustomVariant::new(cx).color(tint).hover(tint).active(tint).foreground(text))
            })
            .w_full()
            .min_h(px(if detail.is_some() { 53. } else { 36. }))
            .h_auto().py(px(7.))
            .px(px(10.))
            .justify_start()
            .accessibility_label(accessible)
            .disabled(!enabled)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(15.))
                            .line_height(px(22.5))
                            .when_some(tone, |row, text| row.text_color(text).font_weight(gpui::FontWeight::BOLD))
                            .child(glyph.size(px(14.)).text_color(tone.unwrap_or(p.muted)))
                            .child(div().flex_1().truncate().child(label))
                            .children(app_row.map(|(focus, hovered)| AppMenuDot {
                                focus, hovered, lite: self.lite_mode(),
                                color: p.appearance.color("--accent-solid").unwrap_or(p.accent),
                            }))
                            .children(side.map(|side| {
                                div()
                                    .when(move_link, |hint| hint.max_w(px(110.)).truncate().text_size(px(13.)))
                                    .when(!move_link, |hint| hint
                                        .when(side != "✓", |hint| hint.rounded(px(4.)).border_1().border_color(p.line))
                                        .font_family(crate::theme::CODE_FONT).px(px(4.)).text_size(px(11.)))
                                    .text_color(p.muted)
                                    .child(side.to_owned())
                            })),
                    )
                    .children(detail.map(|detail| {
                        div()
                            .pl(px(23.))
                            .whitespace_normal()
                            .text_size(px(13.))
                            .line_height(px(17.))
                            .text_color(tone.unwrap_or(p.muted))
                            .child(tr(detail))
                    })),
            )
    }

    pub(super) fn menu_separator(&self) -> gpui::Div {
        div().mx(px(4.)).my(px(4.)).h(px(1.)).bg(self.palette.line)
    }

    fn app_menu(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .child(self.chrome_menu_row(
                "Back to Start",
                IconName::House,
                None,
                None,
                true,
                cx,
                Self::show_start,
            ))
            .when(self.store.selected().is_some_and(|session| session.kind == Some(SessionKind::Commander)), |menu| {
                menu.child(self.chrome_menu_row(
                    "Commander log", IconName::FileText, None, None, self.can_write(), cx,
                    Self::open_commander_log,
                ))
            })
            .child(self.chrome_menu_row(
                "Settings",
                IconName::Settings,
                None,
                None,
                true,
                cx,
                Self::open_settings,
            ))
            .child(self.chrome_menu_row(
                "Bubble mode",
                IconName::Circle,
                None,
                None,
                self.can_write(),
                cx,
                |app, _, _| {
                    app.request(ClientMessage::BubbleMode);
                },
            ))
            .child(self.menu_separator().mx(px(9.)))
            .child(self.chrome_menu_row(
                "Quit tarcsweb…",
                IconName::Power,
                None,
                None,
                true,
                cx,
                |app, window, cx| {
                    app.confirm_quit(window, cx);
                },
            ))
            .into_any_element()
    }

    fn open_commander_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.request(ClientMessage::CommanderLogRead) {
            return;
        }
        let desktop = cx.weak_entity();
        use gpui_component::WindowExt as _;
        window.open_dialog(cx, move |dialog, window, cx| {
            let rows = desktop.upgrade().and_then(|app| {
                app.read(cx).dock_motion.commander_log.as_ref().map(|entries| {
                    entries.iter().rev().map(|entry| entry.text.clone()).collect::<Vec<_>>()
                })
            });
            dialog.title(tr("Commander log")).width(px(760.).min(window.viewport_size().width - px(32.)))
                .child(div().id("dock-commander-log").role(Role::Document).aria_label(tr("Commander log"))
                    .max_h((window.viewport_size().height - px(160.)).max(px(100.)))
                    .overflow_y_scroll().flex().flex_col().gap(px(8.))
                    .children(match rows {
                        None => vec![tr("Loading Commander log…").to_owned()],
                        Some(rows) if rows.is_empty() => vec![tr("The Commander log is empty.").to_owned()],
                        Some(rows) => rows,
                    }.into_iter().map(|text| div().whitespace_normal().child(text))))
        });
    }

    fn folder_menu(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let keyboard = self.dock_motion.menu.as_ref().is_some_and(|menu| menu.keyboard);
        let selected = self.store.current.as_deref();
        let sessions = self.numbered_tabs();
        let (working, rest): (Vec<_>, Vec<_>) = sessions.iter().copied().enumerate().partition(|(_, session)| {
            !session.needs_you && session.state != DockState::Waiting
                && (session.background || session.state == DockState::Working)
        });
        let mut groups = std::collections::HashMap::<&str, Vec<_>>::new();
        for &session in &sessions {
            groups.entry(folder_path(session)).or_default().push(session);
        }
        let current_folder = self.store.selected().map(folder_path);
        let busy = |s: &&crate::protocol::SessionSummary| {
            s.background || s.needs_you || matches!(s.state, DockState::Working | DockState::Waiting)
        };
        let mut folders: Vec<_> = groups.iter().collect();
        folders.sort_by_cached_key(|(folder, rows)| (
            Some(**folder) != current_folder,
            !rows.iter().any(busy),
            std::cmp::Reverse(rows.iter().map(|s| s.last_active).max()),
            **folder,
        ));
        let mut recent = std::collections::HashMap::<&str, f64>::new();
        for session in self.store.past.iter().filter(|session| !session.archived) {
            if !groups.contains_key(session.cwd.as_str()) {
                let last = recent.entry(&session.cwd).or_default();
                *last = last.max(session.last_modified);
            }
        }
        let mut recent: Vec<_> = recent.into_iter().collect();
        recent.sort_by(|(a, a_time), (b, b_time)| b_time.total_cmp(a_time).then_with(|| a.cmp(b)));
        let heading = |title| div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(p.muted).child(tr(title));
        let folder_row = |path: &str, status: String, live: bool, needs: bool| {
            let current = current_folder == Some(path);
            let home = self.store.home.as_str();
            let name = if path.is_empty() { tr("home") } else { basename(path) }.to_owned();
            let shown_path = if path == home {
                "~".to_owned()
            } else if let Some(rest) = path.strip_prefix(home).filter(|rest| !home.is_empty() && rest.starts_with('/')) {
                format!("~{rest}")
            } else {
                path.to_owned()
            };
            let path = path.to_owned();
            Button::new(path.clone()).cursor_pointer().focus_ring(keyboard).ghost().w_full().h(px(36.)).px(px(10.)).justify_start()
                .when_some(self.dock_motion.menu.as_ref().and_then(|menu| menu.folder_root_focus.as_ref())
                    .filter(|(selected, _)| selected == &path).map(|(_, focus)| focus),
                    |button, focus| button.track_focus(focus))
                .accessibility_label(trf("{name} folder, {status}", &[("name", &name), ("status", &status)]))
                .child(div().flex().items_center().gap(px(10.)).w_full().min_w_0()
                    .child(chrome_icon(IconName::Folder).size(px(14.)).text_color(p.muted))
                    .child(div().max_w(gpui::relative(0.48)).truncate().font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_size(px(15.)).child(name))
                    .child(div().flex_1().min_w_0().truncate().font_family(crate::theme::CODE_FONT)
                        .text_size(px(12.)).text_color(p.muted).child(shown_path))
                    .child(div().flex_none().flex().items_center().gap(px(6.))
                        .text_size(px(13.)).text_color(if needs { p.accent_text } else { p.muted })
                        .when(live, |row| row.child(super::chrome_led(14.)))
                        .child(status))
                    .child(div().w(px(12.)).flex_none().text_color(p.accent_text)
                        .when(current, |row| row.child(chrome_icon(IconName::Check).size(px(12.))))))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.show_folder_menu_page(Some(path.clone()), window, cx);
                }))
        };
        let split = !working.is_empty() && !rest.is_empty();
        let rows = working.into_iter().map(Some)
            .chain(split.then_some(None))
            .chain(rest.into_iter().map(Some));
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(!sessions.is_empty(), |menu| menu.child(heading("Active")))
            .children(rows.enumerate().map(|(order, entry)| {
                let Some((index, session)) = entry else {
                    return div().mx(px(12.)).my(px(2.)).h(px(14.)).flex().items_center().gap(px(8.))
                        .child(div().flex_1().h(px(1.)).bg(p.line))
                        .child(div().size(px(4.)).rounded_full().bg(p.muted))
                        .child(div().flex_1().h(px(1.)).bg(p.line)).into_any_element();
                };
                let id = session.id.clone();
                let folder = basename(folder_path(session));
                let same_folder = current_folder == Some(folder_path(session));
                let current = selected == Some(id.as_str());
                let done = session.state == DockState::Done && !session.needs_you;
                let green = p.appearance.color("--green").unwrap_or(p.muted);
                let status = if session.needs_you || session.state == DockState::Waiting {
                    tr("needs you").to_owned()
                } else if session.state == DockState::Working {
                    tr("working").to_owned()
                } else if session.state == DockState::Done {
                    trf("done · {time}", &[("time", &relative_activity(session.done_at as i64))])
                } else if session.background {
                    tr("agents running").to_owned()
                } else {
                    relative_activity(session.last_active)
                };
                let row = Button::new(id.clone()).cursor_pointer()
                    .when_some(
                        self.dock_motion.menu.as_ref().and_then(|menu| {
                            (order == 0).then(|| menu.first_row.as_ref()).flatten()
                        }),
                        |button, focus| button.track_focus(focus),
                    )
                    .focus_ring(keyboard)
                    .ghost()
                    .w_full()
                    .h(px(36.))
                    .px(px(10.))
                    .justify_start()
                    .accessibility_label(if index < 9 {
                        format!("{}, {folder}, {status}, Alt+{}", session.name, index + 1)
                    } else {
                        format!("{}, {folder}, {status}", session.name)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().relative().child(self.status_dot(session).mx(px(5.5))).when(done, |tile| tile.child(
                                div().absolute().bottom(px(-3.)).right(px(-3.)).size(px(11.))
                                    .flex().items_center().justify_center().rounded_full()
                                    .bg(green).text_color(p.surface)
                                    .child(chrome_icon(IconName::Check).size(px(8.))),
                            )))
                            // Web `.fn` 48% and `.ff` 28% caps; the title gives way first so status and keycap stay whole.
                            .child(
                                div()
                                    .flex_shrink_1()
                                    .min_w_0()
                                    .max_w(gpui::relative(0.48))
                                    .truncate()
                                    .child(session.name.clone()),
                            )
                            .when(!same_folder, |row| row.child(
                                div()
                                    .flex_shrink_1()
                                    .min_w(px(40.))
                                    .max_w(gpui::relative(0.28))
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(p.muted)
                                    .child(folder.to_owned()),
                            ))
                            .child(
                                div()
                                    .flex_none()
                                    .ml_auto()
                                    .text_size(px(12.))
                                    .text_color(if session.needs_you {
                                        p.accent_text
                                    } else if done {
                                        green
                                    } else {
                                        p.muted
                                    })
                                    .when(done, |label| label.font_weight(gpui::FontWeight::SEMIBOLD))
                                    .child(status),
                            )
                            .child(
                                div()
                                    .w(px(18.))
                                    .flex_none()
                                    .text_center()
                                    .font_family(crate::theme::CODE_FONT)
                                    .text_size(px(11.))
                                    .when(index < 9, |key| {
                                        key.border_1()
                                            .border_color(p.line)
                                            .rounded(px(5.))
                                            .child((index + 1).to_string())
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(12.))
                                    .flex_none()
                                    .text_color(p.accent_text)
                                    .when(current, |check| check.child("✓")),
                            ),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.close_chrome_menu(window, cx);
                        app.open_session(id.clone(), window, cx);
                    }));
                self.folder_session_interactions(row, session, true, window, cx)
            }))
            .when(!folders.is_empty(), |menu| menu.child(heading("Folders")))
            .children(folders.into_iter().map(|(folder, rows)| {
                let needs = rows.iter().any(|s| s.needs_you || s.state == DockState::Waiting);
                let working = rows.iter().any(|s| s.state == DockState::Working);
                let background = rows.iter().any(|s| s.background);
                let status = if needs { tr("needs you").to_owned() } else if working {
                    tr("working").to_owned()
                } else if background {
                    tr("agents running").to_owned()
                } else {
                    trf(if rows.len() == 1 { "{n} open##singular" } else { "{n} open" }, &[("n", &rows.len())])
                };
                folder_row(folder, status, working || background, needs)
            }))
            .when(!recent.is_empty(), |menu| menu.child(heading("Recent")))
            .children(recent.into_iter().take(3).map(|(folder, at)| folder_row(folder, relative_activity(at as i64), false, false)))
            .into_any_element()
    }

    fn folder_menu_page(&self, path: &str, window: &Window, cx: &Context<Self>) -> (AnyElement, Option<AnyElement>) {
        let p = self.palette;
        let sessions = self.numbered_tabs();
        let open = sessions.iter().copied().filter(|session| folder_path(session) == path);
        let mut recent: Vec<_> = self.store.past.iter().filter(|session| {
            !session.archived && session.cwd == path && !sessions.iter().any(|live| live.id == session.id)
        }).collect();
        recent.sort_by(|a, b| b.last_modified.total_cmp(&a.last_modified));
        let heading = |label| div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(p.muted).child(tr(label));
        let folder = path.to_owned();
        let first = self.dock_motion.menu.as_ref().and_then(|menu| menu.first_row.as_ref());
        let last = self.dock_motion.menu.as_ref().and_then(|menu| menu.last_row.as_ref());
        let content = div().flex().flex_col().gap(px(2.))
            .child(Button::new("folder-menu-back").cursor_pointer().ghost().w_full().h(px(36.)).justify_start()
                .when_some(first, |button, focus| button.track_focus(focus))
                .icon(chrome_icon(IconName::ChevronLeft))
                .label(basename(path).to_owned())
                .accessibility_label(tr("Back to folders"))
                .on_click(cx.listener(|app, _, window, cx| app.show_folder_menu_page(None, window, cx))))
            .children(open.map(|session| {
                let id = session.id.clone();
                let row = Button::new(id.clone()).cursor_pointer().ghost().w_full().h(px(36.)).px(px(10.)).justify_start()
                    .accessibility_label(session.name.clone())
                    .child(self.status_dot(session))
                    .child(div().flex_1().min_w_0().truncate().child(session.name.clone()))
                    .when(self.is_selected(&id), |row| row.icon(chrome_icon(IconName::Check)))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.close_chrome_menu(window, cx);
                        app.open_session(id.clone(), window, cx);
                    }));
                self.folder_session_interactions(row, session, false, window, cx)
            }))
            .when(!recent.is_empty(), |menu| menu.child(heading("Recent sessions")))
            .children(recent.iter().take(5).map(|session| {
                let id = session.id.clone();
                Button::new(id.clone()).cursor_pointer().ghost().w_full().h(px(36.)).px(px(10.)).justify_start()
                    .icon(chrome_icon(IconName::Clock))
                    .accessibility_label(trf("Reopen {name}", &[("name", &session.name)]))
                    .child(div().min_w_0().truncate().child(session.name.clone()))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.close_chrome_menu(window, cx);
                        app.open_session(id.clone(), window, cx);
                    }))
            }))
            .child(self.menu_separator())
            .child(self.chrome_menu_row("New session here", IconName::Plus, None, None, self.can_write(), cx,
                move |app, _, cx| { app.open_folder(folder.clone()); cx.notify(); })
                .when_some(last.filter(|_| recent.len() <= 5), |button, focus| button.track_focus(focus)))
            .into_any_element();
        let footer = (recent.len() > 5).then(|| {
            let path = path.to_owned();
            div().flex_none().border_t_1().border_color(p.line).pt(px(4.))
                .child(self.chrome_menu_text_row(trf("All {n} sessions…", &[("n", &recent.len())]), IconName::Menu,
                    true, cx, move |app, window, cx| app.open_folder_switcher(path.clone(), window, cx))
                    .when_some(last, |button, focus| button.track_focus(focus)))
                .into_any_element()
        });
        (content, footer)
    }

    fn folder_session_interactions(
        &self,
        row: Button,
        session: &SessionSummary,
        reorder: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = session.id.clone();
        let action_id = id.clone();
        let pinned = self.panel_ui.pinned.contains(&id);
        div().id((ElementId::from("folder-session-row"), gpui::SharedString::from(id.clone())))
            .flex().flex_col().child(row)
            .on_aux_click(cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                let gpui::ClickEvent::Mouse(mouse) = event else { return };
                match mouse.up.button {
                    gpui::MouseButton::Right => {
                        if let Some(menu) = &mut app.dock_motion.menu {
                            let open = menu.folder_color.as_ref().is_some_and(|(id, _)| id == &action_id);
                            menu.folder_color = (!open).then(|| (action_id.clone(), mouse.up.position));
                            menu.folder_color_bounds.set(None);
                            cx.notify();
                        }
                    }
                    gpui::MouseButton::Middle => app.close_session(action_id.clone(), window, cx),
                    _ => {}
                }
            }))
            .when_some(self.dock_motion.menu.as_ref().filter(|_| reorder && !pinned && self.stress.is_none()), |row, menu| {
                let preview = menu.reorder.clone();
                let working = !session.needs_you && session.state != DockState::Waiting
                    && (session.state == DockState::Working || session.background);
                let motion = !self.lite_mode() && !cx.reduce_motion() && window.is_visible();
                let shift = preview.shift(&id, working, motion, window);
                let drag = preview.drag(id.clone(), session.name.clone().into(), self.palette);
                row.relative().top(shift).cursor_grab()
                    .when(preview.is_source(&id), |row| row.opacity(0.))
                    .child(gpui::canvas(move |bounds, _, _| preview.row_bounds(&id, working, bounds, shift),
                        |_, _, _, _| {}).absolute().inset_0())
                    .on_drag(drag, |drag, _, window, cx| {
                        drag.preview.update(drag, window.mouse_position());
                        cx.new(|_| drag.clone())
                    })
            })
            .into_any_element()
    }
}

pub(super) fn relative_activity(timestamp: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    crate::panels::relative_session_time(timestamp, now)
}
