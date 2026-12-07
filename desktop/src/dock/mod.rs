mod appearance;
mod arrange;
pub(crate) mod led;
mod link;
mod menu;
mod morph;
mod popover;
pub(crate) mod runbar;
mod subsession;
pub(crate) use appearance::{CardDrag, CardEdge, CardPlacement, DockLayout};
pub(crate) use link::LinkReveal;
pub(crate) use morph::{DockBounds, DockFlight, DockItem};
pub(crate) use popover::{ChromeMenu, DockMotion, chrome_ease, css_ease, css_out, menu_bottom_fade};
pub(crate) use subsession::bind_keys as bind_subsession_keys;

use crate::{
    i18n::{tr, trf},
    protocol::{AgentState, ClientMessage, DockState, SessionKind, SessionSummary},
    shell::Desktop,
    theme::{Palette, TypeRole},
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, BoxShadow, Context, ElementId, Hsla,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Pixels, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, point, prelude::FluentBuilder,
    px, rgb,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::{collections::BTreeMap, path::Path};

gpui_kit_assets::icon_assets!(
    ChromeIcons,
    [
        ArrowUpDown,
        Archive,
        Bell,
        Bot,
        Camera,
        CircleQuestionMark,
        Circle,
        CircleDot,
        Clock,
        Contrast,
        Film,
        Files,
        FolderPlus,
        Grid3x3,
        GitBranch,
        Github,
        House,
        LayoutGrid,
        Monitor,
        Play,
        PanelTop,
        Pencil,
        Phone,
        Pin,
        Power,
        Scan,
        Smartphone,
        SquarePlus,
        Sparkles,
        Terminal,
        Trash,
        User,
        TextAlignStart
    ]
);

pub(crate) fn chrome_icon(icon: IconName) -> gpui_component::Icon {
    use gpui::AssetSource as _;
    match ChromeIcons.load(&icon.path()) {
        Ok(Some(bytes)) => gpui_component::Icon::empty().data(&bytes),
        _ => gpui_component::Icon::new(icon),
    }
}

pub(crate) fn path_icon(view_box: u8, path: &str) -> gpui_component::Icon {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {view_box} {view_box}"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#);
    gpui_component::Icon::empty().data(svg.as_bytes())
}

fn folder_icon() -> gpui_component::Icon {
    path_icon(16, "M1.8 4.2c0-.7.5-1.2 1.2-1.2h3l1.5 1.6h5.5c.7 0 1.2.5 1.2 1.2v6.2c0 .7-.5 1.2-1.2 1.2H3c-.7 0-1.2-.5-1.2-1.2z").size(px(14.))
}
fn commander_icon() -> gpui_component::Icon {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><circle cx="7" cy="7" r="2"/><path d="M7 5V1.8M8.7 8l2.8 1.6M5.3 8 2.5 9.6"/><circle cx="7" cy="1.6" r=".6"/><circle cx="11.9" cy="9.9" r=".6"/><circle cx="2.1" cy="9.9" r=".6"/></svg>"#;
    gpui_component::Icon::empty().data(svg.as_bytes())
}

pub(crate) fn chrome_led(size: f32) -> gpui::Div {
    let dot = size * 0.13;
    let gap = size * 0.12;
    div().size(px(size)).flex_none().rounded(px(size * 0.18)).bg(rgb(0x302d28))
        .flex().flex_col().justify_center().items_center().gap(px(gap))
        .children((0..3).map(|row| div().flex().gap(px(gap)).children(
            (0..3).map(move |column| div().size(px(dot)).rounded_full().bg(
                rgb(0xeab951).opacity(if (row + column) % 2 == 0 { 1. } else { 0.38 })
            )),
        )))
}

// Each step redraws the whole window, so the 1.2 s breath uses three coarse steps (measured: 10 steps/s cost ~20% of a core).
pub(crate) const PULSE_STEP_MS: u64 = 400;
/// Dot opacity, glow spread and glow opacity per step; wider glows render square at this size.
const PULSE: [(f32, f32, f32); 3] = [(1., 2., 0.4), (0.7, 0., 0.), (0.4, 0., 0.)];

#[derive(Default)]
struct PulseClock {
    start: Option<std::time::Instant>,
    ticks: std::collections::HashMap<gpui::WindowId, (std::time::Instant, gpui::Task<()>)>,
    /// Views that drew a live pulse, each with its next step; a tick notifies only the views due.
    views: std::collections::HashMap<gpui::WindowId, std::collections::HashMap<gpui::EntityId, std::time::Instant>>,
    ticked: std::collections::HashSet<gpui::WindowId>,
    /// The window's root view: every pulse view sits under it, so it re-renders with them unnotified.
    roots: std::collections::HashSet<gpui::EntityId>,
}

impl gpui::Global for PulseClock {}

/// The shared pulse step. Each window keeps one redraw in flight, armed only while a live pulse renders.
pub(crate) fn pulse_step(window: &mut Window, cx: &mut App, period_ms: u64) -> u64 {
    let clock = cx.default_global::<PulseClock>();
    let start = *clock.start.get_or_insert_with(std::time::Instant::now);
    let now = std::time::Instant::now();
    let step = (now.duration_since(start).as_millis() / u128::from(period_ms)) as u64;
    let next = start + std::time::Duration::from_millis((step + 1) * period_ms);
    redraw_at(window, cx, next);
    step
}

pub(crate) fn redraw_at(window: &mut Window, cx: &mut App, next: std::time::Instant) {
    let id = window.window_handle().window_id();
    let view = window.current_view();
    let clock = cx.default_global::<PulseClock>();
    let due = clock.views.entry(id).or_default().entry(view).or_insert(next);
    *due = (*due).min(next);
    arm_pulse(window, cx, id);
}

fn arm_pulse(window: &mut Window, cx: &mut App, id: gpui::WindowId) {
    let clock = cx.default_global::<PulseClock>();
    let Some(next) = clock.views.get(&id).and_then(|views| views.values().min().copied()) else {
        return;
    };
    if clock.ticks.get(&id).is_some_and(|(deadline, _)| *deadline <= next) {
        return;
    }
    let wait = next.saturating_duration_since(std::time::Instant::now());
    let tick = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(wait).await;
        cx.update(|window, cx| {
            let clock = cx.default_global::<PulseClock>();
            clock.ticks.remove(&id);
            let now = std::time::Instant::now() + std::time::Duration::from_millis(1);
            let views = clock.views.entry(id).or_default();
            let due: Vec<_> = views.iter().filter(|(_, at)| **at <= now).map(|(view, _)| *view).collect();
            views.retain(|_, at| *at > now);
            let (roots, due): (Vec<_>, Vec<_>) = due.into_iter().partition(|view| clock.roots.contains(view));
            if !due.is_empty() {
                clock.ticked.insert(id);
            } else if !roots.is_empty() {
                window.refresh();
            }
            for view in due {
                cx.notify(view);
            }
            arm_pulse(window, cx, id);
        })
        .ok();
    });
    cx.default_global::<PulseClock>().ticks.insert(id, (next, tick));
}

