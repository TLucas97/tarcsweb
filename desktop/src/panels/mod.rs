use crate::i18n::{tr, trf};
mod accounts;
mod agent;
mod browser;
pub(crate) mod claude_accounts;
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
        PlanSpec, ProcState, SeqEvent, ServerEvent, Status, StepStatus, Steps, ToolDetail,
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

#[derive(gpui::IntoElement)]
struct WorkSplit {
    files: bool,
    list: AnyElement,
    detail: AnyElement,
    border: Hsla,
}

#[derive(gpui::IntoElement)]
struct CommanderTiles {
    full: bool,
    tiles: Vec<AnyElement>,
}

impl gpui::RenderOnce for CommanderTiles {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let width = window.viewport_size().width - RAIL_WIDTH - px(48.);
        let columns = ((width + px(12.)) / px(352.)).floor().max(1.) as u16;
        div().gap(px(12.))
            .map(|list| if self.full { list.grid().grid_cols(columns) } else { list.flex().flex_col() })
            .children(self.tiles)
    }
}

impl WorkSplit {
    fn list_width(files: bool, viewport: gpui::Pixels) -> gpui::Pixels {
        let width = work_content_width(viewport);
        if viewport < px(720.) {
            px(0.)
        } else if !files {
            (width * 0.26).clamp(px(300.), px(400.))
        } else if viewport < px(1280.) {
            (width * 0.32).max(px(240.))
        } else {
            (width * 0.28).clamp(px(280.), px(420.))
        }
    }
}

impl gpui::RenderOnce for WorkSplit {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let viewport = window.viewport_size().width;
        let stack = viewport < px(720.);
        let list_width = Self::list_width(self.files, viewport);
        div()
            .flex().flex_1().min_h_0().min_w_0().border_t_1().border_color(self.border)
            .when(stack, |split| split.flex_col())
            .child(div().flex().flex_col().flex_none().min_h_0().min_w_0().border_color(self.border)
                .map(|list| if stack {
                    list.h(gpui::relative(if self.files { 2. / 7. } else { 0.45 })).border_b_1()
                } else {
                    list.w(list_width).border_r_1()
                })
                .child(self.list))
            .child(div().flex().flex_col().flex_1().min_w_0().min_h_0().overflow_hidden().child(self.detail))
    }
}
use std::{collections::BTreeMap, sync::Arc};

pub(crate) use menus::PanelState;
pub(crate) use settings::{NativePreferences, background_grid};
pub(crate) use switcher::relative_session_time;
pub(crate) const RAIL_WIDTH: gpui::Pixels = px(64.);
const WORK_NARROW: gpui::Pixels = px(1024.);

fn work_content_width(viewport: gpui::Pixels) -> gpui::Pixels {
    let rail = if viewport >= WORK_NARROW { RAIL_WIDTH } else { px(0.) };
    (viewport - rail - px(24.)).max(px(0.))
}

#[derive(gpui::IntoElement)]
struct WorkPanelLayout {
    frame: gpui::Stateful<gpui::Div>,
    rail: gpui::Stateful<gpui::Div>,
    header: AnyElement,
    body: gpui::Div,
    searching: bool,
}

impl gpui::RenderOnce for WorkPanelLayout {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let viewport = window.viewport_size().width;
        let narrow = viewport < WORK_NARROW;
        if narrow {
            let rail = self.rail.flex_none().px(px(8.)).pt(px(8.)).pb(px(4.))
                .overflow_x_scroll().max_w_full();
            let header = div().min_w_0().child(self.header);
            let top = if viewport >= px(500.) {
                div().flex().items_center().flex_none().min_w_0().child(rail)
                    .child(header.ml_auto().when(self.searching, |header| header.flex_1()))
            } else {
                div().flex().flex_col().flex_none().child(rail).child(header)
            };
            self.frame.flex_col().child(top).child(self.body)
        } else {
            let rail = self.rail.w(RAIL_WIDTH).flex_col().pt(px(6.)).pb(px(8.)).border_r_1();
            self.frame.child(rail).child(
                div().flex().flex_col().flex_1().min_w_0().min_h_0()
                    .child(self.header).child(self.body),
            )
        }
    }
}

#[derive(gpui::IntoElement)]
struct WorkRailTab {
    tab: gpui::Stateful<gpui::Div>,
    title: &'static str,
    divider: Option<Hsla>,
    label_size: gpui::Pixels,
}

#[derive(gpui::IntoElement)]
struct AgentListFades {
    body: gpui::Stateful<gpui::Div>,
    surface: Hsla,
}

impl gpui::RenderOnce for AgentListFades {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let scroll = window.use_keyed_state("compact-agent-scroll", cx, |_, _| gpui::ScrollHandle::new())
            .read(cx).clone();
        div().relative().flex().flex_col().flex_1().min_h_0()
            .child(self.body.track_scroll(&scroll))
            .child(task_header::scroll_top_fade(scroll.clone(), self.surface))
            .child(crate::dock::menu_bottom_fade(scroll, self.surface, 28.))
    }
}

#[derive(gpui::IntoElement)]
struct AgentRowHover {
    row: gpui::Stateful<gpui::Div>,
    id: gpui::SharedString,
    hovered: bool,
    lite: bool,
    fill: Hsla,
}

impl gpui::RenderOnce for AgentRowHover {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let state = window.use_keyed_state((gpui::ElementId::from("agent-hover"), self.id), cx, |_, _| {
            std::cell::Cell::new((false, None))
        });
        let state = state.read(cx);
        let (previous, mut changed) = state.get();
        if previous != self.hovered {
            changed = Some(std::time::Instant::now());
            state.set((self.hovered, changed));
        }
        let mut amount = if self.hovered { 1. } else { 0. };
        if !self.lite && !cx.reduce_motion() && window.is_visible()
            && let Some(changed) = changed
        {
            let progress = (changed.elapsed().as_secs_f32() / 0.16).min(1.);
            if progress < 1. {
                let eased = crate::dock::css_ease(progress);
                amount = if self.hovered { eased } else { 1. - eased };
                window.request_animation_frame();
            }
        }
        self.row.when(amount > 0., |row| row.bg(self.fill.opacity(amount)))
    }
}

impl gpui::RenderOnce for WorkRailTab {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let narrow = window.viewport_size().width < WORK_NARROW;
        let tab = self.tab.map(|tab| if narrow {
            tab.py(px(7.)).px(px(11.))
        } else {
            tab.w(px(52.)).flex_col().gap(px(4.)).pt(px(8.)).pb(px(6.))
                .child(div().whitespace_nowrap().text_size(self.label_size)
                    .line_height(self.label_size * 1.2).child(self.title))
        });
        div().flex_none().flex().items_center().gap(px(2.))
            .when(!narrow, |item| item.flex_col())
            .children(self.divider.map(|color| {
                if narrow {
                    div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(color)
                } else {
                    div().w(px(28.)).h(px(1.)).my(px(6.)).bg(color)
                }
            }))
            .child(tab)
    }
}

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
        return trf(if count == 1. { "{n} agent" } else { "{n} agents" }, &[("n", &count)]);
    }
    if agent.parent.is_some() {
        return agent.phase.clone().unwrap_or_else(|| tr("workflow agent").to_owned());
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

fn agent_match(text: &str, query: &str, p: crate::theme::Palette) -> gpui::StyledText {
    let styled = gpui::StyledText::new(text.to_owned());
    if query.is_empty() {
        return styled;
    }
    // Preserve the original UTF-8 boundaries when lowercase expands a character.
    let mut lower = String::new();
    let mut boundaries = Vec::new();
    for (offset, ch) in text.char_indices() {
        boundaries.push((lower.len(), offset));
        lower.extend(ch.to_lowercase());
    }
    boundaries.push((lower.len(), text.len()));
    let Some(start) = lower.find(query) else { return styled };
    let end = start + query.len();
    let first = boundaries.partition_point(|&(at, _)| at <= start) - 1;
    let last = boundaries.partition_point(|&(at, _)| at < end);
    styled.with_highlights([(
        boundaries[first].1..boundaries[last].1,
        gpui::HighlightStyle {
            background_color: Some(p.amber.opacity(0.32)),
            ..Default::default()
        },
    )])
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
    let last = agent.last_at?;
    if agent.state != AgentState::Running || agent.main || agent.kind == AgentRowKind::Workflow {
        return None;
    }
    let quiet = now - last;
    if quiet < limit {
        crate::display_time::change_at(last + limit);
        return None;
    }
    Some(quiet)
}

// Web `roughDur`: "40s", "3m", "2h".
fn rough_duration(ms: f64, now: f64) -> String {
    let minutes = (ms / 60_000.).floor() as u64;
    let step = match minutes { 0 => 1000., 1..60 => 60_000., _ => 3_600_000. };
    crate::display_time::elapsed(now - ms, now, step);
    match minutes {
        0 => format!("{}s", (ms / 1000.).max(0.).floor() as u64),
        1..60 => format!("{minutes}m"),
        _ => format!("{}h", minutes / 60),
    }
}

// "2/5 · ~3m left" (web `StepsText`).
fn steps_text(steps: &crate::protocol::Steps, now: f64) -> String {
    let left = (steps.done < steps.total).then(|| steps_left(steps, now)).flatten();
    format!("{}/{}{}", steps.done, steps.total, left.map_or_else(String::new, |ms| trf(" · ~{duration} left", &[("duration", &duration(ms))])))
}

fn steps_left(steps: &crate::protocol::Steps, now: f64) -> Option<f64> {
    steps
        .avg_ms
        .map(|avg| avg * (steps.total - steps.done) - (now - steps.last_at))
        .filter(|ms| *ms > 0.)
        .inspect(|ms| crate::display_time::remaining(now + ms, now, crate::display_time::duration_step(*ms)))
}

fn stop_square(color: Hsla) -> gpui::Div {
    div().flex_none().size(px(8.)).rounded(px(1.5)).bg(color)
}

fn work_shadow(p: crate::theme::Palette) -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)),
        gpui::BoxShadow::new(px(0.), px(10.), gpui::black().opacity(0.22))
            .blur_radius(px(30.))
            .spread_radius(px(-14.)),
    ]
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
    end: Option<AgentState>,
    agent: Option<&'a AgentRow>,
}

