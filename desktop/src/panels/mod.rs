mod accounts;
mod agent;
mod browser;
mod diff;
pub(crate) mod file_icons;
mod files_view;
pub(crate) mod github;
mod github_changes;
mod integrations;
mod menus;
mod palette;
mod plugin;
mod processes;
mod settings;
mod skills;
mod switcher;
mod task_header;

use crate::{
    protocol::{
        AgentRow, AgentRowKind, AgentRowServiceTier, AgentState, ClientMessage, FileTouchMode,
        SeqEvent, ServerEvent, Status, StepStatus, ToolDetail,
    },
    dock::led::{self, Led, LedPattern},
    shell::Desktop,
    state::Store,
    theme::{Appearance, CODE_FONT, TypeRole},
};
use gpui::{
    AnyElement, AppContext, Context, Focusable, Hsla, InteractiveElement, IntoElement,
    ParentElement, Role, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::Input,
};
use gpui_kit_assets::IconName;
use std::{collections::BTreeMap, sync::Arc};

pub(crate) use menus::PanelState;
pub(crate) use settings::{NativePreferences, background_grid};
pub(crate) use switcher::relative_session_time;
pub(crate) const RAIL_WIDTH: gpui::Pixels = px(64.);

pub(crate) fn led_grid(color: Hsla) -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(1.))
        .children((0..3).map(|row| {
            div().flex().gap(px(1.)).children((0..3).map(move |col| {
                div()
                    .size(px(2.5))
                    .rounded(px(0.7))
                    .bg(color.opacity(if row == 1 || col == 1 { 1. } else { 0.24 }))
            }))
        }))
}

fn live(agent: &AgentRow) -> bool {
    matches!(agent.state, AgentState::Running | AgentState::Waiting)
}

// "Codex · gpt-5.5 · low"; a workflow run shows its agent count and its agents their phase (web `modelLine`).
fn model_line(agent: &AgentRow) -> String {
    if agent.kind == AgentRowKind::Workflow {
        let count = agent.agents.unwrap_or_default();
        return format!("{count} agent{}", if count == 1. { "" } else { "s" });
    }
    if agent.parent.is_some() {
        return agent.phase.clone().unwrap_or_else(|| "workflow agent".to_owned());
    }
    let provider = match agent.kind {
        AgentRowKind::Codex => "Codex · ",
        AgentRowKind::Opencode => "OpenCode · ",
        _ => "",
    };
    match &agent.effort {
        Some(effort) => format!("{provider}{} · {effort}", agent.model),
        None => format!("{provider}{}", agent.model),
    }
}

fn tier_label(agent: &AgentRow) -> Option<&'static str> {
    match &agent.service_tier {
        Some(AgentRowServiceTier::Priority) => Some("Fast"),
        Some(AgentRowServiceTier::Ultrafast) => Some("Ultrafast"),
        _ => None,
    }
}

// The web's failed mark: a red disc with a "!" cut out, so failure never reads as the running light.
fn failed_icon(size: f32) -> gpui_component::Icon {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path fill="currentColor" fill-rule="evenodd" d="M7 1a6 6 0 1 0 0 12A6 6 0 1 0 7 1zM6.2 3.6h1.6v4.2H6.2zM7 9.35a.95.95 0 1 0 0 1.9a.95.95 0 1 0 0-1.9z"/></svg>"#;
    gpui_component::Icon::empty()
        .data(svg.as_bytes())
        .with_size(gpui_component::Size::Size(px(size)))
}

// A running agent with no news for 3 min (10 while a command runs) looks stuck (web `useQuiet`).
fn quiet_for(agent: &AgentRow, now: f64) -> Option<f64> {
    let limit = if agent.shell.is_some() { 600_000. } else { 180_000. };
    let quiet = now - agent.last_at?;
    (agent.state == AgentState::Running && !agent.main && agent.kind != AgentRowKind::Workflow && quiet >= limit)
        .then_some(quiet)
}

// Web `roughDur`: "40s", "3m", "2h".
fn rough_duration(ms: f64) -> String {
    let minutes = (ms / 60_000.).floor() as u64;
    match minutes {
        0 => format!("{}s", (ms / 1000.).max(0.).floor() as u64),
        1..60 => format!("{minutes}m"),
        _ => format!("{}h", minutes / 60),
    }
}

// "2/5 · ~3m left" (web `StepsText`).
fn steps_text(steps: &crate::protocol::Steps, now: f64) -> String {
    let left = steps
        .avg_ms
        .filter(|_| steps.done < steps.total)
        .map(|avg| avg * (steps.total - steps.done) - (now - steps.last_at))
        .filter(|ms| *ms > 0.);
    format!("{}/{}{}", steps.done, steps.total, left.map_or_else(String::new, |ms| format!(" · ~{} left", duration(ms))))
}

fn stop_square(color: Hsla) -> gpui::Div {
    div().flex_none().size(px(8.)).rounded(px(1.5)).bg(color)
}

impl Desktop {
    // The row's state glyph (web `StateIcon`): a light while it works or waits, else check, "!" or square.
    fn agent_state_icon(&self, agent: &AgentRow, still: bool) -> gpui::Div {
        let p = self.palette;
        let slot = div().size(px(16.)).flex_none().flex().items_center().justify_center();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        if quiet_for(agent, now).is_some() {
            let coral = p.appearance.color("--coral").unwrap_or(p.accent);
            return slot.child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(coral)
                    .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), coral.opacity(0.16)).spread_radius(px(3.))]),
            );
        }
        if live(agent) {
            let pattern = if agent.state == AgentState::Waiting {
                LedPattern::Needs
            } else {
                led::activity_of(Some(&agent.now))
            };
            let on_screen = !still && self.window_visible && !self.lite_mode() && self.store.connected();
            let key = format!("agent-{}-{}", agent.id, if still { "head" } else { "row" });
            return slot.child(Led::new(key, pattern, p.accent, p.faint.opacity(0.4), on_screen));
        }
        match agent.state {
            AgentState::Done => slot
                .text_color(p.appearance.color("--green").unwrap_or(p.muted))
                .child(crate::dock::chrome_icon(IconName::Check).with_size(gpui_component::Size::Size(px(12.)))),
            AgentState::Failed => slot.text_color(p.red).child(failed_icon(14.)),
            _ => slot.child(stop_square(p.appearance.color("--decor").unwrap_or(p.faint))),
        }
    }
}

fn agent_chip(agent: &AgentRow) -> &'static str {
    if agent.main {
        return "Main";
    }
    match agent.kind {
        AgentRowKind::Codex => "codex",
        AgentRowKind::Opencode => "opencode",
        _ => ["opus", "sonnet", "haiku", "fable"]
            .into_iter()
            .find(|model| agent.model.contains(model))
            .unwrap_or("agent"),
    }
}

fn token_count(tokens: f64) -> String {
    if tokens >= 1_000_000. {
        format!("{:.1}M", tokens / 1_000_000.).replace(".0M", "M")
    } else if tokens >= 1_000. {
        format!("{:.0}k", tokens / 1_000.)
    } else {
        format!("{tokens:.0}")
    }
}