/// Marks `view` as a window root, which pulse ticks redraw through its descendants instead of notifying it.
pub(crate) fn pulse_root(view: gpui::EntityId, cx: &mut App) {
    cx.default_global::<PulseClock>().roots.insert(view);
}

/// Lets the next frame replay cached parts, for a view that redraws alone (the grid glow).
pub(crate) fn mark_clock_frame(window: &Window, cx: &mut App) {
    cx.default_global::<PulseClock>().ticked.insert(window.window_handle().window_id());
}

/// True once per pulse tick: the frame it wakes was asked for by the clock.
pub(crate) fn take_pulse_tick(window: &Window, cx: &mut App) -> bool {
    cx.default_global::<PulseClock>().ticked.remove(&window.window_handle().window_id())
}

/// The work indicator: a 7 px dot that glows, then dims, in a 1.2 s loop while work runs.
#[derive(IntoElement)]
pub(crate) struct WorkPulse {
    color: Hsla,
    live: bool,
}

impl gpui::RenderOnce for WorkPulse {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let dot = div().flex_none().size(px(7.)).rounded_full();
        if !self.live || cx.reduce_motion() {
            return dot.bg(self.color);
        }
        let step = pulse_step(window, cx, PULSE_STEP_MS);
        let (opacity, spread, ripple) = PULSE[(step % PULSE.len() as u64) as usize];
        dot.bg(self.color.opacity(opacity)).shadow(vec![BoxShadow {
            color: self.color.opacity(ripple),
            offset: point(px(0.), px(0.)),
            blur_radius: px(1.5),
            spread_radius: px(spread),
            inset: false,
        }])
    }
}

impl Desktop {
    /// Still under Lite, while hidden or offline; `WorkPulse` also stills itself under reduced motion.
    pub(crate) fn work_pulse(&self, color: Hsla) -> WorkPulse {
        WorkPulse {
            color,
            live: self.window_visible && !self.lite_mode() && self.store.connected(),
        }
    }
}

pub(crate) fn coral_halo(p: Palette) -> BoxShadow {
    BoxShadow {
        color: p.accent.opacity(0.1),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(4.),
        inset: false,
    }
}

#[derive(Clone)]
struct DraggedTab {
    id: String,
    title: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::ActiveTheme as _;
        div()
            .rounded(px(8.))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .border_1()
            .border_color(cx.theme().border)
            .px(px(9.))
            .py(px(5.))
            .max_w(px(240.))
            .truncate()
            .child(self.title.clone())
    }
}

impl Desktop {
    /// The running morph when it lands in the top dock (`top`) or in the sidebar.
    pub(crate) fn dock_flight_to(&self, top: bool) -> Option<&DockFlight> {
        self.dock_flight().filter(|flight| flight.to_top() == top)
    }

    /// A shared control flies in while its layout is the morph's target, and is measured otherwise.
    pub(crate) fn place_dock_control(&self, top: bool, key: DockItem, child: impl IntoElement) -> AnyElement {
        match self.dock_flight_to(top) {
            Some(flight) => flight.place(key, child),
            None if top => self.top_dock_bounds.measure(key, child),
            None => self.side_dock_bounds.measure(key, child),
        }
    }

    pub(super) fn toggle_dock_trigger(
        &mut self,
        kind: ChromeMenu,
        anchor: gpui::Point<Pixels>,
        focus: gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        focus.focus(window, cx);
        self.toggle_chrome_menu(kind.clone(), anchor, window, cx);
        self.dock_menu_focus = self.dock_motion.menu_open(&kind).then_some((kind, focus));
    }

    pub(crate) fn restore_dock_menu_trigger(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chrome_menu_capture_state().is_none()
            && let Some((_, focus)) = self.dock_menu_focus.take()
            && !crate::shell::modal_open(window, cx)
        {
            focus.focus(window, cx);
        }
    }