#[derive(Default, Clone)]
struct ChangedFile {
    add: f64,
    rm: f64,
    seq: i64,
    last_touch: f64,
    owners: Vec<(String, String, &'static str)>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PanelId {
    Tasks,
    Agents,
    Processes,
    Files,
    Github,
    Call,
}

type PanelRenderer = fn(&Desktop, &Context<Desktop>) -> AnyElement;

// Not in PANELS: the rail offers it only while a call view exists.
const CALL_PANEL: (PanelId, &str, PanelRenderer) = (PanelId::Call, "Call", Desktop::render_call_tab);

const PANELS: &[(PanelId, &str, PanelRenderer)] = &[
    (PanelId::Tasks, "Tasks", Desktop::render_tasks),
    (PanelId::Agents, "Agents", Desktop::render_agents),
    (PanelId::Processes, "Processes", Desktop::render_process_panel),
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
    // Unique per rescan, so memos keyed on it never survive a reset.
    version: u64,
}

static EVENTS_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A keyed cache that drops its least recently used entry past `CAP`.
pub(super) struct Lru<K, V, const CAP: usize> {
    tick: u64,
    map: std::collections::HashMap<K, (u64, V)>,
}

impl<K, V, const CAP: usize> Default for Lru<K, V, CAP> {
    fn default() -> Self {
        Self { tick: 0, map: std::collections::HashMap::new() }
    }
}

impl<K: Eq + std::hash::Hash + Clone, V, const CAP: usize> Lru<K, V, CAP> {
    pub(super) fn get(&mut self, key: &K) -> Option<&V> {
        self.tick += 1;
        let tick = self.tick;
        self.map.get_mut(key).map(|(used, value)| {
            *used = tick;
            &*value
        })
    }

    pub(super) fn put(&mut self, key: K, value: V) {
        self.tick += 1;
        self.map.insert(key, (self.tick, value));
        if self.map.len() > CAP
            && let Some(oldest) = self.map.iter().min_by_key(|(_, (used, _))| *used).map(|(key, _)| key.clone())
        {
            self.map.remove(&oldest);
        }
    }

    pub(super) fn contains(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    pub(super) fn clear(&mut self) {
        self.map.clear();
    }
}

impl PanelEvents {
    fn task_plan(&self) -> Option<&PlanSpec> {
        match &self.plan.as_ref()?.body {
            ServerEvent::Tool { detail: Some(ToolDetail::Plan { plan }), .. } => Some(plan),
            _ => None,
        }
    }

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
        self.version = EVENTS_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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