fn duration(ms: f64) -> String {
    let seconds = (ms / 1000.) as u64;
    if seconds >= 3600 {
        format!("{}h{:02}m", seconds / 3600, seconds / 60 % 60)
    } else if seconds >= 60 {
        format!("{}m{:02}", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkState {
    Idle,
    Running,
    Waiting,
    Failed,
    Done,
}

struct TaskGroup<'a> {
    id: &'a str,
    title: &'a str,
    steps: Vec<(&'a str, &'a StepStatus)>,
    done: f64,
    total: f64,
    running: bool,
    complete: bool,
    agent: Option<&'a AgentRow>,
}

#[derive(Default)]
struct ChangedFile {
    add: f64,
    rm: f64,
    seq: i64,
    last_touch: f64,
    owners: Vec<(String, &'static str)>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PanelId {
    Tasks,
    Agents,
    Files,
    Github,
}

type PanelRenderer = fn(&Desktop, &Context<Desktop>) -> AnyElement;

const PANELS: &[(PanelId, &str, PanelRenderer)] = &[
    (PanelId::Tasks, "Tasks", Desktop::render_tasks),
    (PanelId::Agents, "Agents", Desktop::render_agents),
    (PanelId::Files, "Files", Desktop::render_files),
    (PanelId::Github, "GitHub", Desktop::render_github),
];

#[derive(Default)]
pub(super) struct PanelEvents {
    session: Option<String>,
    scanned: i64,
    older: Option<i64>,
    plan: Option<Arc<SeqEvent>>,
    changes: BTreeMap<String, Arc<SeqEvent>>,
}

impl PanelEvents {
    fn refresh(&mut self, store: &Store) {
        let active = &store.active;
        if self.session != store.current || self.scanned > active.last_seq {
            *self = Self {
                session: store.current.clone(),
                ..Self::default()
            };
        }
        let older_loaded = active.older != self.older;
        if active.last_seq == self.scanned && !older_loaded {
            return;
        }
        let mut plan = None;
        for event in active.events.iter().rev() {
            if event.seq <= self.scanned && !older_loaded {
                break;
            }
            match &event.body {
                ServerEvent::Tool {
                    detail: Some(ToolDetail::Plan { .. }),
                    ..
                } if plan.is_none() => {
                    plan = Some(Arc::clone(event));
                }
                ServerEvent::Changes { id, .. } => {
                    let previous = self
                        .changes
                        .entry(id.clone())
                        .or_insert_with(|| Arc::clone(event));
                    if previous.seq < event.seq {
                        *previous = Arc::clone(event);
                    }
                }
                _ => {}
            }
        }
        self.plan = plan.or(self.plan.take());
        self.scanned = active.last_seq;
        self.older = active.older;
    }
}

impl Desktop {
    /// A rail LED in the 17 px box the web's `sm` canvas takes; fault lights in red.
    fn rail_led(&self, key: &'static str, pattern: LedPattern) -> gpui::Div {
        let p = self.palette;
        let on = if pattern == LedPattern::Fault { p.red } else { p.accent };
        let live = self.window_visible && !self.lite_mode() && self.store.connected();
        div().flex_none().size(px(17.)).flex().items_center().justify_center()
            .child(Led::new(key, pattern, on, p.faint.opacity(0.4), live))
    }

    pub(crate) fn chrome_scrim(&self, light_opacity: f32) -> gpui::Hsla {
        match self.palette.appearance {
            Appearance::Light => Hsla::from(gpui::rgb(0x2b2a27)).opacity(light_opacity),
            Appearance::Dark => gpui::black().opacity(0.35),
            Appearance::Carbon => gpui::black().opacity(0.55),
        }
    }

    pub(crate) fn render_work_pill(&self, panel_fits: bool, cx: &Context<Self>) -> Button {
        let p = self.palette;
        let (done, total) = self.task_counts();
        let working = self.store.active.transcript.status == Status::Working;
        let (agent_state, agents) = self.agent_state();
        let delegating = matches!(agent_state, WorkState::Running | WorkState::Waiting);
        Button::new("work-pill").cursor_pointer()
            .ghost()
            .h(px(40.))
            .px(px(13.))
            .rounded(px(12.))
            .track_focus(&self.panel_toggle_focus)
            .bg(p.surface)
            .border_1()
            .border_color(p.line)
            .shadow_sm()
            .accessibility_label("Open the side panel")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(if let Some(pattern) = led::captured("tasks", 0)
                        .unwrap_or((working || delegating).then_some(if working { LedPattern::Think } else { LedPattern::Delegating }))
                    {
                        self.rail_led("work-pill-led", pattern).into_any_element()
                    } else {
                        crate::dock::path_icon(14, "M2 3.6l1 1 1.7-1.9M6.6 4h5.4M2 8.6l1 1 1.7-1.9M6.6 9h5.4")
                            .size(px(14.)).text_color(p.muted).into_any_element()
                    })
                    .child(div().font_weight(gpui::FontWeight::BOLD).text_color(p.ink).child("Work"))
                    .when(total > 0., |row| {
                        row.child(
                            div()
                                .text_color(p.muted)
                                .text_size(px(13.))
                                .child(format!("{done} of {total}")),
                        )
                    })
                    .when(agents > 0, |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_color(p.muted)
                                .text_size(px(13.))
                                .child(crate::dock::path_icon(14, "M5 6.2a2.2 2.2 0 1 0 0-4.4 2.2 2.2 0 0 0 0 4.4zM1.4 11.8v-1a2.8 2.8 0 0 1 2.8-2.8h1.6a2.8 2.8 0 0 1 2.8 2.8v1M9 2.2a2 2 0 0 1 0 3.8M10 8a2.6 2.6 0 0 1 2.6 2.6v1.2")
                                    .with_size(gpui_component::Size::Size(px(13.))))
                                .child(agents.to_string()),
                        )
                    }),
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                if !panel_fits {
                    if app.browser_open() {
                        app.open_browser_panel(false, window, cx);
                    }
                    app.panel_ui.agent_search = None;
                }
                app.panel_ui.expanded = !panel_fits;
                app.set_side_panel_hidden(false, window, cx);
                cx.notify();
            }))
    }

    pub(crate) fn panel_tab_focus(&self, panel: PanelId) -> &gpui::FocusHandle {
        &self.panel_tabs_focus[match panel {
            PanelId::Tasks => 0,
            PanelId::Agents => 1,
            PanelId::Files => 2,
            PanelId::Github => 3,
        }]
    }

    fn select_work_tab(&mut self, id: PanelId, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.panel != id {
            self.panel_ui.task_step_seen.borrow_mut().take();
        }
        self.panel = id;
        self.panel_ui.preferences.side_tab = Some(id);
        self.save_native_preferences();
        self.panel_ui.agent = None;
        self.panel_ui.agent_hovered = None;
        if id != PanelId::Agents {
            self.panel_ui.agent_search = None;
        }
        self.panel_tab_focus(id).focus(window, cx);
        self.github_sync(cx);
        cx.notify();
    }

    pub(crate) fn watch_changed_files(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self
            .store
            .current
            .clone()
            .filter(|_| self.store.connected() && self.stress.is_none())
        else {
            self.panel_ui.files_request = None;
            self.panel_ui.files_ready = false;
            self.panel_ui.files_debounce = None;
            return;
        };
        let events = self.panel_ui.events.get_mut();
        events.refresh(&self.store);
        let revision = events
            .changes
            .values()
            .map(|event| event.seq)
            .max()
            .unwrap_or(0);
        if self
            .panel_ui
            .files_request
            .as_ref()
            .is_some_and(|(id, requested, _)| id == &session && *requested == revision)
        {
            return;
        }
        let req = format!("gpui-files-{:016x}", rand::random::<u64>());
        self.panel_ui.files_request = Some((session.clone(), revision, req.clone()));
        self.panel_ui.files_ready = false;
        self.panel_ui.files_debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |app, _| {
                if app.is_selected(&session) {
                    app.request(ClientMessage::ChangesIndex {
                        session_id: session,
                        req,
                    });
                }
            });
        }));
    }

    pub(super) fn agents(&self) -> impl Iterator<Item = &AgentRow> {
        self.store
            .current
            .as_ref()
            .and_then(|id| self.store.panels.get(id))
            .into_iter()
            .flat_map(|panel| &panel.agents)
    }

    pub(crate) fn render_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let active = PANELS
            .iter()
            .find(|(id, _, _)| *id == self.panel)
            .unwrap_or(&PANELS[0]);
        let shown = active.0;
        let expanded = self.panel_ui.expanded;
        let steps = self.task_counts();
        let (agent_state, agents) = self.agent_state();
        let files = self.changed_files().len();
        let working = self.store.active.transcript.status == Status::Working;
        let delegating = matches!(agent_state, WorkState::Running | WorkState::Waiting);
        let tasks_done = steps.1 > 0. && steps.0 == steps.1;
        let green = palette.appearance.color("--green").unwrap_or(palette.muted);
        let badge_text = |state: WorkState| match state {
            WorkState::Running | WorkState::Waiting => palette.accent_text,
            WorkState::Done => green,
            WorkState::Failed => palette.red,
            WorkState::Idle => palette.ink,
        };
        let badge = |color: Hsla| {
            div()
                .absolute()
                .top(px(-10.))
                .left(px(18.))
                .min_w(px(15.))
                .h(px(15.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(1.))
                .rounded_full()
                .bg(palette.appearance.color("--track").unwrap_or(palette.soft))
                .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), palette.surface).spread_radius(px(2.))])
                .text_color(color)
                .text_size(px(10.))
                .whitespace_nowrap()
                .font_weight(gpui::FontWeight::SEMIBOLD)
        };
        div()
            .id("side-panel")
            .role(Role::Complementary)
            .aria_label("Session panel")
            .flex()
            .size_full()
            .overflow_hidden()
            .rounded(px(if expanded { 16. } else { 12. }))
            .bg(palette.surface)
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), palette.line).spread_radius(px(1.))])
            .text_size(self.text_scale.size(TypeRole::Ui))
            .child(
                div()
                    .id("panel-tabs")
                    .role(Role::TabList)
                    .aria_label("Session views")
                    .w(RAIL_WIDTH)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(2.))
                    .pt(px(6.))
                    .pb(px(8.))
                    .border_r_1()
                    .border_color(palette.line)
                    .children(PANELS.iter().map(|(id, title, _)| {
                        let id = *id;
                        let selected = shown == id;
                        // The web swaps the icon for a light while work runs, and badges what is left.
                        let (icon, status, mark): (AnyElement, String, Option<gpui::Div>) = match id {
                            PanelId::Tasks => {
                                let state = if working || delegating {
                                    WorkState::Running
                                } else if tasks_done {
                                    WorkState::Done
                                } else {
                                    WorkState::Idle
                                };
                                let word = if working {
                                    "Working"
                                } else if delegating {
                                    "Delegating"
                                } else if tasks_done {
                                    "Done"
                                } else {
                                    "Idle"
                                };
                                let pattern = led::captured("tasks", 0).unwrap_or((state == WorkState::Running)
                                    .then_some(if working { LedPattern::Think } else { LedPattern::Delegating }));
                                (
                                    if let Some(pattern) = pattern {
                                        self.rail_led("rail-tasks-led", pattern).into_any_element()
                                    } else {
                                        crate::dock::path_icon(14, "M2 3.6l1 1 1.7-1.9M6.6 4h5.4M2 8.6l1 1 1.7-1.9M6.6 9h5.4").size(px(16.)).into_any_element()
                                    },
                                    if steps.1 > 0. {
                                        format!("{word} · {} of {} steps", steps.0, steps.1)
                                    } else {
                                        word.to_owned()
                                    },
                                    (steps.1 > 0.).then(|| {
                                        let text = format!("{}/{}", steps.0, steps.1);
                                        badge(badge_text(state)).child(text)
                                    }),
                                )
                            }
                            PanelId::Agents => {
                                let word = match agent_state {
                                    WorkState::Running if agents > 0 => format!("{agents} active"),
                                    WorkState::Running => "Running".to_owned(),
                                    WorkState::Waiting if agents > 0 => format!("{agents} waiting"),
                                    WorkState::Waiting => "Waiting".to_owned(),
                                    WorkState::Failed => "Failed".to_owned(),
                                    WorkState::Done => "Done".to_owned(),
                                    WorkState::Idle => "Idle".to_owned(),
                                };
                                let mark = if agent_state == WorkState::Failed && agents == 0 {
                                    Some(
                                        div()
                                            .absolute()
                                            .top(px(-2.))
                                            .right(px(-3.))
                                            .size(px(7.))
                                            .rounded_full()
                                            .bg(palette.red)
                                            .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), palette.surface).spread_radius(px(2.))]),
                                    )
                                } else if !matches!(agent_state, WorkState::Idle | WorkState::Running) || agents > 0 {
                                    Some(
                                        badge(badge_text(agent_state))
                                            .when(agent_state == WorkState::Waiting, |b| b.child("Ⅱ"))
                                            .when(agent_state == WorkState::Done, |b| {
                                                b.child(crate::dock::chrome_icon(IconName::Check).with_size(gpui_component::Size::Size(px(9.))))
                                            })
                                            .when(agents > 0, |b| b.child(agents.to_string())),
                                    )
                                } else {
                                    None
                                };
                                let pattern = led::captured("agents", 0).unwrap_or(match agent_state {
                                    WorkState::Running => Some(LedPattern::Swarm(agents.clamp(1, 8) as u8)),
                                    WorkState::Waiting => Some(LedPattern::Needs),
                                    WorkState::Done => Some(LedPattern::Check),
                                    WorkState::Failed => Some(LedPattern::Fault),
                                    WorkState::Idle => None,
                                });
                                (
                                    if let Some(pattern) = pattern {
                                        self.rail_led("rail-agents-led", pattern).into_any_element()
                                    } else {
                                        crate::dock::path_icon(14, "M5 6.2a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM1.8 11.5c.4-1.9 1.6-3 3.2-3s2.8 1.1 3.2 3M9.4 6.2a1.7 1.7 0 1 0 0-3.4M10.4 8.7c1 .4 1.6 1.3 1.8 2.8").size(px(16.)).into_any_element()
                                    },
                                    word,
                                    mark,
                                )
                            }
                            PanelId::Files => (
                                crate::dock::path_icon(14, "M3.4 1.8h4.8l2.4 2.4v8H3.4zM8 1.8v2.6h2.6").size(px(16.)).into_any_element(),
                                format!("{files} changed this session"),
                                (files > 0).then(|| badge(palette.ink).child(files.to_string())),
                            ),
                            // SideCard.tsx: always offered; the badge counts the branch PR's failing checks.
                            PanelId::Github => {
                                let failing = self.gh_failing();
                                (
                                    github::github_icon(16.).into_any_element(),
                                    if failing > 0 { format!("{failing} {} failing", if failing == 1 { "check" } else { "checks" }) } else { String::new() },
                                    (failing > 0).then(|| badge(palette.surface).bg(palette.red).child(failing.to_string())),
                                )
                            }
                        };
                        let tooltip = if id == PanelId::Files {
                            format!("{files} files changed this session")
                        } else if status.is_empty() {
                            title.to_string()
                        } else {
                            format!("{title} · {status}")
                        };
                        let tab = div()
                            .id(*title)
                            .role(Role::Tab)
                            .aria_label(*title)
                            .aria_description(status)
                            .tooltip(move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                            .aria_selected(selected)
                            .track_focus(self.panel_tab_focus(id))
                            .tab_stop(selected)
                            .on_key_down(cx.listener(move |app, event: &gpui::KeyDownEvent, window, cx| {
                                let stroke = &event.keystroke;
                                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                                    return;
                                }
                                let index = PANELS.iter().position(|(tab, _, _)| *tab == id).unwrap_or(0);
                                let next = match stroke.key.as_str() {
                                    "down" | "right" => (index + 1) % PANELS.len(),
                                    "up" | "left" => (index + PANELS.len() - 1) % PANELS.len(),
                                    "home" => 0,
                                    "end" => PANELS.len() - 1,
                                    _ => return,
                                };
                                app.select_work_tab(PANELS[next].0, window, cx);
                                cx.stop_propagation();
                            }))
                            .w(px(52.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(4.))
                            .pt(px(8.))
                            .pb(px(6.))
                            .rounded(px(9.))
                            .cursor_pointer()
                            .text_color(if selected { palette.ink } else { palette.muted })
                            .when(selected, |tab| tab.bg(palette.soft))
                            .hover(|tab| tab.bg(palette.soft).text_color(palette.ink))
                            .focus_visible(|tab| tab.border_1().border_color(palette.accent))
                            .child(
                                div()
                                    .relative()
                                    .size(px(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon)
                                    .children(mark),
                            )
                            .child(div().text_size(px(11.)).line_height(px(13.2)).child(*title))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.select_work_tab(id, window, cx);
                            }));
                        // .sc-rail-sep: 28px rule, 6px margins, before GitHub (styles.css:802).
                        if id == PanelId::Github {
                            div().flex().flex_col().items_center().gap(px(2.))
                                .child(div().flex_none().w(px(28.)).h(px(1.)).my(px(6.)).bg(palette.line))
                                .child(tab).into_any_element()
                        } else {
                            tab.into_any_element()
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child({
                        let fill = gpui::StyleRefinement::default().flex_none().h(px(44.));
                        self.parts.place("panel-head", crate::shell::part::Fit::Fill(fill), move |app, _, cx| {
                            app.render_panel_head(active, cx)
                        })
                        .unwrap_or_else(|| self.render_panel_head(active, cx))
                    })
                    .when(shown == PanelId::Tasks, |panel| {
                        panel.child(div().px(px(9.)).child(self.render_tasks_header(steps)))
                    })
                    .child({
                        let fill = gpui::StyleRefinement::default().flex_1().min_h_0();
                        self.parts.place("panel-body", crate::shell::part::Fit::Fill(fill), move |app, _, cx| {
                            app.render_panel_content(active, cx)
                        })
                        .unwrap_or_else(|| self.render_panel_content(active, cx))
                    }),
            )
    }

    fn render_panel_head(&self, active: &'static (PanelId, &'static str, PanelRenderer), cx: &Context<Self>) -> AnyElement {
        let shown = active.0;
        let expanded = self.panel_ui.expanded;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .h(px(44.))
            .pl(px(14.))
            .pr(px(8.))
            .pt(px(4.))
            .map(|head| match self.panel_ui.agent_search.as_ref().filter(|_| shown == PanelId::Agents) {
                Some(input) => head.child(
                    div()
                        .id("agent-search")
                        .flex_1()
                        .min_w_0()
                        .child(
                            Input::new(input)
                                .small()
                                .when(expanded, |input| input.max_w(px(320.))),
                        )
                        .capture_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "escape" {
                                app.panel_ui.agent_search = None;
                                cx.stop_propagation();
                                cx.notify();
                            }
                        })),
                ),
                None => head.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(active.1),
                ),
            })
            .when(shown == PanelId::Agents, |head| head.child(self.render_agent_tools(cx)))
            .child(
                Button::new("expand-panel").cursor_pointer()
                    .ghost()
                    .small()
                    .icon(if expanded {
                        IconName::Minimize
                    } else {
                        IconName::Maximize
                    })
                    .accessibility_label(if expanded {
                        "Restore session panel size"
                    } else {
                        "Expand session panel"
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.panel_ui.agent_search = None;
                        app.panel_ui.expanded = !app.panel_ui.expanded;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("hide-panel").cursor_pointer()
                    .ghost()
                    .small()
                    .icon(IconName::Minus)
                    .when(expanded, |button| button.hidden())
                    .accessibility_label("Minimize session panel")
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_side_panel_hidden(true, window, cx);
                        app.panel_ui.expanded = false;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_panel_content(&self, active: &'static (PanelId, &'static str, PanelRenderer), cx: &Context<Self>) -> AnyElement {
        // The GitHub pane lays out its own fixed head and scrolling lists, edge to edge.
        if active.0 == PanelId::Github {
            return self.render_github(cx);
        }
        // The full-screen agents view scrolls its own columns, edge to edge like the web's `.afull`.
        let own_scroll = active.0 == PanelId::Agents && self.panel_ui.expanded && self.agents_started();
        div()
            .id("panel-content")
            .role(Role::TabPanel)
            .aria_label(active.1)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(!own_scroll, |body| {
                body.px(px(9.))
                    .pb(px(9.))
                    .when(active.0 == PanelId::Tasks, |body| {
                        body.track_scroll(&self.panel_ui.task_scroll)
                    })
                    .overflow_y_scroll()
            })
            .child((active.2)(self, cx))
            .into_any_element()
    }

    fn agents_started(&self) -> bool {
        self.store.current.as_ref().and_then(|id| self.store.panels.get(id)).is_some_and(|panel| {
            panel.active || !panel.agents.is_empty() || !panel.procs.is_empty()
        })
    }

    fn agent_state(&self) -> (WorkState, usize) {
        let cleared = self.store.current.as_ref()
            .and_then(|id| self.panel_ui.agent_cleared.get(id));
        let subs: Vec<_> = self.agents()
            .filter(|agent| !agent.main)
            .filter(|agent| live(agent)
                || cleared.and_then(|ids| ids.get(&agent.id)) != Some(&agent.started_at))
            .collect();
        let running = subs
            .iter()
            .filter(|agent| agent.kind != AgentRowKind::Workflow && live(agent))
            .count();
        let any = |state: AgentState| subs.iter().any(|agent| agent.state == state);
        let state = if any(AgentState::Running) {
            WorkState::Running
        } else if any(AgentState::Waiting) {
            WorkState::Waiting
        } else if any(AgentState::Failed) {
            WorkState::Failed
        } else if !subs.is_empty() && subs.iter().all(|agent| agent.state == AgentState::Done) {
            WorkState::Done
        } else {
            WorkState::Idle
        };
        (state, running)
    }

    // Search and Stop all sit in the card header while Agents shows, as on the web.
    fn render_agent_tools(&self, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let session = self.store.current.clone().unwrap_or_default();
        let stoppable: Vec<_> = self
            .agents()
            .filter(|a| !a.main && a.parent.is_none() && a.can_stop && live(a) && a.task_id.is_some())
            .map(|a| a.id.clone())
            .collect();
        let search_open = self.panel_ui.agent_search.is_some();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.))
            .when(stoppable.len() >= 2, |tools| {
                let armed = self.panel_ui.agent_stop_armed.as_ref() == Some(&session);
                let stop_label = if armed {
                    format!("Stop {} agents?", stoppable.len())
                } else {
                    "Stop all".to_owned()
                };
                tools.child(
                    Button::new("stop-all-agents").cursor_pointer()
                        .small()
                        .ghost()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_color(if armed { p.red } else { p.muted })
                                .child(div().size(px(8.)).rounded(px(2.)).bg(if armed { p.red } else { p.muted }))
                                .child(stop_label.clone()),
                        )
                        .accessibility_label(if armed { stop_label } else { "Stop all running agents".to_owned() })
                        .text_size(meta)
                        .disabled(!self.can_write())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app.panel_ui.agent_stop_armed.as_ref() == Some(&session) {
                                app.panel_ui.agent_stop_armed = None;
                                // Shares the per-agent stop state, so a stop already on its way is skipped.
                                for id in &stoppable {
                                    app.stop_agent(session.clone(), id, cx);
                                }
                            } else {
                                app.panel_ui.agent_stop_armed = Some(session.clone());
                                let owner = session.clone();
                                cx.spawn(async move |this, cx| {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_secs(3))
                                        .await;
                                    let _ = this.update(cx, |app, cx| {
                                        if app.panel_ui.agent_stop_armed.as_ref() == Some(&owner) {
                                            app.panel_ui.agent_stop_armed = None;
                                            cx.notify();
                                        }
                                    });
                                })
                                .detach();
                            }
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("search-agents").cursor_pointer()
                    .small()
                    .ghost()
                    .icon(if search_open {
                        IconName::Close
                    } else {
                        IconName::Search
                    })
                    .accessibility_label(if search_open {
                        "Close search"
                    } else {
                        "Search agents or files"
                    })
                    .on_click(cx.listener(|app, _, window, cx| {
                        if app.panel_ui.agent_search.take().is_none() {
                            let input = cx.new(|cx| {
                                gpui_component::input::InputState::new(window, cx)
                                    .placeholder("Search agents or files")
                            });
                            input.focus_handle(cx).focus(window, cx);
                            cx.observe(&input, |_, _, cx| cx.notify()).detach();
                            app.panel_ui.agent_search = Some(input);
                        }
                        cx.notify();
                    })),
            )
    }

    fn render_tasks_header(&self, (done, total): (f64, f64)) -> impl IntoElement {
        let p = self.palette;
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.))
            .pl(px(6.))
            .pr(px(2.))
            .child(div()
                .text_size(self.text_scale.size(TypeRole::Meta))
                .font_family(crate::theme::CODE_FONT)
                .text_color(p.muted)
                .child(if total > 0. {
                    format!("{done} of {total} steps")
                } else {
                    "No tasks yet".to_owned()
                }))
    }

    fn render_tasks(&self, cx: &Context<Self>) -> AnyElement {
        let events = self.panel_ui.events.borrow();
        let plan = events.plan.as_ref().and_then(|event| match &event.body {
            ServerEvent::Tool {
                detail: Some(ToolDetail::Plan { plan }),
                ..
            } => Some(plan),
            _ => None,
        });
        let working = self.store.active.transcript.status == Status::Working;
        let mut groups = Vec::new();
        if let Some(plan) = plan {
            let done = plan.steps.iter().filter(|step| step.status == StepStatus::Done).count();
            groups.push(TaskGroup {
                id: "main",
                title: if plan.title.trim().is_empty() { "Plan" } else { &plan.title },
                steps: plan.steps.iter().map(|step| (step.text.as_str(), &step.status)).collect(),
                done: done as f64,
                total: plan.steps.len() as f64,
                running: working,
                complete: !working && done == plan.steps.len(),
                agent: None,
            });
        }
        let mut agents = self.agents()
            .filter(|agent| agent.steps.is_some() && (plan.is_none() || !agent.main))
            .collect::<Vec<_>>();
        agents.sort_by(|a, b| {
            (!a.main)
                .cmp(&(!b.main))
                .then_with(|| a.started_at.total_cmp(&b.started_at))
        });
        groups.extend(agents.into_iter().filter_map(|agent| {
            let steps = agent.steps.as_ref()?;
            let running = live(agent);
            let complete = agent.state == AgentState::Done;
            let log = if agent.step_log.is_empty() && !agent.now.is_empty() {
                std::slice::from_ref(&agent.now)
            } else {
                agent.step_log.as_slice()
            };
            Some(TaskGroup {
                id: &agent.id,
                title: if steps.task.is_empty() { &agent.name } else { &steps.task },
                steps: log.iter().enumerate().map(|(i, text)| {
                    let state = if i + 1 < log.len() || complete {
                        &StepStatus::Done
                    } else if running {
                        &StepStatus::Doing
                    } else {
                        &StepStatus::Todo
                    };
                    (text.as_str(), state)
                }).collect(),
                done: steps.done,
                total: steps.total,
                running,
                complete,
                agent: Some(agent),
            })
        }));
        let current_group = groups.iter().rev()
            .find(|group| group.running && group.steps.iter().any(|(_, status)| **status == StepStatus::Doing))
            .map(|group| group.id);
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let caption = self.text_scale.size(TypeRole::Caption);
        let ui = self.text_scale.shell(14.);
        let green = p.appearance.color("--green").unwrap_or(p.muted);
        let faint = p.appearance.color("--faint").unwrap_or(p.muted);
        let full = self.panel_ui.expanded;
        let columns = (self.panel_ui.task_scroll.bounds().size.width / px(380.)).floor().clamp(1., 4.) as u16;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        div()
            .map(|list| if full {
                list.grid().grid_cols(columns).gap(px(12.)).pt(px(4.))
            } else {
                list.flex().flex_col().gap(px(6.))
            })
            .when(groups.is_empty(), |list| {
                list.child(
                    div()
                        .col_span_full()
                        .p(px(6.))
                        .whitespace_normal()
                        .text_color(p.muted)
                        .child("No task list. One shows up on longer jobs."),
                )
            })
            .children(groups.into_iter().filter_map(|group| {
                let TaskGroup { id, title, steps, done, total, running, complete, agent } = group;
                let session = self.store.current.as_ref()?;
                let toggle_key = (session.clone(), id.to_owned());
                let expanded = self.panel_ui.task_groups.get(&toggle_key).copied().unwrap_or(true);
                let more = (total - steps.len() as f64).max(0.);
                let done_lead = steps.iter().take_while(|(_, status)| **status == StepStatus::Done).count();
                let fold = if running && done_lead >= 4 { done_lead - 2 } else { 0 };
                let old_key = (session.clone(), format!("{id}:old"));
                let old_open = self.panel_ui.task_groups.get(&old_key).copied().unwrap_or(true);
                let progress = if running && done < total {
                    (done + 1.).min(total)
                } else {
                    done
                };
                let group_bottom = std::rc::Rc::new(std::cell::Cell::new(px(0.)));
                let measure = group_bottom.clone();
                let meta_line = full.then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .px(px(4.))
                        .text_size(meta)
                        .text_color(p.muted)
                        .children(agent.map(|agent| {
                            let elapsed = agent.ended_at.unwrap_or(now) - agent.started_at;
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(10.))
                                .child(div().truncate().child(agent.name.clone()))
                                .children(switcher::clock(agent.started_at).map(|at| format!("started {at}")))
                                .child(format!("{} {}", if running { "running" } else { "ran" }, duration(elapsed)))
                        }))
                        .child(if running {
                            format!("{done} steps done of {total}")
                        } else {
                            format!("{done} steps done")
                        })
                });
                let header = div()
                                .id(format!("task-group-{id}"))
                                .role(Role::Button)
                                .aria_label(format!("{title}, {done} of {total} steps"))
                                .focusable()
                                .tab_stop(true)
                                .aria_expanded(expanded)
                                .cursor_pointer()
                                .rounded(px(7.))
                                .bg(p.surface)
                                .p(px(4.))
                                .hover(|header| header.bg(p.hover))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.panel_ui
                                        .task_groups
                                        .insert(toggle_key.clone(), !expanded);
                                    cx.notify();
                                }))
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(if complete {
                                    div()
                                        .text_color(green)
                                        .flex_none()
                                        .size(px(16.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            crate::dock::chrome_icon(IconName::Check)
                                                .with_size(gpui_component::Size::Size(px(12.))),
                                        )
                                } else {
                                    div()
                                        .flex_none()
                                        .size(px(7.))
                                        .mx(px(4.5))
                                        .rounded_full()
                                        .bg(if running { p.accent } else { p.muted })
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .map(|label| if full {
                                            label.whitespace_normal().line_clamp(2).text_ellipsis()
                                        } else {
                                            label.truncate()
                                        })
                                        .text_size(ui)
                                        .font_weight(if expanded {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .when(!expanded, |label| label.text_color(p.muted))
                                        .child(title.to_owned()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .px(px(8.))
                                        .rounded_full()
                                        .bg(p.soft)
                                        .text_size(caption)
                                        .text_color(p.muted)
                                        .child(agent.map_or("Main", agent_chip)),
                                )
                                .child(
                                    div()
                                        .ml_auto()
                                        .flex_none()
                                        .text_size(meta)
                                        .text_color(if running { p.accent_text } else { p.muted })
                                        .child(if complete && !expanded {
                                            format!("{total} {}", if total == 1. { "step" } else { "steps" })
                                        } else {
                                            format!("{progress} of {total}")
                                        }),
                                )
                                .child(
                                    div().text_color(p.muted).child(
                                        crate::dock::chrome_icon(if expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .with_size(gpui_component::Size::Size(px(12.))),
                                    ),
                                );
                Some(
                    div()
                        .id(format!("task-group-body-{id}"))
                        .when(agent.is_none(), |group| group.role(Role::Group).aria_label(title.to_owned()))
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(6.))
                        .relative()
                        .when(full, |group| {
                            group.p(px(10.)).rounded(px(12.)).border_1().border_color(p.line).bg(p.surface)
                        })
                        .child(gpui::canvas(move |bounds, _, _| measure.set(bounds.bottom()),
                            |_, _, _, _| {}).absolute().inset_0())
                        .map(|group| if full {
                            group.child(header)
                        } else {
                            group.child(task_header::TaskHeader {
                                group_bottom,
                                scroll: self.panel_ui.task_scroll.clone(),
                                child: Some(header.into_any_element()),
                            })
                        })
                        .children(meta_line)
                        .when(expanded, |group| {
                            group
                                .when(fold > 0, |group| group.child(
                                    Button::new(format!("task-completed-{id}")).cursor_pointer()
                                        .ghost().w_full().justify_start().h(px(28.))
                                        .text_size(meta).text_color(p.muted)
                                        .icon(crate::dock::chrome_icon(if old_open { IconName::ChevronDown } else { IconName::ChevronRight }))
                                        .label(format!("{fold} done · {}", if old_open { "Collapse" } else { "Expand" }))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.panel_ui.task_groups.insert(old_key.clone(), !old_open);
                                            cx.notify();
                                        }))))
                                .children(steps.into_iter().enumerate().filter(|(i, _)| old_open || *i >= fold).map(|(i, (text, state))| {
                                    let done = *state == StepStatus::Done;
                                    let doing = *state == StepStatus::Doing;
                                    let status = if done {
                                        "Done"
                                    } else if doing {
                                        "In progress"
                                    } else {
                                        "Pending"
                                    };
                                    div()
                                        .id(("task-step", i))
                                        .role(Role::ListItem)
                                        .aria_label(format!("{status}: {text}"))
                                        .flex()
                                        .items_start()
                                        .gap(px(10.))
                                        .px(px(9.))
                                        .py(px(5.))
                                        .rounded(px(7.))
                                        .when(doing, |row| {
                                            row.bg(p
                                                .appearance
                                                .color("--coral-wash")
                                                .unwrap_or(p.soft))
                                        })
                                        .when(
                                            doing && current_group == Some(id),
                                            |row| {
                                                let scroll = self.panel_ui.task_scroll.clone();
                                                let seen = self.panel_ui.task_step_seen.clone();
                                                let key = (session.clone(), id.to_owned(), i);
                                                row.relative().child(
                                                    gpui::canvas(
                                                        move |bounds, window, _| {
                                                            if seen.borrow().as_ref() == Some(&key)
                                                            {
                                                                return;
                                                            }
                                                            *seen.borrow_mut() = Some(key);
                                                            let viewport = scroll.bounds();
                                                            let delta = if bounds.top()
                                                                < viewport.top() + px(36.)
                                                            {
                                                                bounds.top()
                                                                    - viewport.top()
                                                                    - px(40.)
                                                            } else {
                                                                (bounds.bottom()
                                                                    - viewport.bottom()
                                                                    + px(32.))
                                                                .max(px(0.))
                                                            };
                                                            if delta != px(0.) {
                                                                window.on_next_frame(
                                                                    move |window, _| {
                                                                        let offset =
                                                                            scroll.offset();
                                                                        scroll.set_offset(
                                                                            gpui::point(
                                                                                offset.x,
                                                                                (offset.y - delta)
                                                                                    .min(px(0.)),
                                                                            ),
                                                                        );
                                                                        window.refresh();
                                                                    },
                                                                );
                                                            }
                                                        },
                                                        |_, _, _, _| {},
                                                    )
                                                    .absolute()
                                                    .inset_0(),
                                                )
                                            },
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .size(px(16.))
                                                .mt(px(2.))
                                                .child(if done {
                                                    div()
                                                        .flex_none()
                                                        .size(px(16.))
                                                        .rounded_full()
                                                        .bg(green)
                                                        .text_color(p.surface)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(
                                                            crate::dock::chrome_icon(
                                                                IconName::Check,
                                                            )
                                                            .with_size(gpui_component::Size::Size(
                                                                px(10.),
                                                            )),
                                                        )
                                                } else if doing && running {
                                                    led_grid(p.accent)
                                                } else {
                                                    div()
                                                        .size(px(13.))
                                                        .flex_none()
                                                        .rounded_full()
                                                        .border_1()
                                                        .border_color(if doing { p.accent } else { p.line2 })
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .whitespace_normal()
                                                .text_size(ui)
                                                .line_height(ui * 1.4)
                                                .font_weight(gpui::FontWeight::NORMAL)
                                                .text_color(if done { faint } else if doing { p.ink } else { p.muted })
                                                .when(done, |text| text.line_through())
                                                .child(text.to_owned()),
                                        )
                                }))
                                .when(running && more > 0., |group| {
                                    group.child(
                                        div()
                                            .pl(px(35.))
                                            .text_size(meta)
                                            .text_color(p.muted)
                                            .child(format!(
                                                "{more} more step{}",
                                                if more == 1. { "" } else { "s" }
                                            )),
                                    )
                                })
                        }),
                )
            }))
            .into_any_element()
    }

    fn task_counts(&self) -> (f64, f64) {
        let mut events = self.panel_ui.events.borrow_mut();
        events.refresh(&self.store);
        let plan = events.plan.as_ref().and_then(|event| match &event.body {
            ServerEvent::Tool { detail: Some(ToolDetail::Plan { plan }), .. } => Some(plan),
            _ => None,
        });
        let initial = plan.map_or((0., 0.), |plan| (
            plan.steps.iter().filter(|step| step.status == StepStatus::Done).count() as f64,
            plan.steps.len() as f64,
        ));
        self.agents()
            .filter(|agent| plan.is_none() || !agent.main)
            .filter_map(|agent| agent.steps.as_ref())
            .fold(initial, |(done, total), steps| {
                (done + steps.done, total + steps.total)
            })
    }

    fn render_agents(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let caption = self.text_scale.size(TypeRole::Caption);
        let faint = p.appearance.color("--faint").unwrap_or(p.muted);
        let green = p.appearance.color("--green").unwrap_or(p.muted);
        let ui = &self.panel_ui;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        let panel = self.store.current.as_ref().and_then(|id| self.store.panels.get(id));
        let started = panel.is_some_and(|panel| {
            panel.active || !panel.agents.is_empty() || !panel.procs.is_empty()
        });
        let all: Vec<_> = self.agents().filter(|agent| !agent.main).collect();
        let used: f64 = all.iter().filter_map(|agent| agent.used).sum();
        let session = self.store.current.clone().unwrap_or_default();
        let cleared = ui.agent_cleared.get(&session);
        let is_cleared = |id: &str, started_at: f64| cleared.and_then(|ids| ids.get(id)) == Some(&started_at);
        // Finished processes clear with the agents, as on the web.
        let finished: Vec<_> = all
            .iter()
            .filter(|a| !live(a) && !is_cleared(&a.id, a.started_at))
            .map(|a| (a.id.clone(), a.started_at))
            .chain(
                panel
                    .into_iter()
                    .flat_map(|panel| &panel.procs)
                    .filter(|proc| proc.state != crate::protocol::ProcState::Running && !is_cleared(&proc.id, proc.started_at))
                    .map(|proc| (proc.id.clone(), proc.started_at)),
            )
            .collect();
        let query = ui
            .agent_search
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let agents: Vec<_> = all
            .into_iter()
            .filter(|a| live(a) || !is_cleared(&a.id, a.started_at))
            .filter(|a| {
                query.is_empty()
                    || [&a.name, &a.model, &a.now, &a.said]
                        .into_iter()
                        .any(|text| text.to_lowercase().contains(&query))
                    || a.files
                        .iter()
                        .any(|file| file.path.to_lowercase().contains(&query))
            })
            .collect();
        let empty = if !started {
            Some("No agents yet. They show up here once the session starts working.".to_owned())
        } else if agents.is_empty() && !query.is_empty() {
            Some(format!("No agent touched “{query}”"))
        } else if agents.is_empty() {
            Some("No subagents yet. The main thread shows in the conversation.".to_owned())
        } else {
            None
        };
        let processes = self.render_processes(&session, &query, now, cleared, cx);
        // Full screen swaps the list for the timeline and the picked agent's chat (web `AgentsFull`).
        if ui.expanded && started && !session.is_empty() {
            let footer = self.render_agent_clean(&session, finished, cleared.map_or(0, |ids| ids.len()), used, true, cx);
            return self.render_agents_full(agents, &query, now, cleared, footer, cx);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(2.))
            .pt(px(2.))
            .child(
                div()
                    .id("agent-rows")
                    .flex()
                    .flex_col()
                    .children(empty.map(|text| {
                        div().p(px(6.)).text_color(p.muted).whitespace_normal().child(text)
                    }))
                    .children(agents.into_iter().map(|agent| {
                        let status = match agent.state {
                            AgentState::Running => "working",
                            AgentState::Waiting => "needs you",
                            AgentState::Done => "finished",
                            AgentState::Failed => "failed",
                            _ => "stopped",
                        };
                        let running = live(agent);
                        let tier = tier_label(agent);
                        let status_name = tier.map_or_else(
                            || format!("{}, {status}", agent.name),
                            |tier| format!("{}, {status}, {tier}", agent.name),
                        );
                        let id = agent.id.clone();
                        let detail_id = id.clone();
                        let task_id = agent
                            .task_id
                            .clone()
                            .filter(|_| agent.can_stop && live(agent));
                        let elapsed = agent
                            .duration_ms
                            .unwrap_or_else(|| agent.ended_at.unwrap_or(now) - agent.started_at);
                        let open = self
                            .store
                            .current
                            .as_ref()
                            .zip(self.panel_ui.agent.as_ref())
                            .is_some_and(|(session, (owner, key))| {
                                session == owner && key == &agent.id
                            });
                        let model = model_line(agent);
                        let hover_key = (session.clone(), id.clone());
                        let stop_visible =
                            task_id.is_some() && ui.agent_hovered.as_ref() == Some(&hover_key);
                        let stop = self.stop_mark(&session, agent);
                        let icon = self.agent_state_icon(agent, false);
                        let doing = if running || agent.said.is_empty() {
                            &agent.now
                        } else {
                            &agent.said
                        };
                        let full_files = open || !query.is_empty();
                        let files: Vec<_> = agent
                            .files
                            .iter()
                            .filter(|file| {
                                query.is_empty() || file.path.to_lowercase().contains(&query)
                            })
                            .collect();
                        let shown = if full_files {
                            files.len()
                        } else {
                            files.len().min(2)
                        };
                        let more = files.len() - shown
                            + if query.is_empty() {
                                agent.files_more.unwrap_or_default() as usize
                            } else {
                                0
                            };
                        div()
                            .id(agent.id.clone())
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .aria_label(status_name)
                            .aria_expanded(open)
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .px(px(8.))
                            .py(px(6.))
                            .mx(px(-8.))
                            .mb(px(4.))
                            .rounded(px(8.))
                            .when(agent.state == AgentState::Waiting, |row| {
                                row.bg(p.appearance.color("--coral-wash").unwrap_or(p.amber_bg))
                            })
                            .when(task_id.is_some(), |row| {
                                row.on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                    if *hovered {
                                        app.panel_ui.agent_hovered = Some(hover_key.clone());
                                    } else if app.panel_ui.agent_hovered.as_ref()
                                        == Some(&hover_key)
                                    {
                                        app.panel_ui.agent_hovered = None;
                                    }
                                    cx.notify();
                                }))
                            })
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if app.panel_ui.expanded {
                                    app.open_agent_inline(id.clone(), window, cx);
                                    return;
                                }
                                app.panel_ui.agent = if open {
                                    None
                                } else {
                                    app.store
                                        .current
                                        .clone()
                                        .map(|session| (session, id.clone()))
                                };
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .h(px(24.))
                                    .child(icon)
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(if running { p.ink } else { p.muted })
                                            .child(agent.name.clone()),
                                    )
                                    .children(
                                        tier.into_iter()
                                            .chain(
                                                (agent.kind == AgentRowKind::Workflow)
                                                    .then_some("workflow"),
                                            )
                                            .map(|label| {
                                                div()
                                                    .flex_none()
                                                    .px(px(7.))
                                                    .rounded_full()
                                                    .bg(p.soft)
                                                    .text_size(caption)
                                                    .text_color(p.muted)
                                                    .child(label)
                                            }),
                                    )
                                    .child(div().flex_1())
                                    .when(!stop_visible, |header| {
                                        header.child(
                                            div()
                                                .flex_none()
                                                .text_color(match stop {
                                                    Some(agent::StopMark::Failed) => p.red,
                                                    _ if agent.state == AgentState::Waiting => p.accent_text,
                                                    _ => faint,
                                                })
                                                .text_size(meta)
                                                // Web `RowClock`: how a stop sent from here is going, else the wait or the time.
                                                .child(match stop {
                                                    Some(agent::StopMark::Stopping) => "Stopping…".to_owned(),
                                                    Some(agent::StopMark::Failed) => "Did not stop".to_owned(),
                                                    None if agent.state == AgentState::Waiting => "needs you".to_owned(),
                                                    None => duration(elapsed),
                                                }),
                                        )
                                    })
                                    .children(task_id.filter(|_| stop_visible).map(|_| {
                                        let (session, id) = (session.clone(), agent.id.clone());
                                        Button::new(format!("stop-agent-{}", agent.id)).cursor_pointer()
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::Square)
                                            .text_color(p.muted)
                                            .tooltip(match stop {
                                                Some(agent::StopMark::Stopping) => "Stopping…",
                                                Some(agent::StopMark::Failed) => "Did not stop; try again",
                                                None => "Stop agent",
                                            })
                                            .accessibility_label(format!("Stop {}", agent.name))
                                            .disabled(!self.can_write() || stop == Some(agent::StopMark::Stopping))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                cx.stop_propagation();
                                                app.stop_agent(session.clone(), &id, cx);
                                            }))
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .overflow_hidden()
                                    .text_color(faint)
                                    .text_size(meta)
                                    .child(div().truncate().child(model))
                                    .children(agent.tokens.map(|tokens| {
                                        div()
                                            .flex_none()
                                            .flex()
                                            .gap(px(4.))
                                            .items_center()
                                            .child("·")
                                            .children(agent.window.filter(|max| *max > 0.).map(
                                                |max| {
                                                    div()
                                                        .w(px(21.))
                                                        .h(px(4.))
                                                        .rounded_full()
                                                        .bg(p.soft)
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .rounded_full()
                                                                .w(gpui::relative(
                                                                    (tokens / max).clamp(0.02, 1.)
                                                                        as f32,
                                                                ))
                                                                .bg(p.accent),
                                                        )
                                                },
                                            ))
                                            .child(format!(
                                                "{}{} ctx",
                                                token_count(tokens),
                                                agent.window.map_or_else(
                                                    String::new,
                                                    |max| format!("/{}", token_count(max))
                                                )
                                            ))
                                    }))
                                    .children(agent.used.filter(|used| *used > 0.).map(|used| {
                                        div()
                                            .flex_none()
                                            .child(format!("· {} used", token_count(used)))
                                    }))
                                    .when(agent.follow_up_count > 0., |row| {
                                        let count = agent.follow_up_count;
                                        let note = agent.last_follow_up.clone();
                                        row.child(
                                            div()
                                                .id(format!("follow-ups-{}", agent.id))
                                                .flex_none()
                                                .child(format!(
                                                    "· {count} follow-up{}",
                                                    if count > 1. { "s" } else { "" }
                                                ))
                                                .when_some(note, |chip, note| chip.tooltip(move |window, cx| {
                                                    gpui_component::tooltip::Tooltip::new(note.clone()).build(window, cx)
                                                })),
                                        )
                                    }),
                            )
                            .children(
                                agent
                                    .error
                                    .as_ref()
                                    .filter(|_| agent.state == AgentState::Failed)
                                    .map(|error| {
                                        div()
                                            .truncate()
                                            .text_color(p.red)
                                            .text_size(meta)
                                            .child(error.clone())
                                    }),
                            )
                            .when(!doing.is_empty(), |row| {
                                row.child(
                                    div()
                                        .truncate()
                                        .text_color(p.muted)
                                        .text_size(meta)
                                        .child(doing.clone()),
                                )
                            })
                            .children(agent.steps.as_ref().filter(|_| running).map(|steps| {
                                let dots = (steps.total as usize).clamp(1, 24);
                                let lit = if steps.total > 24. {
                                    (steps.done / steps.total * dots as f64).round()
                                } else {
                                    steps.done
                                };
                                let eta = steps
                                    .avg_ms
                                    .map(|avg| {
                                        avg * (steps.total - steps.done) - (now - steps.last_at)
                                    })
                                    .filter(|ms| *ms > 0.);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(div().flex().flex_wrap().gap(px(3.)).children(
                                        (0..dots).map(move |step| {
                                            div().flex_none().size(px(5.)).rounded_full().bg(
                                                if (step as f64) < lit {
                                                    p.accent
                                                } else if (step as f64) == lit {
                                                    p.accent.opacity(0.6)
                                                } else {
                                                    p.appearance
                                                        .color("--coral-wash")
                                                        .unwrap_or(p.soft)
                                                },
                                            )
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(caption)
                                            .text_color(faint)
                                            .child(format!(
                                                "{}/{}{}",
                                                steps.done,
                                                steps.total,
                                                eta.map_or_else(String::new, |ms| format!(
                                                    " · ~{} left",
                                                    duration(ms)
                                                ))
                                            )),
                                    )
                            }))
                            .when(
                                running && !open && !agent.said.is_empty() && agent.said != *doing,
                                |row| {
                                    row.child(
                                        div()
                                            .mt(px(3.))
                                            .truncate()
                                            .text_color(faint)
                                            .text_size(meta)
                                            .child(agent.said.clone()),
                                    )
                                },
                            )
                            .when(shown > 0 || more > 0, |row| {
                                row.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_baseline()
                                        .gap_x(px(12.))
                                        .gap_y(px(4.))
                                        .mt(px(3.))
                                        .text_color(p.muted)
                                        .text_size(caption)
                                        .children(files.into_iter().take(shown).map(|file| {
                                            div()
                                                .flex()
                                                .items_baseline()
                                                .gap(px(4.))
                                                .min_w_0()
                                                .max_w_full()
                                                .font_family(CODE_FONT)
                                                .child(div().min_w_0().truncate().child(
                                                    if full_files {
                                                        file.path.clone()
                                                    } else {
                                                        crate::dock::basename(&file.path).to_owned()
                                                    },
                                                ))
                                                .when(file.mode == FileTouchMode::Edited, |chip| {
                                                    chip.child(
                                                        div()
                                                            .flex_none()
                                                            .text_color(green)
                                                            .child(format!("+{}", file.add)),
                                                    )
                                                    .when(file.rm > 0. || full_files, |chip| {
                                                        chip.child(
                                                            div()
                                                                .flex_none()
                                                                .text_color(p.red)
                                                                .child(format!("−{}", file.rm)),
                                                        )
                                                    })
                                                })
                                        }))
                                        .when(more > 0, |files| {
                                            files.child(
                                                div()
                                                    .flex_none()
                                                    .text_color(faint)
                                                    .child(format!("{more} more")),
                                            )
                                        }),
                                )
                            })
                            .when(open, |row| {
                                row.children(
                                    agent.summary.iter().cloned().map(|text| div().child(text)),
                                )
                                .when(
                                    running && !agent.said.is_empty() && agent.said != *doing,
                                    |row| row.child(div().child(agent.said.clone())),
                                )
                                .children(agent.step_log.iter().cloned().map(|step| {
                                    div().text_size(px(12.)).text_color(p.muted).child(step)
                                }))
                                .child(
                                    Button::new("agent-conversation").cursor_pointer()
                                        .small()
                                        .ghost()
                                        .label("Agent conversation")
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.open_agent_detail(detail_id.clone(), window, cx);
                                            cx.stop_propagation();
                                        })),
                                )
                            })
                    })),
            )
            .children(self.render_agent_clean(&session, finished, cleared.map_or(0, |ids| ids.len()), used, false, cx))
            .children(processes)
            .into_any_element()
    }

    // "Clear N finished", "Show N cleared" and the token total (web `.aclean`); full screen spans the card's foot.
    fn render_agent_clean(
        &self,
        session: &str,
        finished: Vec<(String, f64)>,
        cleared: usize,
        used: f64,
        full: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if session.is_empty() || (finished.is_empty() && cleared == 0 && used <= 0.) {
            return None;
        }
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let faint = p.appearance.color("--faint").unwrap_or(p.muted);
        let button = |id: &'static str, label: String| {
            Button::new(id)
                .cursor_pointer()
                .xsmall()
                .ghost()
                .text_color(p.muted)
                .font_weight(gpui::FontWeight::NORMAL)
                .text_size(meta)
                .label(label)
        };
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .map(|row| if full {
                    row.px(px(20.)).py(px(8.)).border_t_1().border_color(p.soft)
                } else {
                    row.pt(px(2.)).pb(px(10.))
                })
                .when(!finished.is_empty(), |row| {
                    let session = session.to_owned();
                    let count = finished.len();
                    row.child(button("clear-agents", format!("Clear {count} finished")).on_click(cx.listener(
                        move |app, _, _, cx| {
                            app.panel_ui.agent_cleared.entry(session.clone()).or_default().extend(finished.clone());
                            cx.notify();
                        },
                    )))
                })
                .when(cleared > 0, |row| {
                    let session = session.to_owned();
                    row.child(button("show-cleared-agents", format!("Show {cleared} cleared")).on_click(cx.listener(
                        move |app, _, _, cx| {
                            app.panel_ui.agent_cleared.remove(&session);
                            cx.notify();
                        },
                    )))
                })
                .when(used > 0., |row| {
                    row.child(
                        div()
                            .ml_auto()
                            .text_size(meta)
                            .text_color(faint)
                            .child(format!("{} tokens used", token_count(used))),
                    )
                })
                .into_any_element(),
        )
    }

    fn changed_files(&self) -> BTreeMap<String, ChangedFile> {
        let mut files: BTreeMap<String, ChangedFile> = BTreeMap::new();
        let mut events = self.panel_ui.events.borrow_mut();
        events.refresh(&self.store);
        let owners: BTreeMap<_, _> = self
            .agents()
            .map(|a| (a.id.as_str(), agent_chip(a)))
            .collect();
        let mut changes: Vec<_> = events.changes.values().collect();
        changes.sort_by_key(|event| event.seq);
        for event in changes {
            if let ServerEvent::Changes {
                files: changes,
                owner,
                main,
                ..
            } = &event.body
            {
                let chip = if *main {
                    "Main"
                } else {
                    owners.get(owner.as_str()).copied().unwrap_or("agent")
                };
                for file in changes {
                    let entry = files.entry(file.path.clone()).or_default();
                    entry.add += file.add;
                    entry.rm += file.rm;
                    entry.seq = event.seq;
                    if !entry.owners.iter().any(|(id, _)| id == owner) {
                        entry.owners.push((owner.clone(), chip));
                    }
                }
            }
        }
        for agent in self.agents() {
            for file in agent
                .files
                .iter()
                .filter(|file| file.mode == FileTouchMode::Edited)
            {
                files
                    .entry(file.path.clone())
                    .and_modify(|row| row.last_touch = row.last_touch.max(file.at))
                    .or_insert_with(|| ChangedFile {
                        add: file.add,
                        rm: file.rm,
                        seq: 0,
                        last_touch: file.at,
                        owners: vec![(agent.id.clone(), agent_chip(agent))],
                    });
            }
        }
        if self.panel_ui.files_ready
            && self
                .panel_ui
                .files_request
                .as_ref()
                .is_some_and(|(id, _, _)| self.is_selected(id))
        {
            return self
                .panel_ui
                .files_net
                .iter()
                .map(|file| {
                    let mut row = files.remove(&file.path).unwrap_or_default();
                    row.add = file.add;
                    row.rm = file.rm;
                    (file.path.clone(), row)
                })
                .collect();
        }
        files
    }

    fn render_files(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let caption = self.text_scale.size(TypeRole::Caption);
        let mut files = self.changed_files().into_iter().collect::<Vec<_>>();
        files.sort_by(|(_, a), (_, b)| {
            b.seq
                .cmp(&a.seq)
                .then_with(|| b.last_touch.total_cmp(&a.last_touch))
        });
        let cwd = self
            .store
            .selected()
            .map_or("", |s| s.cwd.trim_end_matches('/'));
        let root = files
            .iter()
            .map(|(path, _)| std::path::Path::new(path))
            .find(|path| path.is_absolute())
            .and_then(|p| p.parent())
            .map(|mut root| {
                for path in files
                    .iter()
                    .map(|(path, _)| std::path::Path::new(path))
                    .filter(|p| p.is_absolute())
                {
                    while !path.starts_with(root) {
                        let Some(parent) = root.parent() else {
                            break;
                        };
                        root = parent;
                    }
                }
                if std::path::Path::new(cwd).starts_with(root) {
                    std::path::Path::new(cwd)
                } else {
                    root
                }
            })
            .and_then(std::path::Path::to_str)
            .unwrap_or(cwd)
            .to_owned();
        let display = std::path::Path::new(&root)
            .strip_prefix(&self.store.home)
            .ok()
            .filter(|_| !self.store.home.is_empty())
            .map_or_else(
                || root.clone(),
                |path| {
                    if path.as_os_str().is_empty() {
                        "~".to_owned()
                    } else {
                        format!("~/{}", path.display())
                    }
                },
            );
        let root_label = display
            .rsplitn(3, '/')
            .nth(2)
            .map_or(display.as_str(), |prefix| &display[prefix.len() + 1..]);
        let (adds, removals) = files.iter().fold((0., 0.), |(adds, removals), (_, file)| {
            (adds + file.add, removals + file.rm)
        });
        div()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap(px(3.))
                        .pb(px(5.))
                        .text_size(meta)
                        .text_color(p.muted)
                        .child(div().flex_1().truncate().child(if root_label.is_empty() {
                            "Changed this session".to_owned()
                        } else {
                            root_label.to_owned()
                        }))
                        .child(format!(
                            "{} file{}",
                            files.len(),
                            if files.len() == 1 { "" } else { "s" }
                        ))
                        .child(
                            div()
                                .text_color(p.appearance.color("--green").unwrap_or(p.muted))
                                .child(format!("+{adds}")),
                        )
                        .child(div().text_color(p.red).child(format!("−{removals}"))),
            )
            .when(files.is_empty(), |list| {
                list.child(div().pt(px(4.)).text_color(p.muted).child("Nothing changed yet."))
            })
            .children(files.into_iter().map(|(path, file)| {
                let relative = std::path::Path::new(&path)
                    .strip_prefix(&root)
                    .ok()
                    .and_then(std::path::Path::to_str)
                    .unwrap_or(&path);
                let (directory, filename) = relative
                    .rsplit_once('/')
                    .map_or(("", relative), |(dir, file)| {
                        (&relative[..dir.len() + 1], file)
                    });
                let open_path = path.clone();
                let owner = file.owners.last().map(|(_, chip)| {
                    if file.owners.len() > 1 {
                        format!("{chip} +{}", file.owners.len() - 1)
                    } else {
                        (*chip).to_owned()
                    }
                });
                div()
                    .id(path.clone())
                    .role(Role::Button)
                    .aria_label(path.clone())
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(|row| row.bg(p.hover))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_file_diff(&open_path, window, cx);
                    }))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .font_family(CODE_FONT)
                            .text_size(meta)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(directory.to_owned()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(filename.to_owned()),
                            ),
                    )
                    .child(
                        div()
                            .max_w(px(120.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .children(owner.map(|owner| {
                                div()
                                    .px(px(8.))
                                    .truncate()
                                    .rounded_full()
                                    .bg(p.soft)
                                    .text_size(caption)
                                    .text_color(p.muted)
                                    .child(owner)
                            })),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(meta)
                            .font_family(CODE_FONT)
                            .flex()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_color(p.appearance.color("--green").unwrap_or(p.muted))
                                    .child(format!("+{}", file.add)),
                            )
                            .child(div().text_color(p.red).child(format!("−{}", file.rm))),
                    )
            }))
            .into_any_element()
    }
}