    pub(crate) fn render_dock(
        &self,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.store.selected();
        let narrow = window.viewport_size().width < px(720.);
        let compact = narrow && selected.is_some_and(|session| session.kind != Some(SessionKind::Commander));
        let path = selected.map(folder_path);
        let folder = path.map_or(tr("Sessions"), basename);
        let fixed = 370. + 96. + if width >= px(685.) { 34. } else { 0. };
        let fit = (1. + ((f32::from(width) - fixed - 170.) / 96.).floor()).clamp(3., 9.) as usize;
        let tab_ids = if narrow {
            selected.into_iter().filter(|session| session.kind != Some(SessionKind::Commander)).collect()
        } else {
            self.fitted_tabs(fit)
        };
        let others = tab_ids.iter().filter(|session| !self.is_selected(&session.id)).count();
        let name_max = if others == 0 { 128. } else {
            ((f32::from(width) - fixed - 170.) / others as f32 - 40.).floor().clamp(56., 128.)
        };
        let p = self.palette;
        let focused_tab = window.last_input_was_keyboard().then(|| {
            tab_ids.iter().find(|session| self.dock_tab_focus.get(&session.id)
                .is_some_and(|focus| focus.contains_focused(window, cx)))
        }).flatten().map(|session| session.id.as_str());
        let tab_menu = self.dock_motion.tab_menu_id();
        let reveal_tabs = focused_tab.is_some() || tab_ids.iter().any(|session| tab_menu == Some(session.id.as_str()));
        let (opacity, expansion, animating) = if reveal_tabs {
            (1., 1., false)
        } else if cx.reduce_motion() || self.lite_mode() || !window.is_visible() {
            let expanded = f32::from(self.dock_motion.hover.is_some_and(|(_, _, open)| open));
            (expanded, expanded, false)
        } else {
            self.dock_motion.hover_values()
        };
        if animating && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        if !cx.reduce_motion()
            && self
                .dock_motion
                .close_hover
                .as_ref()
                .is_some_and(|(_, start, _)| {
                    start.elapsed() < std::time::Duration::from_millis(120)
                })
        {
            window.request_animation_frame();
        }
        let measured = &self.top_dock_bounds;
        measured.clear();
        let dock = div()
            .id("dock")
            .max_w(width)
            .min_w_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(11.))
            .bg(self.palette.surface)
            .border_1()
            .border_color(self.palette.line)
            .on_hover(cx.listener(|app, hover, _, cx| app.dock_motion.hover_dock(*hover, cx)))
            .child({
                let chip = Button::new("folders").cursor_pointer()
                    .track_focus(DockLayout::Top.folder_focus(self))
                    .ghost()
                    .small()
                    .h(px(28.))
                    .pl(px(9.))
                    .pr(px(11.))
                    .child(folder_icon().text_color(p.ink))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .children((window.viewport_size().width >= px(400.) || !compact).then(|| {
                                div().max_w(px(if compact { 72. } else { 160. })).truncate().child(folder.to_owned())
                            }))
                            .child(self.chrome_chevron(ChromeMenu::Folders, 200, 12., cx))
                            .children(self.folder_attention_badge())
                            .children(self.folder_done_badge()),
                    )
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .accessibility_label(format!("{}, {folder}", tr("Sessions by folder")))
                    .when_some(
                        path.and_then(|path| self.folder_color(path)),
                        |button, tint| button.text_color(tint).bg(tint.opacity(0.12)),
                    )
                    .when(self.dock_motion.menu_open(&ChromeMenu::Folders), |button| {
                        button.bg(p.soft)
                    })
                    .on_click(cx.listener(|app, _, window, cx| {
                        let Some(anchor) = app.dock_motion.folder_menu_anchor(DockLayout::Top) else {
                            return;
                        };
                        app.toggle_dock_trigger(
                            ChromeMenu::Folders,
                            anchor,
                            DockLayout::Top.folder_focus(app).clone(),
                            window,
                            cx,
                        );
                    }));
                let chip = if let Some(path) = path {
                    chip.context_menu(Self::folder_color_menu(path.to_owned(), cx.weak_entity()))
                        .into_any_element()
                } else {
                    chip.into_any_element()
                };
                self.place_dock_control(
                    true,
                    DockItem::Folder,
                    self.dock_motion.measure_chrome_trigger(ChromeMenu::Folders, chip),
                )
            })
            .child(div().mx(px(4.)).w(px(1.)).h(px(12.)).flex_none().bg(self.palette.line))
            .children(self.commander_control(false, cx))
            .child(
                div()
                    .id("dock-tabs")
                    .role(Role::TabList)
                    .aria_label(tr("Open sessions"))
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(2.))
                    // The scroll mask clips both axes; 4px of room keeps an editing tab's halo whole without moving the tabs.
                    .p(px(4.))
                    .m(px(-4.))
                    .when(!compact, |tabs| tabs.overflow_x_scroll())
                    .children(
                        tab_ids
                            .iter()
                            .map(|session| {
                                let keyboard_focus = focused_tab == Some(session.id.as_str());
                                self.render_tab(session, false, compact, opacity, expansion, name_max, keyboard_focus, cx)
                            }),
                    ),
            )
            .children(self.recent_clocks(if compact { 0 } else { fit.min(3).saturating_sub(tab_ids.len()) }, cx).into_iter().map(|(clock, session)| {
                clock.w_auto().h(px(28.)).px(px(8.5))
                    .when(expansion > 0., |button| button.child(Self::dock_hover_label(&session.name, opacity, expansion)))
                    .context_menu(self.recent_session_menu(session.id.clone(), cx))
            }))
            .children((!compact).then(|| self.place_dock_control(true, DockItem::All, self.all_sessions_button(&tab_ids, cx)
                .w_auto().h(px(28.)).px(px(9.))
                .when(expansion > 0., |button| button.child(Self::dock_hover_label(tr("All"), opacity, expansion))))))
            .children((!compact).then(||
                self.place_dock_control(true, DockItem::New, Button::new("new-session").cursor_pointer()
                    .ghost()
                    .small()
                    .accessibility_label(tr("New session"))
                    .h(px(28.)).px(px(9.))
                    .child(chrome_icon(IconName::Plus).size(px(14.)))
                    .when(expansion > 0., |button| button.child(Self::dock_hover_label(tr("New"), opacity, expansion)))
                    .text_color(p.muted)
                    .disabled(!self.store.connected() || self.stress.is_some())
                    .on_click(cx.listener(|app, _, window, cx| {
                        if let Some(cwd) = app.store.selected().map(|session| session.cwd.clone()) {
                            app.open_folder(cwd);
                            cx.notify();
                        } else {
                            app.open_all_folders(window, cx);
                        }
                    }))),
            ))
            .when(
                width >= px(685.)
                    && !selected.is_some_and(|s| s.kind == Some(SessionKind::Commander)),
                |dock| dock.child(self.place_dock_control(true, DockItem::Mode, self.dock_mode_button(false, cx)
                    .w_auto().h(px(28.)).px(px(9.))
                    .when(expansion > 0., |button| button.child(Self::dock_hover_label(tr("Sidebar"), opacity, expansion))))),
            );
        // Coming back from the sidebar, the box and tabs fade in under the flying controls.
        let morph_opacity = self.dock_flight_to(true).map(DockFlight::frame_opacity);
        let dock = if self.lite_mode() || cx.reduce_motion() {
            dock.into_any_element()
        } else {
            dock.with_animation(
                "dock-rise",
                Animation::new(std::time::Duration::from_millis(520)).with_easing(css_out),
                move |dock, progress| dock.opacity(morph_opacity.unwrap_or(progress)),
            )
            .into_any_element()
        };
        measured.measure(DockItem::Frame, dock)
    }

    pub(super) fn commander_control(&self, side: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let commander = self.store.roster.iter().find(|row| row.kind == Some(SessionKind::Commander));
        let enabled = self.store.settings.as_ref().and_then(|settings| settings.commander)
            .unwrap_or(commander.is_some());
        if !enabled {
            return None;
        }
        let id = commander.map(|row| row.id.clone());
        let connected = self.store.connected() && self.stress.is_none();
        let p = self.palette;
        let armed = id.as_ref().is_some_and(|id| self.dock_motion.tab_close_armed.as_ref() == Some(id));
        let select_id = id.clone();
        let middle_id = id.clone();
        let button = Button::new("commander-tab").cursor_pointer().ghost().small().tooltip(tr("Commander"))
            .size(px(if side { 36. } else { 28. }))
            .accessibility_label(commander.map_or_else(
                || tr("Open the Commander session").to_owned(),
                |row| trf("Commander, {state}", &[("state", &crate::state::dock_status(&row.state))]),
            ))
            .disabled(!connected)
            .child(div().relative().child(commander_icon().size(px(14.)))
                .when(commander.is_some_and(|row| row.needs_you), |icon| {
                    icon.child(div().absolute().top_0().right_0().size(px(5.)).rounded_full().bg(p.amber))
                }))
            .on_click(cx.listener(move |app, event, window, cx| {
                if let Some(id) = &select_id {
                    app.select_clicked(id.clone(), event, window, cx);
                } else {
                    app.request(ClientMessage::CommanderOpen { model: None, effort: None, speed: None, codex_agent_speed: None });
                }
                cx.notify();
            }));
        Some(div().id("commander-control").group("commander-control").relative().flex_none().child(button)
            .on_aux_click(cx.listener(move |app, event: &gpui::ClickEvent, _, cx| {
                if matches!(event, gpui::ClickEvent::Mouse(mouse) if mouse.up.button == gpui::MouseButton::Middle)
                    && let Some(id) = &middle_id
                {
                    app.close_tab_direct(id, cx);
                }
            }))
            .children(id.filter(|_| connected).map(|id| {
                Button::new("close-commander").cursor_pointer().ghost().xsmall().absolute().right_0().top_0()
                    .size(px(18.)).bg(p.surface).text_color(if armed { p.red } else { p.muted })
                    .icon(chrome_icon(IconName::Close).size(px(11.))).accessibility_label(tr("Close Commander"))
                    .when(!armed, |button| button.invisible().group_hover("commander-control", |button| button.visible()))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.close_tab_direct(&id, cx);
                    }))
            }))
            .children(armed.then(|| self.close_tab_tip()))
            .into_any_element())
    }

    fn close_tab_tip(&self) -> impl IntoElement {
        let p = self.palette;
        div().absolute().top(gpui::relative(1.)).right_0().child(gpui::deferred(
            gpui::anchored().anchor(gpui::Anchor::TopRight).offset(point(px(0.), px(8.)))
                .snap_to_window_with_margin(px(8.))
                .child(div().id("tab-close-confirmation").role(Role::Status)
                    .whitespace_nowrap().rounded(px(7.)).border_1().border_color(p.line)
                    .py(px(5.)).px(px(9.)).bg(p.surface).text_color(p.red)
                    .text_size(self.text_scale.size(TypeRole::Meta)).child(tr("Stop and close? Click again"))),
        ).with_priority(2))
    }

    /// The session's state in a 7 px slot: an LED while it works, needs you, failed or finished unread; else a dot.
    pub(super) fn status_dot(&self, session: &SessionSummary) -> gpui::Div {
        use led::LedPattern;
        let needs = session.needs_you || session.state == DockState::Waiting;
        let unread = !needs && session.state == DockState::Done && !self.is_selected(&session.id);
        let index = self.store.roster.iter().position(|s| s.id == session.id).unwrap_or(0);
        let pattern = led::captured("dock", index).unwrap_or(if needs {
            Some(LedPattern::Needs)
        } else if session.state == DockState::Working {
            Some(led::activity_of(session.activity.as_deref()))
        } else if session.background {
            Some(LedPattern::Delegating)
        } else if session.failed.is_some() {
            Some(LedPattern::Fault)
        } else {
            unread.then_some(LedPattern::Check)
        });
        if let Some(pattern) = pattern {
            let p = self.palette;
            let on = if pattern == LedPattern::Fault { p.red } else { p.accent };
            let live = self.window_visible && !self.lite_mode() && self.store.connected();
            return div().flex_none().child(
                led::Led::new(format!("dock-{}", session.id), pattern, on, p.faint.opacity(0.4), live).in_slot(7.),
            );
        }
        let dot = div().flex_none().size(px(7.)).rounded_full();
        if session.state == DockState::Done {
            dot.bg(self.palette.ink.blend(self.session_color(session).opacity(0.8)))
        } else {
            dot.bg(self.idle_tab_dot(session))
        }
    }

    pub(super) fn idle_tab_dot(&self, session: &SessionSummary) -> Hsla {
        self.palette
            .ink
            .blend(self.session_color(session).opacity(0.8))
            .opacity(0.55)
    }

    pub(super) fn session_tile(
        &self,
        session: &SessionSummary,
        background: Hsla,
        hover_background: Hsla,
    ) -> gpui::Div {
        let p = self.palette;
        let needs = session.needs_you || session.state == DockState::Waiting;
        let done = !needs && session.state == DockState::Done;
        let ring = |color| vec![BoxShadow::new(px(0.), px(0.), color).spread_radius(px(2.))];
        div().relative().flex_none().size(px(20.)).flex().items_center().justify_center()
            .child(self.status_dot(session))
            .when(needs, |tile| tile.child(
                div().absolute().right(px(-3.)).top(px(-3.)).size(px(7.)).rounded_full()
                    .bg(p.accent).shadow(ring(background))
                    .group_hover("session-tile-row", |dot| dot.shadow(ring(hover_background))),
            ))
            .when(done, |tile| tile.child(
                div().absolute().right(px(-4.)).bottom(px(-4.)).size(px(12.)).rounded_full()
                    .bg(p.appearance.color("--green").unwrap_or(p.muted)).text_color(p.surface)
                    .shadow(ring(background))
                    .group_hover("session-tile-row", |badge| badge.shadow(ring(hover_background)))
                    .flex().items_center().justify_center()
                    .child(chrome_icon(IconName::Check).size(px(8.))),
            ))
            .when_some(session.link_unread.filter(|n| *n > 0.), |tile, n| tile.child(
                div().absolute().left(px(-6.)).top(px(-5.)).min_w(px(13.)).h(px(13.)).px(px(3.)).rounded_full()
                    .bg(p.accent).text_color(p.surface).text_size(px(9.)).font_weight(gpui::FontWeight::BOLD)
                    .shadow(ring(background))
                    .group_hover("session-tile-row", |badge| badge.shadow(ring(hover_background)))
                    .flex().items_center().justify_center()
                    .child(if n > 9. { "9+".to_owned() } else { format!("{}", n as u32) }),
            ))
    }

    pub(super) fn folder_attention_badge(&self) -> Option<gpui::Div> {
        let current = self.store.selected().map(folder_path);
        let mut elsewhere = self
            .store
            .roster
            .iter()
            .filter(|s| Some(folder_path(s)) != current);
        let need = elsewhere
            .clone()
            .any(|s| s.needs_you || s.state == DockState::Waiting);
        let busy = elsewhere.any(|s| s.background || s.state == DockState::Working);
        (need || busy)
            .then(|| {
                div()
                    .id("folder-led")
                    .role(Role::Image)
                    .aria_label(tr(if need {
                        "Another folder needs you"
                    } else {
                        "Work is running in another folder"
                    }))
                    .p(px(4.5))
                    .child(if need {
                        div().size(px(7.)).rounded_full().bg(self.palette.amber).into_any_element()
                    } else {
                        self.work_pulse(self.palette.accent).into_any_element()
                    })
                    .into_any_element()
            })
            .map(|badge| div().flex_none().child(badge))
    }

    fn folder_done_badge(&self) -> Option<gpui::Div> {
        let count = self
            .store
            .roster
            .iter()
            .filter(|session| {
                !self.is_selected(&session.id)
                    && session.state == DockState::Done
                    && !session.needs_you
            })
            .count();
        let green = self
            .palette
            .appearance
            .color("--green")
            .unwrap_or(self.palette.muted);
        (count > 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .h(px(16.))
                .px(px(5.))
                .rounded_full()
                .bg(green)
                .text_color(self.palette.surface)
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(chrome_icon(IconName::Check).size(px(9.)))
                .child(count.to_string())
        })
    }

    pub(super) fn recent_clocks(&self, limit: usize, cx: &Context<Self>) -> Vec<(Button, &crate::protocol::PastSession)> {
        if limit == 0 {
            return Vec::new();
        }
        self.clock_sessions().take(limit).map(|session| {
            let id = session.id.clone();
            (
            Button::new((ElementId::from("recent-sessions"), SharedString::from(id.clone()))).cursor_pointer()
                .ghost()
                .small()
                .child(path_icon(14, "M7 2.2a4.8 4.8 0 1 0 0 9.6 4.8 4.8 0 0 0 0-9.6zM7 4.3v3l1.6 1").size(px(12.)))
                .text_color(self.palette.muted)
                .tooltip(session.name.clone())
                .accessibility_label(trf("Reopen {name}", &[("name", &session.name)]))
                .on_click(
                    cx.listener(move |app, _, window, cx| app.open_session(id.clone(), window, cx)),
                ),
            session,
            )
        }).collect()
    }

    pub(crate) fn recent_clock_session(&self) -> Option<&crate::protocol::PastSession> {
        self.dock_motion
            .last_closed
            .as_deref()
            .and_then(|id| self.clock_sessions().find(|session| session.id == id))
            .or_else(|| self.clock_sessions().next())
    }

    fn clock_sessions(&self) -> impl Iterator<Item = &crate::protocol::PastSession> {
        let folder = self.store.selected().map(|s| s.cwd.as_str());
        self.store.past.iter().filter(move |s| {
            folder == Some(s.cwd.as_str())
                && !s.archived
                && !self.store.roster.iter().any(|live| live.id == s.id)
                && !self.store.terminal.iter().any(|terminal| terminal.id == s.id)
        })
    }

    pub(super) fn all_sessions_button(
        &self,
        visible: &[&SessionSummary],
        cx: &Context<Self>,
    ) -> Button {
        let need = self
            .store
            .roster
            .iter()
            .any(|s| (s.needs_you || s.state == DockState::Waiting) && !visible.iter().any(|tab| tab.id == s.id));
        Button::new("all-sessions").cursor_pointer()
            .track_focus(&self.all_sessions_focus)
            .ghost()
            .small()
            .size(px(31.))
            .text_color(self.palette.muted)
            .tooltip(tr("All sessions"))
            .accessibility_label(tr("All sessions"))
            .child(
                div()
                    .relative()
                    .child(path_icon(13, "M2 3.5h9M2 6.5h9M2 9.5h6").size(px(13.)))
                    .when(need, |icon| {
                        icon.child(
                            div()
                                .absolute()
                            .top(px(-4.))
                            .right(px(-5.))
                                .size(px(6.))
                                .rounded_full()
                                .bg(rgb(0xf0bf4f)),
                        )
                    }),
            )
            .on_click(cx.listener(|app, _, window, cx| app.open_all_sessions(window, cx)))
    }

    pub(crate) fn open_all_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.all_sessions_focus.focus(window, cx);
        if let Some(folder) = self.store.selected().map(|s| folder_path(s).to_owned()) {
            self.open_folder_switcher(folder, window, cx);
        } else {
            self.open_palette(false, window, cx);
        }
    }

    fn dock_hover_label(label: &str, opacity: f32, expansion: f32) -> gpui::Div {
        div().when(expansion > 0., |text| text
            .ml(px(4. * expansion))
            .max_w(px((label.chars().count() as f32 * 11.).min(128.) * expansion))
            .min_w_0().truncate()
            .opacity(opacity).text_size(px(14.)).child(label.to_owned()))
    }

    pub(crate) fn visible_tabs(&self) -> Vec<&SessionSummary> {
        let folder = self.store.selected().map(folder_path);
        self.numbered_tabs().into_iter()
            .filter(|session| folder.is_none_or(|folder| {
                folder_path(session) == folder || self.panel_ui.pinned.contains(&session.id)
            }))
            .collect()
    }

    fn fitted_tabs(&self, fit: usize) -> Vec<&SessionSummary> {
        let mut tabs = self.visible_tabs();
        if tabs.len() > fit {
            let mut ranked = tabs.clone();
            ranked.sort_by_key(|session| (
                !self.is_selected(&session.id),
                !self.panel_ui.pinned.contains(&session.id),
                self.store.recent.iter().position(|id| id == &session.id).unwrap_or(usize::MAX),
            ));
            let keep = &ranked[..fit];
            tabs.retain(|session| keep.iter().any(|entry| entry.id == session.id));
        }
        tabs
    }

    pub(crate) fn numbered_tabs(&self) -> Vec<&SessionSummary> {
        let mut tabs: Vec<_> = self
            .store
            .tab_order
            .iter()
            .filter_map(|id| self.store.roster.iter().find(|session| &session.id == id))
            .filter(|session| session.kind != Some(SessionKind::Commander))
            .collect();
        tabs.sort_by_key(|session| {
            self.panel_ui
                .pinned
                .iter()
                .position(|id| id == &session.id)
                .unwrap_or(usize::MAX)
        });
        tabs
    }

    pub(crate) fn open_folder(&mut self, cwd: String) {
        if self.stress.is_none() {
            self.request(ClientMessage::Open {
                cwd,
                mode: None,
                model: None,
                effort: None,
                speed: None,
                codex_agent_speed: None,
                advisor: None,
            });
        }
    }

    pub(crate) fn new_session(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let chooser = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Choose a session folder").into()),
        });
        cx.spawn_in(window, async move |weak, cx| {
            let Ok(result) = chooser.await else { return };
            let _ = cx.update(|_, cx| {
                let _ = weak.update(cx, |app, cx| {
                    match result {
                        Ok(Some(paths)) => {
                            if let Some(cwd) = paths.first().and_then(|path| path.to_str()) {
                                app.open_folder(cwd.to_owned());
                            }
                        }
                        Err(_) => {
                            app.store.notice = Some(tr("The folder picker could not open.").into())
                        }
                        Ok(None) => {}
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(crate) fn render_tab_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.dock_open.then(|| {
            let mut groups: BTreeMap<&str, Vec<&SessionSummary>> = BTreeMap::new();
            let open = self
                .store
                .tab_order
                .iter()
                .filter_map(|id| self.store.roster.iter().find(|session| &session.id == id));
            for session in open.clone() {
                groups
                    .entry(self.picker_folder(session))
                    .or_default()
                    .push(session);
            }
            let current_folder = self.store.selected().map(folder_path);
            let active_order: std::collections::HashSet<_> = self.store.tab_order.iter().collect();
            let nested = self.nested_recent_ids();
            let mut recent: Vec<_> = self
                .store
                .past
                .iter()
                .filter(|session| {
                    !session.archived
                        && !active_order.contains(&session.id)
                        && !nested.contains(session.id.as_str())
                })
                .collect();
            recent.sort_by(|a, b| b.last_modified.total_cmp(&a.last_modified));
            let terminal: Vec<_> = self
                .store
                .terminal
                .iter()
                .filter(|session| {
                    !active_order.contains(&session.id)
                        && !self
                            .store
                            .past
                            .iter()
                            .any(|past| past.id == session.id && past.archived)
                })
                .collect();
            let desktop = cx.weak_entity();
            let folders = self
                .store
                .folders
                .iter()
                .take(30)
                .map(|folder| folder.path.clone())
                .collect::<Vec<_>>();
            div()
                .id("tab-picker")
                .role(Role::Group)
                .aria_label(tr("Sessions by folder"))
                .flex()
                .flex_col()
                .gap(px(4.))
                .overflow_y_scroll()
                .max_h(px(240.))
                .mx(px(12.))
                .my(px(6.))
                .p(px(6.))
                .rounded(px(12.))
                .bg(self.palette.surface)
                .border_1()
                .border_color(self.palette.line)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            self.arrange_trigger(false, cx),
                        )
                        .child(
                            Button::new("new-folder-session").cursor_pointer()
                                .small()
                                .ghost()
                                .icon(chrome_icon(IconName::FolderPlus))
                                .label(tr("New in folder"))
                                .disabled(self.stress.is_some() || !self.store.connected())
                                .dropdown_menu(move |mut menu, _, _| {
                                    let browse = desktop.clone();
                                    menu =
                                        menu.item(PopupMenuItem::new(tr("Choose folder…")).on_click(
                                            move |_, window, cx| {
                                                let _ = browse.update(cx, |app, cx| {
                                                    app.new_session(window, cx)
                                                });
                                            },
                                        ));
                                    for path in &folders {
                                        let cwd = path.clone();
                                        let desktop = desktop.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(basename(path).to_owned()).on_click(
                                                move |_, _, cx| {
                                                    let _ = desktop.update(cx, |app, cx| {
                                                        app.open_folder(cwd.clone());
                                                        app.dock_open = false;
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                        );
                                    }
                                    menu
                                }),
                        )
                        .child(
                            Button::new("refresh-recent").cursor_pointer()
                                .small()
                                .ghost()
                                .icon(IconName::RefreshCw)
                                .accessibility_label(tr("Refresh recent sessions"))
                                .disabled(!self.store.connected())
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.request(ClientMessage::ListPast { fresh: Some(true) });
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("dismiss-sessions").cursor_pointer()
                                .small()
                                .ghost()
                                .icon(IconName::Close)
                                .accessibility_label(tr("Close sessions list"))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.dock_open = false;
                                    cx.notify();
                                })),
                        ),
                )
                .map(|picker| {
                    picker
                        .children(groups.into_iter().map(|(folder, sessions)| {
                            self.render_folder_sessions(folder, sessions, None, cx)
                        }))
                        .when(!terminal.is_empty(), |picker| {
                            picker
                                .child(
                                    div()
                                        .id("terminal-sessions-heading")
                                        .role(Role::Heading)
                                        .aria_label(tr("In a terminal"))
                                        .text_size(px(12.))
                                        .text_color(self.palette.muted)
                                        .px(px(8.))
                                        .py(px(4.))
                                        .child(tr("In a terminal")),
                                )
                                .children(terminal.into_iter().map(|session| {
                                    let id = session.id.clone();
                                    let label = format!(
                                        "{} · {}",
                                        session
                                            .name
                                            .as_deref()
                                            .unwrap_or_else(|| basename(&session.cwd)),
                                        crate::state::dock_status(&session.state)
                                    );
                                    Button::new(format!("terminal-session-{id}")).cursor_pointer()
                                        .small()
                                        .ghost()
                                        .icon(chrome_icon(IconName::Terminal))
                                        .label(label)
                                        .disabled(!self.store.connected() || self.stress.is_some())
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.open_session(id.clone(), window, cx)
                                        }))
                                }))
                        })
                        .when(!recent.is_empty(), |picker| {
                            picker
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(self.palette.muted)
                                        .px(px(8.))
                                        .py(px(4.))
                                        .child(tr(if current_folder.is_some() {
                                            "Recently closed"
                                        } else {
                                            "Recent sessions"
                                        })),
                                )
                                .children(
                                    recent
                                        .into_iter()
                                        .take(20)
                                        .map(|session| self.render_recent(session, false, cx)),
                                )
                        })
                })
                .into_any_element()
        })
    }

    fn render_tab(
        &self,
        session: &SessionSummary,
        expanded: bool,
        compact: bool,
        opacity: f32,
        expansion: f32,
        name_max: f32,
        keyboard_focus: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = session.id.clone();
        let selected = self.is_selected(&id);
        let dot = if session.needs_you || session.state == DockState::Waiting {
            self.palette.amber
        } else if session.state == DockState::Working || session.background {
            self.palette.accent
        } else {
            self.idle_tab_dot(session)
        };
        let name: SharedString = session.name.clone().into();
        let running_agents = self.store.panels.get(&id).map_or(0, |panel| {
            panel
                .agents
                .iter()
                .filter(|agent| {
                    !agent.main && matches!(agent.state, AgentState::Running | AgentState::Waiting)
                })
                .count()
        });
        let status = crate::state::dock_status(&session.state);
        let drag_id = id.clone();
        let key_id = id.clone();
        let close_id = id.clone();
        let button_close_id = id.clone();
        let hover_id = id.clone();
        let menu_id = id.clone();
        let focus = (!expanded).then(|| self.dock_tab_focus.get(&id)).flatten();
        let bottom = std::rc::Rc::new(std::cell::Cell::new(px(39.)));
        let dragged = DraggedTab {
            id: id.clone(),
            title: name.clone(),
        };
        let pinned = self.panel_ui.pinned.contains(&id);
        let menu_open = !expanded && self.dock_motion.tab_menu_id() == Some(id.as_str());
        let armed = !expanded && self.dock_motion.tab_close_armed.as_deref() == Some(id.as_str());
        let editing = self.dock_motion.rename.as_ref()
            .filter(|rename| !expanded && rename.id == id && rename.spot == menu::RenameSpot::Tab)
            .map(|rename| rename.input.clone());
        let reorderable = self.stress.is_none() && !pinned && editing.is_none();
        let tile_background = if selected && editing.is_none() && !expanded {
            self.palette.fill
        } else if selected && expanded || editing.is_some() && !selected {
            self.palette.soft
        } else if expanded && session.needs_you {
            self.palette.surface.blend(self.palette.amber.opacity(0.10))
        } else {
            self.palette.surface
        };
        let accent = self.palette.accent;
        let close_opacity = self
            .dock_motion
            .close_hover
            .as_ref()
            .filter(|(tab, _, _)| tab == &id)
            .map_or(0., |(_, start, open)| {
                let time = if cx.reduce_motion() {
                    1.
                } else {
                    (start.elapsed().as_secs_f32() / 0.120).min(1.)
                };
                let progress = css_ease(time);
                if *open { progress } else { 1. - progress }
            });
        div()
            .id((
                ElementId::from(if expanded {
                    "session-picker-row"
                } else {
                    "session-tab"
                }),
                SharedString::from(id.clone()),
            ))
            .role(if expanded { Role::Button } else { Role::Tab })
            .group("session-tile-row")
            .aria_label(name.clone())
            .aria_description(if running_agents > 0 {
                format!("{status}, {}", trf("{n} agents", &[("n", &running_agents)]))
            } else {
                status.to_owned()
            })
            .aria_selected(selected)
            .focusable()
            .when_some(focus, |tab, focus| tab.track_focus(focus))
            .tab_stop(true)
            .relative()
            .when(!expanded, |tab| {
                let bottom = bottom.clone();
                tab.child(gpui::canvas(move |bounds, _, _| bottom.set(bounds.bottom()), |_, _, _, _| {})
                    .absolute().inset_0())
            })
            .when(!expanded, |tab| tab.on_hover(cx.listener(move |app, open, _, cx| {
                app.dock_motion.hover_tab(&hover_id, *open, cx);
            })))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(if expanded { 8. } else { 0. }))
            .px(px(9.))
            .h(px(if expanded { 42. } else { 28. }))
            .when(compact, |tab| tab.min_w_0())
            .when(!compact, |tab| tab.flex_none())
            .rounded(px(8.))
            .text_size(px(14.))
            .when(!expanded && !selected, |tab| tab.text_color(self.palette.muted))
            .when(selected && !expanded, |tab| {
                tab.bg(self.palette.fill).text_color(self.palette.on_fill)
            })
            .when(selected && expanded, |tab| tab.bg(self.palette.soft))
            .when(!selected && expanded && session.needs_you, |tab| {
                tab.bg(self.palette.amber.opacity(0.10))
            })
            .when(!selected, |tab| {
                tab.hover(|style| style.bg(self.palette.soft).text_color(self.palette.ink))
                    .when(menu_open, |tab| tab.bg(self.palette.soft).text_color(self.palette.ink))
            })
            .when(!expanded && editing.is_none(), |tab| {
                tab.active(|style| style.bg(if selected { self.palette.fill.blend(self.palette.on_fill.opacity(0.14)) } else { self.palette.hover }))
            })
            // Web `.tab.editing`: surface (soft when not current), ink text, 1px line2 ring over a 4px coral 12% halo.
            .when(editing.is_some(), |tab| {
                let ring = |color: gpui::Hsla, spread: f32| gpui::BoxShadow {
                    color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(spread), inset: false,
                };
                tab.bg(if selected { self.palette.surface } else { self.palette.soft })
                    .text_color(self.palette.ink)
                    .shadow(vec![ring(self.palette.accent.opacity(0.12), 4.), ring(self.palette.line2, 1.)])
            })
            .focus_visible(|tab| tab.border_1().border_color(self.palette.accent))
            .child(self.session_tile(session, tile_background, if selected { tile_background } else { self.palette.soft }))
            // Web `.tab.editing .nm` / `input.nm`: 8px in, transparent, 80px to 260px wide.
            .when_some(editing.clone(), |tab, input| {
                tab.child(div().ml(px(8.)).child(menu::RenameField {
                    input, font_size: px(14.), bold: false, min: px(80.), max: px(260.), pad: px(0.), fill: None,
                    radius: px(0.), shadow: Vec::new(), height: None, grow: false, desktop: cx.weak_entity(),
                }))
            })
            .when(editing.is_none() && !expanded && (selected || expansion > 0.), |tab| {
                let width = if selected {
                    px(if compact { 96. } else { 128. })
                } else {
                    px(name_max * expansion)
                };
                tab.child(
                    div()
                        .ml(px(8. * if selected { 1. } else { expansion }))
                        .max_w(width)
                        .min_w_0()
                        .opacity(if selected { 1. } else { opacity })
                        .truncate()
                        .child(name.clone()),
                )
            })
            .when(compact && editing.is_none(), |tab| {
                tab.aria_expanded(self.dock_open)
                    .child(div().flex_none().ml(px(6.)).text_color(self.palette.on_fill.opacity(0.62))
                        .child(chrome_icon(if self.dock_open { IconName::ChevronUp } else { IconName::ChevronDown }).size(px(10.))))
            })
            .when(editing.is_none() && !expanded && session.remote.is_some(), |tab| {
                let state = session.remote.as_ref().map(|remote| &remote.state);
                tab.child(
                    div()
                        .flex_none()
                        .ml(px(5.))
                        .text_color(if selected {
                            self.palette.on_fill.opacity(0.8)
                        } else if state == Some(&crate::protocol::RemoteStateState::Error) {
                            self.palette.red
                        } else {
                            self.palette.accent_text
                        })
                        .child(chrome_icon(IconName::Smartphone).size(px(11.))),
                )
            })
            .when(editing.is_none() && !expanded && !compact && self.can_write()
                && (armed || keyboard_focus || (selected || opacity > 0.) && close_opacity > 0.), |tab| {
                let bg = if selected { self.palette.fill } else { self.palette.soft };
                let color = if armed { self.palette.red } else if selected { self.palette.on_fill.opacity(0.62) } else { self.palette.muted };
                let opacity = if armed || keyboard_focus { 1. } else if selected { close_opacity } else { close_opacity.min(opacity) };
                tab.child(Button::new("close-tab").cursor_pointer().ghost().xsmall().absolute().right(px(2.)).top(px(3.))
                    .size(px(24.)).rounded(px(6.))
                    .bg(bg).text_color(color).opacity(opacity)
                    .icon(chrome_icon(IconName::Close).size(px(11.)))
                    .accessibility_label(trf(if armed { "Stop and close {session}" } else { "Close {session}" }, &[("session", &session.name)]))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.close_tab_direct(&button_close_id, cx);
                    })))
            })
            .children((armed && editing.is_none()).then(|| self.close_tab_tip()))
            .when(pinned && expanded, |tab| {
                tab.child(chrome_icon(IconName::Pin))
            })
            .when(expanded, |tab| {
                tab.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().child(name))
                        .children(session.branch.as_ref().map(|branch| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_color(self.palette.muted)
                                .text_size(self.text_scale.size(TypeRole::Caption))
                                .child(chrome_icon(IconName::GitBranch).size(px(11.)))
                                .child(div().truncate().child(branch.clone()))
                        })),
                )
                .when(
                    session.needs_you || session.state == DockState::Done,
                    |tab| {
                        tab.child(
                            div()
                                .flex_none()
                                .text_size(self.text_scale.size(TypeRole::Caption))
                                .text_color(dot)
                                .child(tr(if session.needs_you {
                                    "needs you"
                                } else {
                                    "done"
                                })),
                        )
                    },
                )
            })
            .on_click(cx.listener(move |app, event, window, cx| {
                // Clicks and keys inside the name field stay with it, as the web input stops them.
                if app.dock_motion.rename.as_ref().is_some_and(|rename| !expanded && rename.id == id) {
                    return;
                }
                if compact {
                    app.dock_open = !app.dock_open;
                } else {
                    app.select_clicked(id.clone(), event, window, cx);
                    app.dock_open = false;
                }
                cx.notify();
            }))
            .on_mouse_down(
                gpui::MouseButton::Middle,
                cx.listener(move |app, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    if expanded {
                        app.close_session(close_id.clone(), window, cx);
                    } else {
                        app.close_tab_direct(&close_id, cx);
                    }
                }),
            )
            .on_key_down(
                cx.listener(move |app, event: &gpui::KeyDownEvent, window, cx| {
                    if app.dock_motion.rename.as_ref().is_some_and(|rename| !expanded && rename.id == key_id) {
                        return;
                    }
                    let direction = match (expanded, event.keystroke.key.as_str()) {
                        (false, "left") | (true, "up") => -1,
                        (false, "right") | (true, "down") => 1,
                        _ => return,
                    };
                    let ids = if expanded {
                        app.store
                            .tab_order
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                    } else {
                        app.visible_tabs()
                            .into_iter()
                            .map(|session| session.id.as_str())
                            .collect()
                    };
                    let current = if event.keystroke.modifiers.alt {
                        key_id.as_str()
                    } else {
                        app.store.current.as_deref().unwrap_or(&key_id)
                    };
                    if let Some(index) = ids
                        .iter()
                        .position(|id| *id == current)
                        .or_else(|| ids.iter().position(|id| *id == key_id))
                    {
                        if event.keystroke.modifiers.alt && reorderable {
                            if let Some(destination) = index
                                .checked_add_signed(direction)
                                .and_then(|index| ids.get(index))
                            {
                                let destination = (*destination).to_owned();
                                app.move_tab(&key_id, &destination);
                            }
                        } else {
                            let next = (index as isize + direction).rem_euclid(ids.len() as isize)
                                as usize;
                            app.select(ids[next].to_owned(), window, cx);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .when(reorderable && !compact, |tab| {
                tab.on_drag(dragged, |tab, _, _, cx: &mut App| cx.new(|_| tab.clone()))
                    .drag_over::<DraggedTab>(move |tab, _, _, _| {
                        tab.border_1().border_color(accent)
                    })
                    .on_drop(cx.listener(move |app, drag: &DraggedTab, _, cx| {
                        app.move_tab(&drag.id, &drag_id);
                        cx.notify();
                    }))
            })
            .on_aux_click(cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                if matches!(event, gpui::ClickEvent::Mouse(mouse) if mouse.up.button != gpui::MouseButton::Right) {
                    return;
                }
                let at = event.position();
                let kind = ChromeMenu::Tab(menu_id.clone());
                if !expanded && let Some(focus) = app.dock_tab_focus.get(&menu_id).cloned() {
                    app.toggle_dock_trigger(kind, point(at.x - px(12.), bottom.get() + px(8.)), focus, window, cx);
                } else {
                    let y = if expanded { at.y + px(24.) } else { bottom.get() + px(8.) };
                    app.toggle_chrome_menu(kind, point(at.x - px(12.), y), window, cx);
                }
            }))
            .into_any_element()
    }

    fn move_tab(&mut self, from: &str, to: &str) {
        self.place_tab(from, to, None);
    }

    fn place_tab(&mut self, from: &str, to: &str, after: Option<bool>) -> bool {
        if from == to || self.panel_ui.pinned.iter().any(|id| id == from || id == to) {
            return false;
        }
        let mut order = self.store.tab_order.clone();
        if let (Some(from), Some(to)) = (
            order.iter().position(|id| id == from),
            order.iter().position(|id| id == to),
        ) {
            let index = match after {
                Some(after) => to - usize::from(from < to) + usize::from(after),
                None => to,
            };
            if index == from {
                return false;
            }
            let moved = order.remove(from);
            order.insert(index, moved);
            self.store.reorder_tabs(order);
            self.save_native_preferences();
            return true;
        }
        false
    }
}

pub(crate) fn folder_path(session: &SessionSummary) -> &str {
    session.worktree_repo.as_deref().unwrap_or(&session.cwd)
}

pub(crate) fn basename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}