    pub(crate) fn render_work_pill(&self, panel_fits: bool, scale: f32, leaving: bool, cx: &Context<Self>) -> Button {
        let p = self.palette;
        let ((done, total), working, delegating) = self.work_task_status();
        let (agent_state, agents) = self.work_agent_status();
        let busy = working || delegating || agent_state == WorkState::Running;
        Button::new("work-pill").cursor_pointer()
            .ghost()
            .h(px(40. * scale))
            .px(px(14. * scale))
            .rounded(px(12.))
            .track_focus(&self.panel_toggle_focus)
            .disabled(leaving)
            .tab_stop(!leaving)
            .bg(p.surface)
            .border_1()
            .border_color(p.line)
            .shadow(work_shadow(p))
            .accessibility_label(tr("Open the side panel"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(if let Some(pattern) = led::captured("tasks", 0)
                        .unwrap_or(busy.then_some(if working { LedPattern::Think } else { LedPattern::Delegating }))
                    {
                        self.rail_led("work-pill-led", pattern).into_any_element()
                    } else {
                        crate::dock::path_icon(14, "M2 3.6l1 1 1.7-1.9M6.6 4h5.4M2 8.6l1 1 1.7-1.9M6.6 9h5.4")
                            .size(px(14.)).text_color(p.muted).into_any_element()
                    })
                    .child(div().font_weight(gpui::FontWeight::BOLD).text_color(p.ink).child(tr("Work")))
                    .when(total > 0., |row| {
                        row.child(
                            div()
                                .text_color(p.muted)
                                .text_size(px(13.))
                                .child(trf("{current} of {total}", &[("current", &done), ("total", &total)])),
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
            PanelId::Processes => 2,
            PanelId::Files => 3,
            PanelId::Github => 4,
            PanelId::Call => 5,
        }]
    }

    fn select_work_tab(&mut self, id: PanelId, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.panel != id {
            self.panel_ui.task_step_seen.borrow_mut().take();
            self.panel_ui.agent_search = None;
        }
        self.panel = id;
        self.panel_ui.preferences.side_tab = Some(id);
        self.save_native_preferences();
        self.panel_ui.agent = None;
        self.panel_ui.agent_hovered = None;
        self.panel_tab_focus(id).focus(window, cx);
        self.github_sync(cx);
        cx.notify();
    }

    pub(crate) fn watch_changed_files(&mut self, cx: &mut Context<Self>) {
        self.sync_work_process(cx);
        self.sync_work_file(cx);
        self.reload_diffs();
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
        let switched = self.panel_ui.files_request.as_ref().is_none_or(|(id, _, _)| id != &session);
        self.panel_ui.files_request = Some((session.clone(), revision, req.clone()));
        // On return to a session, its last server list for this revision shows while the request refreshes it.
        let cached = switched
            .then(|| self.panel_ui.files_net_cache.get(&session))
            .flatten()
            .filter(|(at, _)| *at == revision)
            .map(|(_, files)| files.clone());
        self.panel_ui.files_ready = cached.is_some();
        if let Some(files) = cached {
            self.panel_ui.files_net = files;
        }
        self.panel_ui.files_gen += 1;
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
        let active = if self.panel == PanelId::Call && self.call.is_some() {
            &CALL_PANEL
        } else {
            PANELS.iter().find(|(id, _, _)| *id == self.panel).unwrap_or(&PANELS[0])
        };
        let shown = active.0;
        let expanded = self.panel_ui.expanded;
        let (steps, working, delegating) = self.work_task_status();
        let (agent_state, agents) = self.work_agent_status();
        let running_processes = self.processes().filter(|proc| proc.state == ProcState::Running).count();
        let files = self.changed_files().len();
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
                .text_size(px(10. * self.text_scale.multiplier().max(1.)))
                .whitespace_nowrap()
                .font_weight(gpui::FontWeight::SEMIBOLD)
        };
        let frame = div()
            .id("side-panel")
            .role(Role::Complementary)
            .aria_label(tr("Session panel"))
            .flex()
            .size_full()
            .overflow_hidden()
            .rounded(px(if expanded { 16. } else { 12. }))
            .bg(palette.surface)
            .when(!expanded, |frame| frame.shadow(work_shadow(palette)))
            .text_size(self.text_scale.size(TypeRole::Ui));
        let rail = div()
                    .id("panel-tabs")
                    .role(Role::TabList)
                    .aria_label(tr("Session views"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .border_color(palette.line)
                    .children(PANELS.iter().flat_map(|(id, title, _)| {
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
                                    tr("Working")
                                } else if delegating {
                                    tr("Delegating")
                                } else if tasks_done {
                                    tr("Done")
                                } else {
                                    tr("Idle")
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
                                        format!("{word} · {}", trf("{current} of {total} steps", &[("current", &steps.0), ("total", &steps.1)]))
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
                                    WorkState::Running if agents > 0 => trf("{n} active", &[("n", &agents)]),
                                    WorkState::Running => tr("Running").to_owned(),
                                    WorkState::Waiting if agents > 0 => trf("{n} waiting", &[("n", &agents)]),
                                    WorkState::Waiting => tr("Waiting").to_owned(),
                                    WorkState::Failed => tr("Failed").to_owned(),
                                    WorkState::Done => tr("Done").to_owned(),
                                    WorkState::Idle => tr("Idle").to_owned(),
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
                            PanelId::Processes => (
                                crate::dock::path_icon(14, "M2.2 2.8h9.6v8.4H2.2zM4.4 5.6 6 7 4.4 8.4M7.4 8.6h2.2").size(px(16.)).into_any_element(),
                                if running_processes > 0 { trf("{n} running", &[("n", &running_processes)]) } else { tr("Idle").to_owned() },
                                (running_processes > 0).then(|| badge(palette.accent_text).child(running_processes.to_string())),
                            ),
                            PanelId::Files => (
                                crate::dock::path_icon(14, "M3.4 1.8h4.8l2.4 2.4v8H3.4zM8 1.8v2.6h2.6").size(px(16.)).into_any_element(),
                                trf("{files} changed this session", &[("files", &files)]),
                                (files > 0).then(|| badge(palette.ink).child(files.to_string())),
                            ),
                            // SideCard.tsx: always offered; the badge counts the branch PR's failing checks.
                            PanelId::Github => {
                                let failing = self.gh_failing();
                                (
                                    github::github_icon(16.).into_any_element(),
                                    if failing > 0 { trf(if failing == 1 { "{n} check failing" } else { "{n} checks failing" }, &[("n", &failing)]) } else { String::new() },
                                    (failing > 0).then(|| badge(palette.surface).bg(palette.red).child(failing.to_string())),
                                )
                            }
                            PanelId::Call => (gpui::Empty.into_any_element(), String::new(), None),
                        };
                        let label = tr(title);
                        let tooltip = if id == PanelId::Files {
                            trf("{n} files changed this session", &[("n", &files)])
                        } else if status.is_empty() {
                            label.to_owned()
                        } else {
                            format!("{label} · {status}")
                        };
                        let tab = div()
                            .id(*title)
                            .role(Role::Tab)
                            .aria_label(tr(title))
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
                            .flex_none()
                            .flex()
                            .items_center()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .text_color(if selected { palette.ink } else { palette.muted })
                            .when(selected, |tab| tab.bg(palette.soft))
                            .hover(|tab| tab.bg(palette.soft).text_color(palette.ink))
                            .active(|tab| tab.bg(palette.hover))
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
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.select_work_tab(id, window, cx);
                            }));
                        let github = id == PanelId::Github;
                        // SideCard.tsx: the Call tab stays until the call view is closed, even after the call ends.
                        let call_selected = shown == PanelId::Call;
                        let call = (github && self.call.is_some()).then(|| WorkRailTab {
                            title: tr("Call"),
                            divider: None,
                            label_size: px(11. * self.text_scale.multiplier().max(1.)),
                            tab: div().id("work-call").role(Role::Tab)
                                .aria_label(tr("Call"))
                                .aria_selected(call_selected)
                                .track_focus(self.panel_tab_focus(PanelId::Call))
                                .tab_stop(true).cursor_pointer().rounded(px(9.))
                                .flex().items_center()
                                .text_color(if call_selected { palette.ink } else { palette.muted })
                                .when(call_selected, |tab| tab.bg(palette.soft))
                                .hover(|tab| tab.bg(palette.soft).text_color(palette.ink))
                                .active(|tab| tab.bg(palette.hover))
                                .focus_visible(|tab| tab.border_1().border_color(palette.accent))
                                .tooltip({
                                    let tip = if self.call_active { tr("Call · Active") } else { tr("Call") };
                                    move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx)
                                })
                                .child(div().relative().size(px(18.)).flex().items_center().justify_center()
                                    .child(crate::dock::path_icon(14, "M4.6 1.8H3.1a1.3 1.3 0 0 0-1.3 1.4c.5 4.8 4.2 8.5 9 9a1.3 1.3 0 0 0 1.4-1.3V9.4l-2.5-1-1.3 1.3a7.2 7.2 0 0 1-3.1-3.1l1.3-1.3z").size(px(16.)))
                                    .when(self.call_live(), |icon| icon.child(div().absolute().top(px(-2.)).right(px(-3.)).size(px(7.))
                                        .rounded_full().bg(green)
                                        .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), palette.surface).spread_radius(px(2.))]))))
                                .on_click(cx.listener(|app, _, window, cx| {
                                    // Not saved as side_tab: the call view does not outlive the session.
                                    app.panel = PanelId::Call;
                                    app.panel_tab_focus(PanelId::Call).focus(window, cx);
                                    cx.notify();
                                })),
                        });
                        call.into_iter().chain(std::iter::once(WorkRailTab {
                            tab, title: label, divider: github.then_some(palette.line),
                            label_size: px(11. * self.text_scale.multiplier().max(1.)),
                        }))
                    }));
        let head = {
            let fill = gpui::StyleRefinement::default().flex_none().h(px(44.));
            self.parts.place("panel-head", crate::shell::part::Fit::Fill(fill), move |app, _, cx| {
                app.render_panel_head(active, cx)
            })
            .unwrap_or_else(|| self.render_panel_head(active, cx))
        };
        let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(shown == PanelId::Tasks, |panel| {
                        panel.child(div().px(px(9.)).child(self.render_tasks_header(steps)))
                    })
                    .child({
                        let fill = gpui::StyleRefinement::default().flex_1().min_h_0();
                        self.parts.place("panel-body", crate::shell::part::Fit::Fill(fill), move |app, _, cx| {
                            app.render_panel_content(active, cx)
                        })
                        .unwrap_or_else(|| self.render_panel_content(active, cx))
                    });
        WorkPanelLayout { frame, rail, header: head, body, searching: self.panel_ui.agent_search.is_some() }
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
            .map(|head| match self.panel_ui.agent_search.as_ref().filter(|_| matches!(shown, PanelId::Agents | PanelId::Processes)) {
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
                        .child(tr(active.1)),
                ),
            })
            .when(matches!(shown, PanelId::Agents | PanelId::Processes), |head| {
                head.child(self.render_work_tools(shown, cx))
            })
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
                        tr("Restore session panel size")
                    } else {
                        tr("Expand session panel")
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if expanded {
                            crate::theme::focus_overlay::close_focus(window, cx);
                            return;
                        }
                        app.panel_ui.agent_search = None;
                        app.panel_ui.expanded = true;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("hide-panel").cursor_pointer()
                    .ghost()
                    .small()
                    .icon(IconName::Minus)
                    .when(expanded, |button| button.hidden())
                    .accessibility_label(tr("Minimize session panel"))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_side_panel_hidden(true, window, cx);
                        app.panel_ui.expanded = false;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_panel_content(&self, active: &'static (PanelId, &'static str, PanelRenderer), cx: &Context<Self>) -> AnyElement {
        if active.0 == PanelId::Call {
            return self.render_call_tab(cx);
        }
        // The GitHub pane lays out its own fixed head and scrolling lists, edge to edge.
        if active.0 == PanelId::Github {
            return self.render_github(cx);
        }
        // The full-screen agents view scrolls its own columns, edge to edge like the web's `.afull`.
        let own_scroll = match active.0 {
            PanelId::Agents => self.panel_ui.expanded && self.agents_started(),
            PanelId::Files => self.panel_ui.expanded,
            PanelId::Processes => true,
            _ => false,
        };
        let commander = self.is_commander() && matches!(active.0, PanelId::Tasks | PanelId::Agents);
        let p = self.palette;
        let content = (active.2)(self, cx);
        let tasks = active.0 == PanelId::Tasks;
        let body = div()
            .id("panel-content")
            .role(Role::TabPanel)
            .aria_label(tr(active.1))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(!own_scroll, |body| {
                body.px(if tasks && self.panel_ui.expanded { px(24.) } else { px(9.) })
                    .pb(px(9.))
                    .when(tasks, |body| body.track_scroll(&self.panel_ui.task_scroll))
                    .overflow_y_scroll()
            })
            .child(content)
            .when(commander && !own_scroll, |body| body.child(self.render_commander_work(active.0, cx)));
        let body = if !own_scroll && active.0 == PanelId::Agents {
            AgentListFades { body, surface: p.surface }.into_any_element()
        } else {
            body.into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(commander, |panel| {
                let (all, local) = if active.0 == PanelId::Tasks {
                    let ((done, total), _, _) = self.work_task_status();
                    let ((own_done, own_total), _, _) = self.task_status();
                    let summary = if total > 0. { trf("{current} of {total} steps", &[("current", &done), ("total", &total)]) } else { tr("no tasks yet").into() };
                    (summary, trf("{current} of {total}", &[("current", &own_done), ("total", &own_total)]))
                } else {
                    let (_, all) = self.work_agent_status();
                    let (_, local) = self.agent_state();
                    (trf("{n} active", &[("n", &all)]), trf("{n} active", &[("n", &local)]))
                };
                panel.child(div().flex_none().px(px(12.)).py(px(7.)).border_b_1().border_color(p.soft)
                    .text_color(p.muted).child(trf("All sessions · {status}", &[("status", &all)])))
                    .child(div().flex_none().flex().justify_between().px(px(12.)).py(px(5.))
                        .text_color(p.muted).child(tr("This session")).child(local))
            })
            .child(
                div().relative().flex().flex_col().flex_1().min_h_0().child(body)
                    .when(tasks, |body| body.child(crate::dock::menu_bottom_fade(
                        self.panel_ui.task_scroll.clone(), p.surface, 28.,
                    ))),
            )
            .when(commander && own_scroll, |panel| panel.child(
                div().id("commander-work-full").min_h_0().max_h(gpui::relative(0.32)).px(px(12.))
                    .overflow_y_scroll().child(self.render_commander_work(active.0, cx)),
            ))
            .children(self.render_work_footer(active.0, cx))
            .into_any_element()
    }

    fn is_commander(&self) -> bool {
        self.store.selected().is_some_and(|row| row.kind == Some(crate::protocol::SessionKind::Commander))
    }

    fn commander_work(&self) -> impl Iterator<Item = (&crate::protocol::SessionSummary, &crate::protocol::CmdrAgents)> {
        self.panel_ui.commander_work.as_ref()
            .filter(|(session, _)| self.is_commander() && self.is_selected(session))
            .into_iter().flat_map(|(_, rows)| rows)
            .filter_map(|work| {
                let session = self.store.roster.iter().find(|row| row.id == work.id
                    && row.kind != Some(crate::protocol::SessionKind::Commander))?;
                let working = work.tasks.as_ref().is_some_and(|tasks| {
                    tasks.done < tasks.total || session.state == crate::protocol::DockState::Working || session.needs_you
                });
                (work.live > 0. || working).then_some((session, work))
            })
    }

    fn work_task_status(&self) -> ((f64, f64), bool, bool) {
        let ((mut done, mut total), mut working, delegating) = self.task_status();
        for (session, work) in self.commander_work() {
            if let Some(tasks) = &work.tasks {
                done += tasks.done;
                total += tasks.total;
                working |= session.state == crate::protocol::DockState::Working;
            }
        }
        ((done, total), working, delegating)
    }

    fn work_agent_status(&self) -> (WorkState, usize) {
        let (mut state, mut active) = self.agent_state();
        for (_, work) in self.commander_work().filter(|(_, work)| work.live > 0.) {
            active += work.live as usize;
            if work.agents.iter().any(|agent| agent.state == AgentState::Running) {
                state = WorkState::Running;
            } else if state != WorkState::Running {
                state = WorkState::Waiting;
            }
        }
        (state, active)
    }

    fn render_commander_work(&self, tab: PanelId, cx: &Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let agents = tab == PanelId::Agents;
        let full = self.panel_ui.expanded;
        let mut totals = (0., 0.);
        let mut active = 0.;
        let tiles: Vec<_> = self.commander_work()
            .filter(|(_, work)| if agents { work.live > 0. } else { work.tasks.is_some() })
            .map(|(session, work)| {
                let id = session.id.clone();
                let provider = crate::composer::PROVIDERS.iter().find(|(provider, _)| *provider == session.provider)
                    .map(|(_, name)| *name);
                let tasks = work.tasks.as_ref().filter(|_| !agents);
                let status = if let Some(tasks) = tasks {
                    totals.0 += tasks.done;
                    totals.1 += tasks.total;
                    trf("{current} of {total}", &[("current", &tasks.done), ("total", &tasks.total)])
                } else {
                    active += work.live;
                    trf("{n} active", &[("n", &work.live)])
                };
                let represented = work.agents.iter().filter(|agent| matches!(agent.state, AgentState::Running | AgentState::Waiting));
                let more = (work.live - represented.clone().count() as f64).max(0.);
                div().flex().flex_col().min_w_0().gap(px(4.)).rounded(px(12.)).p(px(8.))
                    .border_1().border_color(p.line).bg(p.surface)
                    .child(Button::new(id.clone()).ghost().small().w_full().min_w_0()
                        .accessibility_label(trf("Go to {name}", &[("name", &session.name)]))
                        .child(div().flex().items_center().gap(px(6.)).w_full().min_w_0()
                            .child(div().min_w_0().flex_1().truncate().font_weight(gpui::FontWeight::SEMIBOLD).child(session.name.clone()))
                            .children(provider.map(|name| div().flex_none().text_color(p.faint).child(name)))
                            .child(div().flex_none().text_color(p.muted).child(status)))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_session(id.clone(), window, cx);
                            if app.is_selected(&id) {
                                app.set_side_panel_hidden(false, window, cx);
                                app.select_work_tab(tab, window, cx);
                            }
                        })))
                    .when_some(tasks, |tile, tasks| {
                        let extra = tasks.total - tasks.steps.len() as f64;
                        tile.children(tasks.steps.iter().map(|step| {
                            let (icon, color) = match step.status {
                                StepStatus::Done => (IconName::Check, p.appearance.color("--green").unwrap_or(p.muted)),
                                StepStatus::Doing => (IconName::Circle, p.accent_text),
                                _ => (IconName::Circle, p.faint),
                            };
                            div().flex().items_start().gap(px(8.)).px(px(7.))
                                .child(crate::dock::chrome_icon(icon).size(px(13.)).text_color(color))
                                .child(div().min_w_0().whitespace_normal()
                                    .text_color(if step.status == StepStatus::Done { p.muted } else { p.ink })
                                    .child(step.text.clone()))
                        }))
                        .when(extra > 0., |tile| tile.child(div().px(px(7.)).text_color(p.muted)
                            .child(if tasks.steps.is_empty() { tr("All tasks done").into() } else { trf("+{n} more", &[("n", &extra)]) })))
                    })
                    .when(agents, |tile| tile.children(represented.map(|agent| {
                        let id = session.id.clone();
                        let agent_id = agent.id.clone();
                        Button::new(format!("commander-agent-{id}-{agent_id}"))
                            .ghost().small().w_full().min_w_0().justify_start()
                            .child(div().truncate().child(agent.name.clone()))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_session(id.clone(), window, cx);
                                if app.is_selected(&id) {
                                    app.select_work_tab(PanelId::Agents, window, cx);
                                    app.panel_ui.expanded = true;
                                    app.open_agent_inline(agent_id.clone(), window, cx);
                                }
                            }))
                    })).when(more > 0., |tile| {
                        let id = session.id.clone();
                        tile.child(Button::new(format!("commander-more-{id}")).ghost().small().justify_start()
                            .label(trf("+{n} more", &[("n", &more)]))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_session(id.clone(), window, cx);
                                if app.is_selected(&id) {
                                    app.select_work_tab(PanelId::Agents, window, cx);
                                    app.panel_ui.expanded = true;
                                }
                            })))
                    }))
                    .into_any_element()
            }).collect();
        let empty = tiles.is_empty();
        div().flex().flex_col().gap(px(8.)).mt(px(8.)).pt(px(8.)).border_t_1().border_color(p.soft)
            .child(div().flex().justify_between().gap(px(8.)).text_color(p.muted)
                .child(tr("Other sessions"))
                .when(!empty, |head| head.child(if agents { trf("{n} active", &[("n", &active)]) } else { trf("{current} of {total}", &[("current", &totals.0), ("total", &totals.1)]) })))
            .when(empty, |section| section.child(div().text_color(p.muted)
                .child(if agents { tr("No active agents") } else { tr("No task lists") })))
            .child(CommanderTiles { full, tiles })
    }

    fn agents_started(&self) -> bool {
        self.store.current.as_ref().and_then(|id| self.store.panels.get(id)).is_some_and(|panel| {
            panel.active || !panel.agents.is_empty()
        })
    }

    fn work_query(&self, cx: &Context<Self>) -> String {
        self.panel_ui.agent_search.as_ref()
            .map(|input| input.read(cx).value().trim().to_lowercase())
            .unwrap_or_default()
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

    fn render_work_tools(&self, tab: PanelId, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let session = self.store.current.clone().unwrap_or_default();
        let stoppable: Vec<_> = self
            .agents()
            .filter(|a| !a.main && a.parent.is_none() && a.can_stop && live(a) && a.task_id.is_some())
            .map(|a| a.id.clone())
            .collect();
        let search_open = self.panel_ui.agent_search.is_some();
        let search_label = if tab == PanelId::Processes { tr("Search processes or owners") } else { tr("Search agents or files") };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.))
            .when(tab == PanelId::Processes && !search_open && self.processes().next().is_some(), |tools| {
                let running = self.processes().filter(|proc| proc.state == ProcState::Running).count();
                tools.child(
                    div().px(px(4.)).text_size(meta).text_color(p.muted).font_family(CODE_FONT)
                        .child(trf("{n} running", &[("n", &running)])),
                )
            })
            .when(tab == PanelId::Agents && stoppable.len() >= 2, |tools| {
                let armed = self.panel_ui.agent_stop_armed.as_ref() == Some(&session);
                let stop_label = if armed {
                    trf("Stop {n} agents?", &[("n", &stoppable.len())])
                } else {
                    tr("Stop all").to_owned()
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
                        .accessibility_label(if armed { stop_label } else { tr("Stop all running agents").to_owned() })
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
                        tr("Close search")
                    } else {
                        search_label
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if app.panel_ui.agent_search.take().is_none() {
                            let input = cx.new(|cx| {
                                gpui_component::input::InputState::new(window, cx)
                                    .placeholder(search_label)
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
            .h(px(40.))
            .pl(px(14.))
            .pr(px(10.))
            .child(div()
                .text_size(self.text_scale.size(TypeRole::Meta))
                .line_height(px(16.))
                .text_color(p.muted)
                .child(if total > 0. {
                    trf("{current} of {total} steps", &[("current", &done), ("total", &total)])
                } else {
                    tr("No tasks yet").to_owned()
                }))
    }

    fn render_tasks(&self, cx: &Context<Self>) -> AnyElement {
        let events = self.panel_ui.events.borrow();
        let plan = events.task_plan();
        let working = self.store.active.transcript.status == Status::Working;
        let mut groups = Vec::new();
        if let Some(plan) = plan {
            let done = plan.steps.iter().filter(|step| step.status == StepStatus::Done).count();
            groups.push(TaskGroup {
                id: "main",
                title: if plan.title.trim().is_empty() { tr("Plan") } else { &plan.title },
                steps: plan.steps.iter().map(|step| (step.text.as_str(), &step.status)).collect(),
                done: done as f64,
                total: plan.steps.len() as f64,
                running: working,
                end: (!working && done == plan.steps.len()).then_some(AgentState::Done),
                agent: None,
            });
        }
        let mut agents = self.task_agents(plan.is_some()).collect::<Vec<_>>();
        agents.sort_by(|(a, _), (b, _)| {
            (!a.main)
                .cmp(&(!b.main))
                .then_with(|| a.started_at.total_cmp(&b.started_at))
        });
        groups.extend(agents.into_iter().map(|(agent, steps)| {
            let running = self.task_agent_running(agent);
            let complete = !running && agent.state == AgentState::Done;
            let log = if agent.step_log.is_empty() && !agent.now.is_empty() {
                std::slice::from_ref(&agent.now)
            } else {
                agent.step_log.as_slice()
            };
            TaskGroup {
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
                end: match agent.state {
                    AgentState::Done | AgentState::Failed | AgentState::Stopped if !running => Some(agent.state.clone()),
                    _ => None,
                },
                agent: Some(agent),
            }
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
        let single = groups.len() == 1;
        let width = self.panel_ui.task_scroll.bounds().size.width - px(48.);
        let columns = (((width + px(16.)) / px(396.)).floor().max(1.) as usize)
            .min(groups.len().max(1)) as u16;
        let lite = self.lite_mode();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        let mut previous_finished = None;
        div()
            .map(|list| if full {
                if single {
                    list.flex().flex_col().items_center().pt(px(4.))
                } else {
                    list.grid().grid_cols(columns).gap(px(16.)).pt(px(4.))
                }
            } else {
                list.flex().flex_col()
            })
            .when(groups.is_empty(), |list| {
                list.child(
                    div()
                        .col_span_full()
                        .p(px(6.))
                        .whitespace_normal()
                        .text_color(p.muted)
                        .child(tr("No task list. One shows up on longer jobs.")),
                )
            })
            .children(groups.into_iter().filter_map(|group| {
                let TaskGroup { id, title, steps, done, total, running, end, agent } = group;
                let finished = end.is_some();
                let previous = previous_finished.replace(finished);
                let divider = previous == Some(false) && finished;
                let end_label = match end {
                    Some(AgentState::Done) => tr(", done"),
                    Some(AgentState::Failed) => tr(", failed"),
                    Some(AgentState::Stopped) => tr(", stopped"),
                    _ => "",
                };
                let session = self.store.current.as_ref()?;
                let toggle_key = (session.clone(), id.to_owned());
                let expanded = self.panel_ui.task_groups.get(&toggle_key).copied().unwrap_or(true);
                let more = if running { (total - steps.len() as f64).max(0.) } else { 0. };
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
                            let elapsed = crate::display_time::run_time(agent.started_at, agent.ended_at, now);
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(10.))
                                .child(div().truncate().child(agent.name.clone()))
                                .children(switcher::clock(agent.started_at).map(|at| trf("started {time}", &[("time", &at)])))
                                .child(trf(if running { "running {duration}" } else { "ran {duration}" }, &[("duration", &duration(elapsed))]))
                        }))
                        .child(if running {
                            trf("{n} steps done of {total}", &[("n", &done), ("total", &total)])
                        } else {
                            trf("{n} steps done", &[("n", &done)])
                        })
                });
                let header = div()
                                .id(format!("task-group-{id}"))
                                .role(Role::Button)
                                .aria_label(format!("{title}, {}{end_label}", trf("{current} of {total} steps", &[("current", &done), ("total", &total)])))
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
                                .child(
                                    div()
                                        .flex_none()
                                        .size(px(16.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .map(|mark| match end {
                                            Some(AgentState::Done) => mark.text_color(green).child(
                                                crate::dock::chrome_icon(IconName::Check)
                                                    .with_size(gpui_component::Size::Size(px(12.))),
                                            ),
                                            Some(AgentState::Failed) => mark.text_size(caption).text_color(p.red).child("✕"),
                                            Some(AgentState::Stopped) => mark.text_size(caption).text_color(faint).child("–"),
                                            _ if running => mark.child(div().size(px(6.)).rounded_full().bg(p.accent)),
                                            _ => mark,
                                        }),
                                )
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
                                        .child(agent.map_or(tr("Main"), agent_chip)),
                                )
                                .child(
                                    div()
                                        .ml_auto()
                                        .flex_none()
                                        .text_size(meta)
                                        .text_color(if running { p.accent_text } else { p.muted })
                                        .child(if finished && !expanded {
                                            trf(if total == 1. { "{n} step" } else { "{n} steps" }, &[("n", &total)])
                                        } else {
                                            trf("{current} of {total}", &[("current", &progress), ("total", &total)])
                                        }),
                                )
                                .child(
                                    div().text_color(p.muted).child(
                                        task_header::TaskDisclosure { open: expanded, lite },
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
                        .when(!full && previous.is_some(), |group| {
                            group.mt(px(if divider { 10. } else if previous == Some(true) && finished { 2. } else { 6. }))
                                .when(divider, |group| group.pt(px(8.)).border_t_1().border_color(p.line))
                        })
                        .relative()
                        .when(full, |group| {
                            group.p(px(10.)).rounded(px(12.)).border_1().border_color(p.line).bg(p.surface)
                        })
                        .when(full && single, |group| group.w_full().max_w(px(820.)))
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
                                        .label(trf("{count} done · {action}", &[("count", &fold), ("action", &tr(if old_open { "Collapse" } else { "Expand" }))]))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.panel_ui.task_groups.insert(old_key.clone(), !old_open);
                                            cx.notify();
                                        }))))
                                .children(steps.into_iter().enumerate().filter(|(i, _)| old_open || *i >= fold).map(|(i, (text, state))| {
                                    let done = *state == StepStatus::Done;
                                    let doing = *state == StepStatus::Doing;
                                    let status = if done {
                                        tr("Done")
                                    } else if doing {
                                        tr("In progress")
                                    } else {
                                        tr("Pending")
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
                                                        move |bounds, window, cx| {
                                                            if seen.borrow().as_ref() == Some(&key)
                                                            {
                                                                return;
                                                            }
                                                            let animate = seen.borrow().is_some()
                                                                && !lite && !cx.reduce_motion()
                                                                && window.is_visible();
                                                            *seen.borrow_mut() = Some(key.clone());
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
                                                                    move |window, cx| {
                                                                        let offset =
                                                                            scroll.offset();
                                                                        let to = (offset.y - delta)
                                                                            .clamp(-scroll.max_offset().y, px(0.));
                                                                        if animate {
                                                                            task_header::TaskScrollMotion {
                                                                                scroll, from: offset.y, to,
                                                                                last: offset.y, start: std::time::Instant::now(),
                                                                                seen, key,
                                                                            }.step(window, cx);
                                                                        } else {
                                                                            scroll.set_offset(gpui::point(offset.x, to));
                                                                            window.refresh();
                                                                        }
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
                                                .child(
                                                    div().relative().size(px(16.)).flex_none()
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
                                                    } else if doing && running {
                                                        led_grid(p.accent)
                                                    } else {
                                                        div()
                                                            .size(px(13.))
                                                            .mt(px(1.5))
                                                            .ml(px(1.5))
                                                            .rounded_full()
                                                            .border_1()
                                                            .border_color(if doing { p.accent } else { p.line2 })
                                                    })
                                                    .child(div().absolute().inset_0().flex().items_center()
                                                        .justify_center().text_color(p.surface)
                                                        .child(task_header::TaskCheck { done, lite })),
                                                ),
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
                                            .child(trf(
                                                if more == 1. { "{n} more step" } else { "{n} more steps" }, &[("n", &more)],
                                            )),
                                    )
                                })
                        }),
                )
            }))
            .into_any_element()
    }

    fn task_agents(&self, has_plan: bool) -> impl Iterator<Item = (&AgentRow, &Steps)> {
        self.agents()
            .filter(move |agent| !has_plan || !agent.main)
            .filter_map(|agent| Some((agent, agent.steps.as_ref()?)))
    }

    fn task_agent_running(&self, agent: &AgentRow) -> bool {
        if agent.main {
            self.store.active.transcript.status == Status::Working
        } else {
            agent.state == AgentState::Running
        }
    }

    fn task_status(&self) -> ((f64, f64), bool, bool) {
        let mut events = self.panel_ui.events.borrow_mut();
        events.refresh(&self.store);
        let plan = events.task_plan();
        let (mut done, mut total) = plan.map_or((0., 0.), |plan| (
            plan.steps.iter().filter(|step| step.status == StepStatus::Done).count() as f64,
            plan.steps.len() as f64,
        ));
        let mut working = plan.is_some() && self.store.active.transcript.status == Status::Working;
        let mut delegating = false;
        for (agent, steps) in self.task_agents(plan.is_some()) {
            done += steps.done;
            total += steps.total;
            if self.task_agent_running(agent) {
                working |= agent.main;
                delegating |= !agent.main;
            }
        }
        ((done, total), working, delegating)
    }

    fn render_agents(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let caption = self.text_scale.size(TypeRole::Caption);
        let faint = p.appearance.color("--faint").unwrap_or(p.muted);
        let green = p.appearance.color("--green").unwrap_or(p.muted);
        let ui = &self.panel_ui;
        let lite = self.lite_mode();
        let coral = p.appearance.color("--coral").unwrap_or(p.accent);
        let wash = p.appearance.color("--coral-wash").unwrap_or(p.soft);
        let coral_soft = p.appearance.color("--coral-soft").unwrap_or(coral);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        let started = self.agents_started();
        let session = self.store.current.clone().unwrap_or_default();
        let cleared = ui.agent_cleared.get(&session);
        let query = self.work_query(cx);
        let agents: Vec<_> = self.agents()
            .filter(|a| !a.main)
            .filter(|a| live(a) || cleared.and_then(|ids| ids.get(&a.id)) != Some(&a.started_at))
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
            Some(tr("No agents yet. They show up here once the session starts working.").to_owned())
        } else if agents.is_empty() && !query.is_empty() {
            Some(trf("No agent touched “{query}”", &[("query", &query)]))
        } else if agents.is_empty() {
            Some(tr("No subagents yet. The main thread shows in the conversation.").to_owned())
        } else {
            None
        };
        // Full screen swaps the list for the timeline and the picked agent's chat (web `AgentsFull`).
        if ui.expanded && started && !session.is_empty() {
            return self.render_agents_full(agents, &query, now, cx);
        }
        let visible: std::collections::HashSet<_> = agents.iter().map(|agent| agent.id.as_str()).collect();
        let mut children = BTreeMap::<&str, Vec<&AgentRow>>::new();
        let mut roots = Vec::new();
        for agent in agents {
            if let Some(parent) = agent.parent.as_deref().filter(|parent| visible.contains(parent)) {
                children.entry(parent).or_default().push(agent);
            } else {
                roots.push(agent);
            }
        }
        let agents = roots.into_iter().flat_map(|root| {
            let mut kids = children.remove(root.id.as_str()).unwrap_or_default();
            kids.sort_by(|a, b| a.started_at.total_cmp(&b.started_at));
            std::iter::once((root, false)).chain(kids.into_iter().map(|kid| (kid, true)))
        });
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
                    .children(agents.map(|(agent, nested)| {
                        let status = tr(match agent.state {
                            AgentState::Running => "working",
                            AgentState::Waiting => "needs you",
                            AgentState::Done => "finished",
                            AgentState::Failed => "failed",
                            _ => "stopped",
                        });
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
                        let open = self
                            .store
                            .current
                            .as_ref()
                            .zip(self.panel_ui.agent.as_ref())
                            .is_some_and(|(session, (owner, key))| {
                                session == owner && key == &agent.id
                            });
                        let output = ui.agent_detail.as_ref()
                            .filter(|detail| open && detail.session == session && detail.id == id)
                            .and_then(|detail| detail.text.as_ref()?.as_ref())
                            .and_then(|detail| {
                                if detail.text.is_empty() {
                                    (agent.kind == AgentRowKind::Workflow || agent.parent.is_some())
                                        .then_some(detail.result.as_deref())
                                        .flatten()
                                } else {
                                    Some(detail.text.as_str())
                                }
                            });
                        let model = model_line(agent);
                        let hover_key = (session.clone(), id.clone());
                        let hovered = ui.agent_hovered.as_ref() == Some(&hover_key);
                        let stop_visible = task_id.is_some() && hovered;
                        let stop = self.stop_mark(&session, agent);
                        let quiet = quiet_for(agent, now).map(|ms| rough_duration(ms, now));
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
                        let row = div()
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
                            .when(nested, |row| row.ml(px(4.)))
                            .mb(px(4.))
                            .rounded(px(8.))
                            .when(agent.state == AgentState::Waiting, |row| {
                                row.bg(p.appearance.color("--coral-wash").unwrap_or(p.amber_bg))
                            })
                            .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                                    if *hovered {
                                        app.panel_ui.agent_hovered = Some(hover_key.clone());
                                    } else if app.panel_ui.agent_hovered.as_ref()
                                        == Some(&hover_key)
                                    {
                                        app.panel_ui.agent_hovered = None;
                                    }
                                    cx.notify();
                            }))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if app.panel_ui.expanded {
                                    app.open_agent_inline(id.clone(), window, cx);
                                    return;
                                }
                                app.toggle_compact_agent(id.clone(), open, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .h(px(24.))
                                    .relative()
                                    .child(icon)
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(if running { p.ink } else { p.muted })
                                            .child(agent_match(&agent.name, &query, p)),
                                    )
                                    .children(
                                        tier.into_iter()
                                            .chain(
                                                (agent.kind == AgentRowKind::Workflow)
                                                    .then_some(tr("workflow")),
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
                                                    Some(agent::StopMark::Stopping) => tr("Stopping…").to_owned(),
                                                    Some(agent::StopMark::Failed) => tr("Did not stop").to_owned(),
                                                    None if agent.state == AgentState::Waiting => tr("needs you").to_owned(),
                                                    None => duration(agent.duration_ms.unwrap_or_else(|| {
                                                        crate::display_time::run_time(agent.started_at, agent.ended_at, now)
                                                    })),
                                                }),
                                        )
                                    })
                                    .children(task_id.map(|_| {
                                        let (session, id) = (session.clone(), agent.id.clone());
                                        div().id("agent-stop-slot").absolute().right_0().top_0()
                                            .when(!stop_visible, |slot| slot.opacity(0.))
                                            .in_focus(|slot| slot.opacity(1.))
                                            .child(Button::new(format!("stop-agent-{}", agent.id)).cursor_pointer()
                                            .xsmall()
                                            .ghost()
                                            .size(px(24.))
                                            .icon(IconName::Square)
                                            .text_color(p.muted)
                                            .tooltip(match stop {
                                                Some(agent::StopMark::Stopping) => tr("Stopping…"),
                                                Some(agent::StopMark::Failed) => tr("Did not stop; try again"),
                                                None => tr("Stop agent"),
                                            })
                                            .accessibility_label(trf("Stop {name}", &[("name", &agent.name)]))
                                            .disabled(!self.can_write() || stop == Some(agent::StopMark::Stopping))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                cx.stop_propagation();
                                                app.stop_agent(session.clone(), &id, cx);
                                            })))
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
                                    .child(div().truncate().child(agent_match(&model, &query, p)))
                                    .children(quiet.map(|quiet| {
                                        let title = trf(if agent.shell.is_some() {
                                            "No new activity for {duration} while a command runs"
                                        } else { "No new activity for {duration}" }, &[("duration", &quiet)]);
                                        div().id("agent-quiet").flex_none().text_color(p.amber)
                                            .tooltip(move |window, cx| {
                                                gpui_component::tooltip::Tooltip::new(title.clone()).build(window, cx)
                                            })
                                            .child(trf("· quiet {duration}", &[("duration", &quiet)]))
                                    }))
                                    .children(agent.tokens.map(|tokens| {
                                        div()
                                            .id("agent-context")
                                            .flex_none()
                                            .flex()
                                            .gap(px(4.))
                                            .items_center()
                                            .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new(tr("Context in use")).build(window, cx))
                                            .child("·")
                                            .children(agent.window.filter(|max| *max > 0.).map(
                                                |max| {
                                                    div()
                                                        .w(px(34.))
                                                        .h(px(3.))
                                                        .rounded_full()
                                                        .bg(wash)
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .rounded_full()
                                                                .w(gpui::relative(
                                                                    (tokens / max).clamp(0.02, 1.)
                                                                        as f32,
                                                                ))
                                                                .bg(coral_soft),
                                                        )
                                                },
                                            ))
                                            .child(trf(
                                                "{used}{window} ctx",
                                                &[("used", &token_count(tokens)), ("window", &agent.window.map_or_else(
                                                    String::new,
                                                    |max| format!("/{}", token_count(max))
                                                ))],
                                            ))
                                    }))
                                    .children(agent.used.filter(|used| *used > 0.).map(|used| {
                                        div()
                                            .flex_none()
                                            .child(trf("· {count} used", &[("count", &token_count(used))]))
                                    }))
                                    .when(agent.follow_up_count > 0., |row| {
                                        let count = agent.follow_up_count;
                                        let note = agent.last_follow_up.clone();
                                        row.child(
                                            div()
                                                .id(format!("follow-ups-{}", agent.id))
                                                .flex_none()
                                                .child(trf(
                                                    if count > 1. { "· {n} follow-ups" } else { "· {n} follow-up" }, &[("n", &count)],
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
                                            .child(agent_match(error, &query, p))
                                    }),
                            )
                            .when(!doing.is_empty(), |row| {
                                row.child(
                                    div()
                                        .truncate()
                                        .text_color(p.muted)
                                        .text_size(meta)
                                        .child(agent_match(doing, &query, p)),
                                )
                            })
                            .children(agent.steps.as_ref().filter(|_| running).map(|steps| {
                                let dots = (steps.total as usize).clamp(1, 24);
                                let lit = if steps.total > 24. {
                                    (steps.done / steps.total * dots as f64).round()
                                } else {
                                    steps.done
                                };
                                let eta = steps_left(steps, now);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(div().flex().flex_wrap().gap(px(3.)).children(
                                        (0..dots).map(move |step| task_header::ProgressDot {
                                            index: step,
                                            done: (step as f64) < lit,
                                            current: (step as f64) == lit,
                                            lite, coral, wash,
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
                                                eta.map_or_else(String::new, |ms| trf(
                                                    " · ~{duration} left",
                                                    &[("duration", &duration(ms))],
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
                                                .child(div().min_w_0().truncate().child(agent_match(
                                                    if full_files { &file.path } else { crate::dock::basename(&file.path) },
                                                    &query, p,
                                                )))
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
                                                    .child(trf("{n} more", &[("n", &more)])),
                                            )
                                        }),
                                )
                            })
                            .when(open, |row| {
                                row.children(output.map(|output| {
                                    div().id("agent-output").max_h(px(180.)).overflow_y_scroll()
                                        .whitespace_normal().rounded(px(8.)).bg(p.surface)
                                        .p(px(8.)).text_size(meta).text_color(p.muted)
                                        .on_click(|_, window, cx| {
                                            if gpui_base::TextSelection::has_selection(window, cx) {
                                                cx.stop_propagation();
                                            }
                                        })
                                        .child(gpui_base::SelectableText::new("agent-output-text", output.to_owned()))
                                }))
                                .child(
                                    Button::new("agent-conversation").cursor_pointer()
                                        .small()
                                        .ghost()
                                        .label(tr("Agent conversation"))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.open_agent_detail(detail_id.clone(), window, cx);
                                            cx.stop_propagation();
                                        })),
                                )
                            });
                        AgentRowHover {
                            row,
                            id: agent.id.clone().into(),
                            hovered: hovered && agent.state != AgentState::Waiting,
                            lite,
                            fill: p.soft,
                        }
                    })),
            )
            .into_any_element()
    }

    fn render_work_footer(&self, tab: PanelId, cx: &Context<Self>) -> Option<AnyElement> {
        let session = self.store.current.as_ref()?;
        let (hidden, used) = match tab {
            PanelId::Agents => (
                self.panel_ui.agent_cleared.get(session),
                self.agents().filter(|a| !a.main).filter_map(|a| a.used).sum::<f64>(),
            ),
            PanelId::Processes => (self.panel_ui.process_cleared.get(session), 0.),
            _ => return None,
        };
        let mut finished = Vec::new();
        let mut cleared = 0;
        let mut count = |id: &String, started_at| {
            if hidden.and_then(|ids| ids.get(id)) == Some(&started_at) {
                cleared += 1;
            } else {
                finished.push((id.clone(), started_at));
            }
        };
        if tab == PanelId::Agents {
            for agent in self.agents().filter(|a| !a.main && !live(a)) {
                count(&agent.id, agent.started_at);
            }
        } else {
            for proc in self.processes().filter(|p| p.state != ProcState::Running) {
                count(&proc.id, proc.started_at);
            }
        }
        if finished.is_empty() && cleared == 0 && used <= 0. {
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
                .map(|row| if self.panel_ui.expanded {
                    row.px(px(20.)).py(px(8.)).border_t_1().border_color(p.soft)
                } else {
                    row.px(px(14.)).pt(px(2.)).pb(px(10.))
                })
                .when(!finished.is_empty(), |row| {
                    let session = session.to_owned();
                    let count = finished.len();
                    let label = trf("Clear {n} finished", &[("n", &count)]);
                    let id = if tab == PanelId::Processes { "clear-processes" } else { "clear-agents" };
                    row.child(button(id, label).on_click(cx.listener(
                        move |app, _, _, cx| {
                            let hidden = if tab == PanelId::Processes {
                                &mut app.panel_ui.process_cleared
                            } else {
                                &mut app.panel_ui.agent_cleared
                            };
                            hidden.entry(session.clone()).or_default().extend(finished.iter().cloned());
                            cx.notify();
                        },
                    )))
                })
                .when(cleared > 0, |row| {
                    let session = session.to_owned();
                    let id = if tab == PanelId::Processes { "show-cleared-processes" } else { "show-cleared-agents" };
                    row.child(button(id, trf("Show {n} cleared", &[("n", &cleared)])).on_click(cx.listener(
                        move |app, _, _, cx| {
                            if tab == PanelId::Processes {
                                app.panel_ui.process_cleared.remove(&session);
                            } else {
                                app.panel_ui.agent_cleared.remove(&session);
                            }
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
                            .child(trf("{count} tokens used", &[("count", &token_count(used))])),
                    )
                })
                .into_any_element(),
        )
    }

    // Memoized on everything the build below reads; a frame with no change reuses the last map.
    fn changed_files(&self) -> std::rc::Rc<BTreeMap<String, ChangedFile>> {
        use std::hash::{Hash, Hasher};
        let mut key = std::collections::hash_map::DefaultHasher::new();
        {
            let mut events = self.panel_ui.events.borrow_mut();
            events.refresh(&self.store);
            (&events.session, events.version).hash(&mut key);
        }
        (&self.store.current, self.panel_ui.files_gen, self.panel_ui.files_ready, &self.panel_ui.files_request).hash(&mut key);
        for agent in self.agents() {
            (&agent.id, &agent.name, agent_chip(agent)).hash(&mut key);
            for file in agent.files.iter().filter(|file| file.mode == FileTouchMode::Edited) {
                (&file.path, file.add.to_bits(), file.rm.to_bits(), file.at.to_bits()).hash(&mut key);
            }
        }
        let key = key.finish();
        if let Some((memo, files)) = &*self.panel_ui.changed_memo.borrow()
            && *memo == key
        {
            return std::rc::Rc::clone(files);
        }
        let files = std::rc::Rc::new(self.build_changed_files());
        *self.panel_ui.changed_memo.borrow_mut() = Some((key, std::rc::Rc::clone(&files)));
        files
    }

    fn build_changed_files(&self) -> BTreeMap<String, ChangedFile> {
        let mut files: BTreeMap<String, ChangedFile> = BTreeMap::new();
        let mut events = self.panel_ui.events.borrow_mut();
        events.refresh(&self.store);
        let owners: BTreeMap<_, _> = self
            .agents()
            .map(|a| (a.id.as_str(), (a.name.as_str(), agent_chip(a))))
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
                let (name, chip) = if *main {
                    ("Main", "Main")
                } else {
                    owners.get(owner.as_str()).copied().unwrap_or(("Agent", "agent"))
                };
                for file in changes {
                    let entry = files.entry(file.path.clone()).or_default();
                    entry.add += file.add;
                    entry.rm += file.rm;
                    entry.seq = event.seq;
                    if !entry.owners.iter().any(|(id, _, _)| id == owner) {
                        entry.owners.push((owner.clone(), name.to_owned(), chip));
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
                        owners: vec![(agent.id.clone(), agent.name.clone(), agent_chip(agent))],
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
        let mut files = self.changed_files().iter().map(|(path, file)| (path.clone(), file.clone())).collect::<Vec<_>>();
        let view_root = self.store.selected_view_root();
        if let Some(root) = view_root {
            files.retain(|(path, _)| std::path::Path::new(path).starts_with(root));
        }
        files.sort_by(|(_, a), (_, b)| {
            b.seq
                .cmp(&a.seq)
                .then_with(|| b.last_touch.total_cmp(&a.last_touch))
        });
        let cwd = self
            .store
            .selected()
            .map_or("", |s| s.cwd.trim_end_matches('/'));
        let root = view_root.map(str::to_owned).unwrap_or_else(|| files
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
            .to_owned());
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
        let owner_width = files.iter().fold(0_f32, |width, (_, file)| {
            let Some((_, _, chip)) = file.owners.last() else {
                return width;
            };
            let more = file.owners.len() - 1;
            let digits = if more == 0 { 0 } else { more.ilog10() + 3 };
            width.max(16. + (chip.chars().count() as f32 + digits as f32) * 8.)
        });
        let count_width = |count: fn(&ChangedFile) -> f64| {
            let chars = files.iter().map(|(_, file)| count(file).to_string().len() + 1)
                .max().unwrap_or(0);
            meta * (chars as f32 * 0.64)
        };
        let add_width = count_width(|file| file.add);
        let remove_width = count_width(|file| file.rm);
        let full = self.panel_ui.expanded;
        let picked = self.panel_ui.work_file_pick.as_ref()
            .filter(|(session, _)| full && self.is_selected(session)).map(|(_, path)| path.as_str());
        let motion = !self.lite_mode() && !cx.reduce_motion();
        let mut focus = self.panel_ui.work_file_focus.borrow_mut();
        if full {
            let paths: std::collections::HashSet<_> = files.iter().map(|(path, _)| path.as_str()).collect();
            focus.retain(|path, _| paths.contains(path.as_str()));
            for (path, _) in &files {
                focus.entry(path.clone()).or_insert_with(|| cx.focus_handle());
            }
        }
        let list = div()
            .id("work-files")
            .when(full, |list| list.role(Role::ListBox).aria_label(tr("Changed files")).flex_1().min_h_0()
                .track_scroll(&self.panel_ui.work_file_scroll).overflow_y_scroll())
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
                            tr("Changed this session").to_owned()
                        } else {
                            root_label.to_owned()
                        }))
                        .when(view_root.is_some(), |row| row.child(
                            Button::new("work-root-files").ghost().xsmall()
                                .icon(crate::dock::chrome_icon(IconName::Folder))
                                .tooltip(tr("Browse files")).accessibility_label(tr("Browse files"))
                                .on_click(cx.listener(|app, _, window, cx| app.open_file_tree(window, cx))),
                        ))
                        .child(trf(
                            if files.len() == 1 { "{n} file" } else { "{n} files" }, &[("n", &files.len())],
                        ))
                        .child(
                            div()
                                .text_color(p.appearance.color("--green").unwrap_or(p.muted))
                                .child(format!("+{adds}")),
                        )
                        .child(div().text_color(p.red).child(format!("−{removals}"))),
            )
            .when(files.is_empty(), |list| {
                list.child(div().pt(px(4.)).text_color(p.muted).child(tr("Nothing changed yet.")))
            })
            .children(files.iter().enumerate().map(|(index, (path, file))| {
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
                let key_path = path.clone();
                let prev = (index.saturating_sub(1), files[index.saturating_sub(1)].0.clone());
                let next_index = (index + 1).min(files.len() - 1);
                let next = (next_index, files[next_index].0.clone());
                let selected = picked == Some(path.as_str());
                let owner = file.owners.last().map(|(_, _, chip)| {
                    if file.owners.len() > 1 {
                        format!("{chip} +{}", file.owners.len() - 1)
                    } else {
                        (*chip).to_owned()
                    }
                });
                let owner_names = owner.as_ref().map(|_| file.owners.iter()
                    .map(|(_, name, _)| name.as_str()).collect::<Vec<_>>().join(", "));
                div()
                    .id(path.clone())
                    .role(if full { Role::ListBoxOption } else { Role::Button })
                    .aria_label(path.clone())
                    .focusable()
                    .tab_stop(!full || selected)
                    .when(full, |row| row.track_focus(&focus[path]).aria_selected(selected))
                    .when(selected, |row| row.bg(p.soft))
                    .cursor_pointer()
                    .rounded(px(8.))
                    .hover(|row| row.bg(p.soft))
                    .active(|row| {
                        let row = row.bg(p.hover);
                        if motion { row.mx(gpui::relative(0.005)).py(px(6.9)) } else { row }
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if full {
                            app.pick_work_file(&open_path, cx);
                        } else {
                            app.open_file_diff(&open_path, window, cx);
                        }
                    }))
                    .when(full, |row| row.on_key_down(cx.listener(move |app, event: &gpui::KeyDownEvent, window, cx| {
                        let (index, path) = match event.keystroke.key.as_str() {
                            "up" => &prev,
                            "down" => &next,
                            "enter" | "space" => {
                                app.pick_work_file(&key_path, cx);
                                cx.stop_propagation();
                                return;
                            }
                            _ => return,
                        };
                        if let Some(focus) = app.panel_ui.work_file_focus.borrow().get(path) {
                            focus.focus(window, cx);
                        }
                        app.panel_ui.work_file_scroll.scroll_to_item(*index + 1);
                        app.pick_work_file(path, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    })))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(7.))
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
                                    .max_w_full()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::NORMAL)
                                    .child(filename.to_owned()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(owner_width.min(120.)))
                            .flex_none()
                            .flex()
                            .justify_start()
                            .children(owner.map(|owner| {
                                div()
                                    .id("owner")
                                    .when_some(owner_names, |chip, names| chip.tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(names.clone()).build(window, cx)
                                    }))
                                    .px(px(8.))
                                    .max_w_full()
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
                                    .w(add_width)
                                    .text_right()
                                    .text_color(p.appearance.color("--green").unwrap_or(p.muted))
                                    .child(format!("+{}", file.add)),
                            )
                            .child(div().w(remove_width).text_right().text_color(p.red).child(format!("−{}", file.rm))),
                    )
            })).into_any_element();
        if !full || files.is_empty() {
            return list;
        }
        let detail = if let Some(view) = self.panel_ui.work_diff_view.as_ref()
            && self.panel_ui.work_diff.is_some()
        {
            view.clone().into_any_element()
        } else if let Some(path) = picked {
            let path = path.to_owned();
            div().p(px(12.)).child(Button::new("open-work-file").ghost().small().label(tr("Open file"))
                .on_click(cx.listener(move |app, _, window, cx| app.open_file_diff(&path, window, cx))))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        WorkSplit { files: true, list, detail, border: p.soft }.into_any_element()
    }
}
