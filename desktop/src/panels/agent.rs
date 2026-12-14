use crate::i18n::{tr, trf};
use super::{PanelId, duration, live, model_line, quiet_for, rough_duration, steps_text, stop_square, tier_label, token_count};
use crate::{
    conversation::{local_time, markdown_view},
    dock::led::{self, Led},
    protocol::{
        AgentRow, AgentRowKind, AgentState, AgentText, ClientMessage, FileTouchMode, WatchEntry,
        WatchKind, WatchSub,
    },
    shell::Desktop,
    theme::{CODE_FONT, TypeRole, dialog as kit},
};
use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable as _, Hsla, InteractiveElement, IntoElement,
    ParentElement, Render, Role, ScrollHandle, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{InputEvent, Textarea, TextareaState},
};
use gpui_kit_assets::IconName;
use std::{borrow::Cow, collections::{HashSet, VecDeque}};

// Web AgentChat.tsx constants: a prompt past these folds; a long finished run of tool calls shows its last SHOW.
const PROMPT_FOLD: usize = 1200;
const PROMPT_LINES: usize = 12;
const FOLD: usize = 10;
const SHOW: usize = 6;
const REPORT_PARTS: usize = 6;
const ACTIVITY_KEEP: usize = 200;
const STOP_WAIT_MS: u128 = 8000;
const TEXT_RETRY: std::time::Duration = std::time::Duration::from_secs(3);
const AXIS_STEPS: [f64; 11] = [1., 2., 5., 10., 15., 20., 30., 45., 60., 90., 120.];

#[derive(IntoElement)]
struct AgentTimeline {
    timeline: AnyElement,
    detail: AnyElement,
    border: Hsla,
}

impl gpui::RenderOnce for AgentTimeline {
    fn render(self, window: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(720.);
        div().flex().flex_1().min_h_0().border_t_1().border_color(self.border)
            .when(narrow, |body| body.flex_col())
            .child(div().flex_none().min_h_0().overflow_hidden().border_color(self.border)
                .map(|pane| if narrow {
                    pane.w_full().h(relative(0.45)).border_b_1()
                } else {
                    pane.w(relative(0.26)).min_w(px(300.)).max_w(px(400.)).h_full().border_r_1()
                })
                .child(self.timeline))
            .child(self.detail)
    }
}

#[derive(IntoElement)]
struct WideTimeline(AnyElement);

impl gpui::RenderOnce for WideTimeline {
    fn render(self, window: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        if window.viewport_size().width >= px(720.) {
            self.0
        } else {
            gpui::Empty.into_any_element()
        }
    }
}

pub(super) struct AgentDetail {
    pub session: String,
    pub id: String,
    pub text: Option<Option<AgentText>>,
    // The row rev whose text arrived; a newer rev asks again.
    pub loaded_rev: f64,
    // The rev last asked for and when; a reply marks it loaded, silence past TEXT_RETRY asks again.
    pub text_asked: Option<(f64, std::time::Instant)>,
    pub activity: Option<Activity>,
    // The steps were fetched once after the run ended, so its last ones are not lost.
    pub final_fetched: bool,
    // Shown in the full-screen pane, not the docked dialog.
    pub inline: bool,
    compact: bool,
}

#[derive(Default)]
pub(super) struct Activity {
    pub rev: f64,
    pub more: f64,
    pub entries: Vec<WatchEntry>,
}

/// An agent's last loaded text; its rev matches the row's rev while the text is unchanged.
pub(super) struct AgentCache(AgentText);

impl AgentDetail {
    pub(super) fn new(session: String, id: String, inline: bool) -> Self {
        Self { session, id, text: None, loaded_rev: f64::NAN, text_asked: None, activity: None, final_fetched: false, inline, compact: false }
    }

    pub(super) fn cache_entry(&self) -> Option<AgentCache> {
        self.text.clone().flatten().map(AgentCache)
    }

    pub(super) fn text_arrived(&mut self) {
        if let Some((rev, _)) = self.text_asked.take() {
            self.loaded_rev = rev;
        }
    }

    // Polling is needed while steps stream, while the text is behind its row, or before the final steps fetch.
    fn needs_poll(&self, agent: &AgentRow) -> bool {
        let steps = !self.compact && has_activity(agent) && (live(agent) || !self.final_fetched);
        steps || agent.rev != self.loaded_rev
    }

    // A delta settles entries already shown and appends new ones; a lower rev starts over (web `putAgentActivity`).
    pub(super) fn observe_activity(&mut self, session_id: &str, subs: &[WatchSub]) {
        if self.session != session_id {
            return;
        }
        let Some(sub) = subs.iter().find(|sub| sub.aid == self.id) else {
            self.activity.get_or_insert_with(Activity::default);
            return;
        };
        let activity = self.activity.get_or_insert_with(Activity::default);
        if activity.rev > 0. && sub.rev >= activity.rev {
            for entry in &sub.entries {
                match activity.entries.iter_mut().find(|known| known.id == entry.id) {
                    Some(known) => *known = entry.clone(),
                    None => activity.entries.push(entry.clone()),
                }
            }
        } else {
            activity.entries.clone_from(&sub.entries);
            activity.more = sub.more;
        }
        activity.rev = sub.rev;
        let cut = activity.entries.len().saturating_sub(ACTIVITY_KEEP);
        if cut > 0 {
            activity.entries.drain(..cut);
            activity.more += cut as f64;
        }
    }
}

// Direct Codex/OpenCode runs and relayed Claude subagents stream their steps.
fn has_activity(agent: &AgentRow) -> bool {
    matches!(agent.kind, AgentRowKind::Codex | AgentRowKind::Opencode)
        || (agent.kind == AgentRowKind::Claude && agent.relay.is_some() && agent.parent.is_none())
}

pub(super) fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.
}

// A 0..1 fraction that never panics: NaN and infinities from a zero span or a clock jump read as 0 or 1.
fn unit(value: f64) -> f64 {
    if value.is_nan() { 0. } else { value.max(0.).min(1.) }
}

// A gantt bar's left edge and width on the axis, at least 0.6% wide and never past its end.
fn bar_extent(start: f64, end: f64, t0: f64, span: f64) -> (f64, f64) {
    let left = unit((start - t0) / span);
    let room = (1. - left).max(0.);
    (left, unit((end - start) / span).max(0.006).min(room))
}

fn squash(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn hhmm(at: f64) -> String {
    local_time::clock(at).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum StopMark {
    Stopping,
    Failed,
}

impl Desktop {
    // One stop state per agent, shared by the docked row and the full-screen header.
    pub(super) fn stop_mark(&self, session: &str, agent: &AgentRow) -> Option<StopMark> {
        let at = self.panel_ui.agent_stops.get(&format!("{session}|{}", agent.id))?;
        live(agent).then(|| {
            if at.elapsed().as_millis() >= STOP_WAIT_MS { StopMark::Failed } else { StopMark::Stopping }
        })
    }

    // Web `stopAgent`: "Stopping…" until the row ends, "Did not stop" if it still runs after 8 s.
    pub(super) fn stop_agent(&mut self, session: String, id: &str, cx: &mut Context<Self>) {
        let Some(agent) = self.agents().find(|a| a.id == id) else {
            return;
        };
        let Some(task_id) = agent.task_id.clone().filter(|_| agent.can_stop && live(agent)) else {
            return;
        };
        // A stop already on its way is not sent again; "Did not stop" may retry.
        if !self.can_write() || !self.is_selected(&session) || self.stop_mark(&session, agent) == Some(StopMark::Stopping) {
            return;
        }
        if self.request(ClientMessage::StopTask { session_id: session.clone(), task_id }) {
            self.panel_ui.agent_stops.insert(format!("{session}|{id}"), std::time::Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(STOP_WAIT_MS as u64 + 50)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        cx.notify();
    }

    pub(crate) fn sync_expanded_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_agent_poll(cx);
        self.sync_agent_stops();
        let full = self.panel_ui.expanded && self.panel == PanelId::Agents;
        if self.inline_log_open() && (!full || self.panel_ui.agent_detail.as_ref()
            .is_none_or(|detail| !self.is_selected(&detail.session))) {
            self.close_process_log();
        }
        if !full || !self.store.connected() {
            return;
        }
        let Some(session) = self.store.current.as_ref() else {
            return;
        };
        let cleared = self.panel_ui.agent_cleared.get(session);
        let eligible = || {
            self.agents().filter(|agent| {
                !agent.main
                    && (live(agent)
                        || cleared.and_then(|ids| ids.get(&agent.id)) != Some(&agent.started_at))
            })
        };
        if self.panel_ui.agent_pane.is_some()
            && self.panel_ui.agent_detail.as_ref().is_some_and(|detail| {
                &detail.session == session && eligible().any(|agent| agent.id == detail.id)
            })
        {
            return;
        }
        // The newest running subagent in start order, else the newest (web `AgentsFull`'s default pick).
        let mut subs: Vec<_> = eligible().collect();
        subs.sort_by(|a, b| a.started_at.total_cmp(&b.started_at));
        let id = subs
            .iter()
            .rev()
            .find(|agent| live(agent))
            .or(subs.last())
            .map(|agent| agent.id.clone());
        if let Some(id) = id {
            self.open_agent_inline(id, window, cx);
        } else if self.panel_ui.agent_pane.take().is_some() {
            self.close_process_log();
            self.panel_ui.agent_detail = None;
        }
    }

    pub(super) fn open_agent_detail(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        let Some(agent) = self.agents().find(|agent| agent.id == id) else {
            return;
        };
        let name = agent.name.clone();
        let detail = self.panel_ui.agent_detail.take()
            .filter(|detail| detail.compact && detail.session == session && detail.id == id);
        let mut detail = match detail {
            Some(detail) => detail,
            None => self.fresh_agent_detail(session, id, false, false),
        };
        detail.compact = false;
        self.panel_ui.agent_detail = Some(detail);
        self.panel_ui.agent_pane = None;
        self.request_agent_detail();
        let view = AgentView::new(false, window, cx);
        let desktop = cx.weak_entity();
        let p = self.palette;
        window.open_dialog(cx, move |dialog, window, cx| {
            let desktop = desktop.clone();
            kit::compact_frame(dialog, 720., p, window, cx)
                .on_ok(|_, _, _| false)
                .child(kit::titled_body(name.clone(), p).child(view.clone()))
                .on_close(move |_, _, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        let keep = app.panel_ui.agent_detail.as_ref().is_some_and(|detail| {
                            app.panel_ui.agent.as_ref().is_some_and(|(session, id)| {
                                session == &detail.session && id == &detail.id
                            })
                        });
                        if keep && let Some(detail) = &mut app.panel_ui.agent_detail {
                            detail.compact = true;
                        } else {
                            app.panel_ui.agent_detail = None;
                        }
                        cx.notify();
                    });
                })
        });
    }

    pub(super) fn toggle_compact_agent(&mut self, id: String, open: bool, cx: &mut Context<Self>) {
        if open {
            self.panel_ui.agent = None;
            if self.panel_ui.agent_detail.as_ref().is_some_and(|detail| detail.compact) {
                self.panel_ui.agent_detail = None;
            }
        } else if let Some(session) = self.store.current.clone() {
            self.panel_ui.agent = Some((session.clone(), id.clone()));
            let detail = self.fresh_agent_detail(session, id, false, true);
            self.panel_ui.agent_detail = Some(detail);
            self.request_agent_detail();
        }
        cx.notify();
    }

    // The full view's detail pane: the picked agent's header and its run read as a chat.
    pub(super) fn open_agent_inline(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        if self.panel_ui.agent_pane.is_some()
            && self.panel_ui.agent_detail.as_ref().is_some_and(|d| d.session == session && d.id == id)
        {
            return;
        }
        self.close_process_log();
        self.panel_ui.agent_detail = Some(self.fresh_agent_detail(session, id, true, false));
        self.request_agent_detail();
        self.panel_ui.agent_pane = Some(AgentView::new(true, window, cx));
        cx.notify();
    }

    // A finished agent whose row rev still equals the cached text's rev gets that text at once: the server
    // bumps rev on every text change. Steps have no such proof, so views that show them load as before.
    fn fresh_agent_detail(&mut self, session: String, id: String, inline: bool, compact: bool) -> AgentDetail {
        let proof = self.agents().find(|agent| agent.id == id)
            .filter(|agent| !live(agent) && (compact || !has_activity(agent)))
            .map(|agent| agent.rev);
        let mut detail = AgentDetail::new(session, id, inline);
        detail.compact = compact;
        if let Some(rev) = proof
            && let Some(AgentCache(text)) = self.panel_ui.agent_cache.get(&(detail.session.clone(), detail.id.clone()))
            && text.rev == rev
        {
            detail.text = Some(Some(text.clone()));
        }
        detail
    }

    // Asks for the text (marked loaded only when it arrives) and the steps; runs on open and after a send.
    fn request_agent_detail(&mut self) {
        let Some(detail) = &self.panel_ui.agent_detail else {
            return;
        };
        let (session_id, id) = (detail.session.clone(), detail.id.clone());
        let compact = detail.compact;
        let since = detail.activity.as_ref().map_or(0., |activity| activity.rev);
        let Some((rev, running, activity)) = self
            .agents()
            .find(|agent| agent.id == id)
            .map(|agent| (agent.rev, live(agent), has_activity(agent)))
        else {
            return;
        };
        let asked = self.request(ClientMessage::AgentLoad { session_id: session_id.clone(), id: id.clone() });
        let fetched = activity && !compact && self.request(ClientMessage::AgentActivity { session_id, since: vec![(id, since)] });
        if let Some(detail) = &mut self.panel_ui.agent_detail {
            if asked {
                detail.text_asked = Some((rev, std::time::Instant::now()));
            }
            detail.final_fetched |= fetched && !running;
        }
    }

    // Keeps exactly one poller for the open detail: it starts with the view and stops on close,
    // finish, session change or disconnect; a reconnect render starts it again (web `useRunActivity`).
    fn sync_agent_poll(&mut self, cx: &mut Context<Self>) {
        let full = self.panel_ui.expanded && self.panel == PanelId::Agents && self.panel_ui.agent_pane.is_some();
        let want = self.panel_ui.agent_detail.as_ref().and_then(|detail| {
            let shown = if detail.compact {
                !self.panel_ui.expanded && self.panel == PanelId::Agents
                    && self.panel_ui.agent.as_ref().is_some_and(|(session, id)| session == &detail.session && id == &detail.id)
            } else {
                !detail.inline || full
            };
            let agent = self.agents().find(|agent| agent.id == detail.id)?;
            (shown && self.store.connected() && self.is_selected(&detail.session) && detail.needs_poll(agent))
                .then(|| (detail.session.clone(), detail.id.clone()))
        });
        match (want, &self.panel_ui.agent_poll) {
            (Some((session, id)), Some((s, i, _))) if session == *s && id == *i => {}
            (Some((session, id)), _) => {
                self.panel_ui.agent_poll_gen += 1;
                let generation = self.panel_ui.agent_poll_gen;
                self.panel_ui.agent_poll = Some((session, id, generation));
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                        if !matches!(this.update(cx, |app, cx| app.poll_agent_detail(generation, cx)), Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
            }
            (None, Some(_)) => self.panel_ui.agent_poll = None,
            (None, None) => {}
        }
    }

    // One tick: the text again when its row moved (retried if no reply came), the steps while the run
    // is live and once more after it ends. Returns false when this poller should stop.
    fn poll_agent_detail(&mut self, generation: u64, cx: &mut Context<Self>) -> bool {
        let Some((session_id, id, current)) = self.panel_ui.agent_poll.clone() else {
            return false;
        };
        if current != generation {
            return false;
        }
        let state = self.panel_ui.agent_detail.as_ref().and_then(|detail| {
            let agent = self.agents().find(|agent| agent.id == detail.id)?;
            (detail.session == session_id && detail.id == id).then(|| {
                let since = detail.activity.as_ref().map_or(0., |activity| activity.rev);
                let retry = detail.text_asked.is_none_or(|(rev, at)| rev != agent.rev || at.elapsed() >= TEXT_RETRY);
                (agent.rev, live(agent), !detail.compact && has_activity(agent), since, retry && agent.rev != detail.loaded_rev)
            })
        });
        let Some((rev, running, activity, since, reload)) = state.filter(|_| self.store.connected()) else {
            self.panel_ui.agent_poll = None;
            cx.notify();
            return false;
        };
        if reload && self.request(ClientMessage::AgentLoad { session_id: session_id.clone(), id: id.clone() })
            && let Some(detail) = &mut self.panel_ui.agent_detail
        {
            detail.text_asked = Some((rev, std::time::Instant::now()));
        }
        let fetch = activity && (running || self.panel_ui.agent_detail.as_ref().is_some_and(|d| !d.final_fetched));
        let fetched = fetch && self.request(ClientMessage::AgentActivity { session_id, since: vec![(id.clone(), since)] });
        if let Some(detail) = &mut self.panel_ui.agent_detail {
            // A run that starts again needs its own final fetch when it ends.
            detail.final_fetched = if running { false } else { detail.final_fetched || fetched };
        }
        let more = self
            .panel_ui
            .agent_detail
            .as_ref()
            .zip(self.agents().find(|agent| agent.id == id))
            .is_some_and(|(detail, agent)| detail.needs_poll(agent));
        if !more {
            self.panel_ui.agent_poll = None;
        }
        more
    }

    // Capture-only: "panel:agents:log" opens the picked agent's first log, "panel:agents:keys:up+up" presses
    // arrows on the picked timeline row, "panel:agents:stop" clicks Stop twice, ":leave" exits full screen.
    pub(super) fn capture_agents_hook(&mut self, view: &str, window: &mut Window, cx: &mut Context<Self>) {
        let action = view["panel:agents:".len()..].to_owned();
        self.panel = PanelId::Agents;
        cx.spawn_in(window, async move |desktop, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            let keys: Vec<String> = action.strip_prefix("keys:").map_or_else(Vec::new, |keys| keys.split('+').map(str::to_owned).collect());
            let _ = desktop.update_in(cx, |app, window, cx| {
                let session = app.store.current.clone().unwrap_or_default();
                let picked = app.panel_ui.agent_detail.as_ref().map(|detail| detail.id.clone());
                match action.as_str() {
                    "log" => {
                        let task = picked.as_deref().and_then(|id| {
                            app.processes()
                                .find(|proc| proc.owner.as_ref().and_then(|owner| owner.id.as_deref()) == Some(id))
                                .map(|proc| proc.id.clone())
                        });
                        if let Some(task) = task {
                            app.open_process_log_inline(session, task, cx);
                        }
                    }
                    "leave" => {
                        app.panel_ui.expanded = false;
                        cx.notify();
                    }
                    "stop" => {
                        if let Some(id) = picked {
                            app.stop_agent(session.clone(), &id, cx);
                            app.stop_agent(session, &id, cx);
                        }
                    }
                    _ => {
                        let handle = picked.and_then(|id| app.panel_ui.agent_row_focus.borrow().get(&id).cloned());
                        if let Some(handle) = handle {
                            handle.focus(window, cx);
                        }
                    }
                }
            });
            for key in keys {
                cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                let _ = cx.update(|window, cx| {
                    if let Ok(stroke) = gpui::Keystroke::parse_with_os(&key, cx.platform_info().os) {
                        window.dispatch_keystroke(stroke, cx);
                    }
                });
            }
        })
        .detach();
    }

    // Stop records go when their agent ends or leaves the panel.
    fn sync_agent_stops(&mut self) {
        if self.panel_ui.agent_stops.is_empty() {
            return;
        }
        let Some(session) = self.store.current.clone() else {
            return;
        };
        let running: HashSet<String> = self.agents().filter(|agent| live(agent)).map(|agent| format!("{session}|{}", agent.id)).collect();
        self.panel_ui.agent_stops.retain(|key, _| !key.starts_with(&format!("{session}|")) || running.contains(key));
    }

    // Web `AgentsFull`: agents in start order on one time axis beside the picked one's chat.
    pub(super) fn render_agents_full(
        &self,
        rows: Vec<&AgentRow>,
        query: &str,
        now: f64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let ui = self.text_scale.size(TypeRole::Ui);
        let meta = self.text_scale.size(TypeRole::Meta);
        let caption = self.text_scale.size(TypeRole::Caption);
        let faint = p.appearance.color("--faint").unwrap_or(p.muted);
        let decor = p.appearance.color("--decor").unwrap_or(faint);
        let coral = p.appearance.color("--coral").unwrap_or(p.accent);
        let hover = p.appearance.color("--hover").unwrap_or(p.line);
        let surface2 = p.appearance.color("--surface2").unwrap_or(p.soft);
        let session = self.store.current.clone().unwrap_or_default();
        let mut order = rows;
        order.sort_by(|a, b| a.started_at.total_cmp(&b.started_at));
        let picked = self
            .panel_ui
            .agent_detail
            .as_ref()
            .filter(|detail| detail.session == session && self.panel_ui.agent_pane.is_some())
            .map(|detail| detail.id.clone());
        let t0 = order.iter().map(|a| a.started_at).filter(|t| t.is_finite()).fold(f64::INFINITY, f64::min);
        let t0 = if t0.is_finite() { t0 } else { now };
        let t1 = order
            .iter()
            .map(|a| a.ended_at.unwrap_or(now))
            .filter(|t| t.is_finite())
            .fold(t0 + 1000., f64::max);
        // The axis snaps to round lengths, so running bars grow instead of the chart rescaling every tick.
        let want = (t1 - t0) * 1.05;
        let span = AXIS_STEPS
            .iter()
            .map(|m| m * 60_000.)
            .find(|step| *step >= want)
            .unwrap_or_else(|| (want / 3_600_000.).ceil() * 3_600_000.)
            .max(60_000.);
        let now_at = unit((now - t0) / span);
        let ids: Vec<String> = order.iter().map(|a| a.id.clone()).collect();
        let count = order.len();
        let focus: Vec<gpui::FocusHandle> = {
            let mut handles = self.panel_ui.agent_row_focus.borrow_mut();
            handles.retain(|id, _| ids.contains(id));
            ids.iter().map(|id| handles.entry(id.clone()).or_insert_with(|| cx.focus_handle()).clone()).collect()
        };
        let rows = order.iter().enumerate().map(|(index, agent)| {
            let selected = picked.as_deref() == Some(agent.id.as_str());
            let running = live(agent);
            let hot = agent.state == AgentState::Waiting;
            let (left, width) = bar_extent(agent.started_at, agent.ended_at.unwrap_or(now), t0, span);
            let bar = match agent.state {
                AgentState::Running | AgentState::Waiting => coral,
                AgentState::Failed => p.red,
                AgentState::Stopped => decor,
                _ => p.ink.opacity(if selected { 1. } else { 0.75 }),
            };
            let elapsed = duration(crate::display_time::run_time(agent.started_at, agent.ended_at, now));
            let bar_tip = trf(
                if running { "Started {time} · running {duration}" } else { "Started {time} · ran {duration}" },
                &[("time", &hhmm(agent.started_at)), ("duration", &elapsed)],
            );
            let id = agent.id.clone();
            let model = if agent.kind == AgentRowKind::Workflow {
                format!("{} · {}", tr("workflow"), model_line(agent))
            } else {
                model_line(agent)
            };
            let live_line = running.then(|| {
                let steps = agent.steps.as_ref().map_or_else(String::new, |s| format!("{} · ", steps_text(s, now)));
                format!("{steps}{}", agent.now)
            });
            div()
                .id(format!("tl-{}", agent.id))
                .role(Role::Button)
                .aria_label(agent.name.clone())
                .aria_selected(selected)
                .track_focus(&focus[index])
                .tab_stop(true)
                .flex()
                .flex_col()
                .w_full()
                .px(px(10.))
                .py(px(9.))
                .rounded(px(9.))
                .text_size(ui)
                .cursor_pointer()
                .when(selected, |row| row.bg(p.soft))
                .when(!selected, |row| row.hover(|row| row.bg(surface2)))
                .focus_visible(|row| row.border_1().border_color(p.accent))
                .on_click(cx.listener(move |app, _, window, cx| app.open_agent_inline(id.clone(), window, cx)))
                // Arrow keys walk the rows and open what they land on, moving focus with the pick (web `onKey`).
                // Rows hold no inputs, so the composer and search never see these keys.
                .on_key_down(cx.listener({
                    let (ids, focus) = (ids.clone(), focus.clone());
                    move |app, event: &gpui::KeyDownEvent, window, cx| {
                        let keys = &event.keystroke;
                        if keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform || keys.modifiers.shift {
                            return;
                        }
                        let step: isize = match keys.key.as_str() {
                            "down" => 1,
                            "up" => -1,
                            _ => return,
                        };
                        let next = (index as isize + step).clamp(0, ids.len() as isize - 1) as usize;
                        cx.stop_propagation();
                        app.open_agent_inline(ids[next].clone(), window, cx);
                        focus[next].focus(window, cx);
                    }
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .w(px(20.))
                                .flex_none()
                                .text_right()
                                .text_size(meta)
                                .text_color(faint)
                                .child((index + 1).to_string()),
                        )
                        .child(self.agent_state_icon(agent, false))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .when(agent.parent.is_some(), |name| name.pl(px(12.)))
                                .child(div().truncate().font_weight(gpui::FontWeight::SEMIBOLD).child(agent.name.clone()))
                                .child(div().truncate().text_size(meta).text_color(faint).child(model))
                                .children(live_line.map(|line| {
                                    div().truncate().text_size(meta).text_color(faint).child(line)
                                })),
                        )
                        .child(
                            div()
                                .w(px(74.))
                                .flex_none()
                                .text_right()
                                .whitespace_nowrap()
                                .text_size(meta)
                                .text_color(if hot { p.accent_text } else { faint })
                                .child(if hot { tr("needs you").to_owned() } else { elapsed }),
                        ),
                )
                .when(!agent.main, |row| {
                    row.child(WideTimeline(
                        div()
                            .id("agent-time-bar")
                            .mt(px(8.))
                            .ml(px(56.))
                            .relative()
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(if selected { hover } else { p.soft })
                            .when(now_at < 1., |bar| {
                                bar.child(gpui::canvas(move |bounds, window, cx| {
                                    let width = f64::from(f32::from(bounds.size.width) * window.scale_factor());
                                    if width > 0. {
                                        let ms_per_pixel = span / width;
                                        let column = ((now - t0) / ms_per_pixel + 0.5).floor();
                                        let at = t0 + (column + 0.5) * ms_per_pixel;
                                        crate::display_time::redraw_at(at, window, cx);
                                    }
                                }, |_, _, _, _| {}).absolute().inset_0())
                            })
                            .tooltip(move |window, cx| {
                                crate::theme::Tip::new(bar_tip.clone()).build(window, cx)
                            })
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(relative(left as f32))
                                    .w(relative(width as f32))
                                    .rounded(px(3.))
                                    .bg(bar),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-17.))
                                    .bottom(px(-17.))
                                    .left(relative(now_at as f32))
                                    .w_0()
                                    .border_l_1()
                                    .border_dashed()
                                    .border_color(coral.opacity(0.45)),
                            )
                            .into_any_element(),
                    ))
                })
        });
        let axis = (count > 0).then(|| WideTimeline(
            div()
                .flex()
                .justify_between()
                .mt(px(4.))
                .ml(px(66.))
                .mr(px(10.))
                .text_size(caption)
                .text_color(faint)
                .child(hhmm(t0))
                .child(hhmm(t0 + span / 2.))
                .child(hhmm(t0 + span))
                .into_any_element(),
        ));
        let timeline = div()
            .id("agent-timeline")
            .role(Role::Group)
            .aria_label(tr("Agents"))
            .size_full()
            .overflow_y_scroll()
            .pt(px(10.))
            .px(px(12.))
            .pb(px(16.))
            .children(rows)
            .children(axis)
            .when(count == 0 && !query.is_empty(), |list| {
                list.child(div().p(px(10.)).text_color(p.muted).child(trf("No agent touched “{query}”", &[("query", &query)])))
            });
        let processes = picked.as_deref().and_then(|id| self.render_processes(Some(id), "", now, cx));
        let detail = picked.as_ref().and_then(|_| {
            self.render_inline_log(now, cx)
                .or_else(|| self.panel_ui.agent_pane.clone().map(|view| view.into_any_element()))
        });
        AgentTimeline {
            border: p.soft,
            timeline: timeline.into_any_element(),
            detail: div().flex().flex_col().flex_1().min_w_0().min_h_0()
                .children(processes)
                .child(div().flex_1().min_h_0().children(detail))
                .into_any_element(),
        }.into_any_element()
    }
}

// One run read as a chat; the items mirror the web's `itemsOf` and report rules.
// Steps borrow the retained activity, so a render copies only the entries the live message rewrites.
enum Item<'a> {
    Say { key: String, text: String, faint: bool, capped: bool, streaming: bool, report: bool },
    Steps { key: String, list: Vec<Cow<'a, WatchEntry>> },
    Follow { key: String, at: f64, text: String },
}

fn items_of<'a>(entries: Vec<Cow<'a, WatchEntry>>, follows: &[(f64, String)]) -> Vec<Item<'a>> {
    let mut out = Vec::new();
    let mut keys = HashSet::new();
    let mut next = 0;
    let mut flush = |out: &mut Vec<Item>, up_to: f64| {
        while next < follows.len() && follows[next].0 <= up_to {
            let (at, text) = &follows[next];
            out.push(Item::Follow { key: format!("f:{at}"), at: *at, text: text.clone() });
            next += 1;
        }
    };
    for entry in entries {
        if let Some(at) = entry.at {
            flush(&mut out, at);
        }
        if entry.k == WatchKind::Text {
            let key = match &entry.mid {
                Some(mid) if !keys.contains(&format!("m:{mid}")) => format!("m:{mid}"),
                _ => format!("m:{}", entry.id),
            };
            keys.insert(key.clone());
            out.push(Item::Say {
                key,
                faint: entry.t.is_none(),
                text: entry.t.clone().or(entry.s.clone()).unwrap_or_default(),
                capped: entry.cut.is_some(),
                streaming: false,
                report: false,
            });
            continue;
        }
        match out.last_mut() {
            Some(Item::Steps { list, .. }) => list.push(entry),
            _ => out.push(Item::Steps { key: format!("s:{}", entry.id), list: vec![entry] }),
        }
    }
    flush(&mut out, f64::INFINITY);
    out
}

// The trailing messages that make up the report, so they turn into it instead of repeating it.
fn report_span(items: &[Item], report: &str) -> Option<(usize, usize)> {
    let mut end = items.len();
    while end > 0 && matches!(items[end - 1], Item::Follow { .. }) {
        end -= 1;
    }
    let Some(Item::Say { capped: last_capped, .. }) = items.get(end.checked_sub(1)?) else {
        return None;
    };
    let wanted = squash(report);
    let mut body = String::new();
    for index in (end.saturating_sub(REPORT_PARTS)..end).rev() {
        let Item::Say { text, faint: false, .. } = &items[index] else {
            return None;
        };
        body = squash(text) + &body;
        if if *last_capped { wanted.starts_with(&body) } else { body == wanted } {
            return Some((index, end));
        }
    }
    None
}

fn route_note(agent: &AgentRow) -> &'static str {
    let running = live(agent);
    if agent.relay.is_some() {
        return tr("Goes to the main agent, which is asked to pass it on with SendMessage.");
    }
    match (agent.kind.clone(), running) {
        (AgentRowKind::Codex, true) => tr("Codex reads it during its current turn."),
        (AgentRowKind::Codex, false) => tr("Codex starts a new turn with it."),
        (AgentRowKind::Opencode, true) => tr("OpenCode reads it during its current turn."),
        (AgentRowKind::Opencode, false) => tr("OpenCode starts a new turn with it."),
        (_, true) => tr("Claude reads it after its current step."),
        (_, false) => tr("Claude starts a new turn with it."),
    }
}

fn out_tail(out: &str) -> String {
    let lines: Vec<_> = out.trim_end_matches('\n').lines().collect();
    lines[lines.len().saturating_sub(6)..].join("\n")
}

pub(super) struct AgentView {
    desktop: Entity<Desktop>,
    draft: Entity<TextareaState>,
    // Inside the full-screen Agents pane instead of a dialog.
    inline: bool,
    scroll: ScrollHandle,
    open_steps: HashSet<String>,
    all_steps: HashSet<String>,
    prompt_all: bool,
    files_open: bool,
    // The agent whose first scroll (report or newest line) already ran.
    placed: Option<String>,
    follow_live: bool,
    pending: VecDeque<PendingFollowUp>,
    acknowledged: VecDeque<f64>,
    send_error: Option<String>,
    placeholder_for: Option<String>,
}

struct PendingFollowUp {
    at: f64,
    after: f64,
    text: String,
    relay: bool,
}

impl AgentView {
    fn new(inline: bool, window: &mut Window, cx: &mut Context<Desktop>) -> Entity<Self> {
        let desktop = cx.entity();
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr("Message the agent"))
                .auto_grow(1, 6)
                .submit_on_enter(true)
        });
        cx.new(|cx: &mut Context<Self>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            if !inline {
                let focus = draft.focus_handle(cx);
                cx.on_focus(&focus, window, |_, _, cx| cx.notify()).detach();
                cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
            }
            cx.subscribe_in(&draft, window, |view, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => view.send(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }
            })
            .detach();
            Self {
                desktop,
                draft,
                inline,
                scroll: ScrollHandle::new(),
                open_steps: HashSet::new(),
                all_steps: HashSet::new(),
                prompt_all: false,
                files_open: false,
                placed: None,
                follow_live: true,
                pending: VecDeque::new(),
                acknowledged: VecDeque::new(),
                send_error: None,
                placeholder_for: None,
            }
        })
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.draft.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let pending = self.desktop.update(cx, |app, cx| {
            let Some(detail) = &app.panel_ui.agent_detail else {
                return None;
            };
            let agent = app.agents().find(|agent| agent.id == detail.id)?;
            if !app.can_write()
                || !app.is_selected(&detail.session)
                || !agent.can_message
            {
                return None;
            }
            let after = detail.text.as_ref().and_then(Option::as_ref)
                .and_then(|text| text.follow_ups.last()).map_or(0., |item| item.at);
            let relay = agent.relay.is_some();
            let sent = app.request(ClientMessage::AgentMessage {
                session_id: detail.session.clone(),
                agent_id: detail.id.clone(),
                text: text.clone(),
            });
            if sent {
                app.request_agent_detail();
            }
            cx.notify();
            sent.then_some(PendingFollowUp { at: now_ms(), after, text, relay })
        });
        if let Some(pending) = pending {
            if self.pending.len() == 5 {
                self.pending.pop_front();
            }
            self.pending.push_back(pending);
            self.send_error = None;
            self.draft.update(cx, |draft, cx| draft.set_value("", window, cx));
            self.follow_live = true;
            self.scroll.scroll_to_bottom();
        } else {
            self.send_error = Some(tr("Not connected. Your message is still here; try again.").to_owned());
        }
        cx.notify();
    }

    fn toggle_step(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.open_steps.remove(&key) {
            self.open_steps.insert(key);
        }
        cx.notify();
    }
}

struct Look {
    ink: Hsla,
    muted: Hsla,
    faint: Hsla,
    soft: Hsla,
    line: Hsla,
    red: Hsla,
    green: Hsla,
    decor: Hsla,
    ui: gpui::Pixels,
    meta: gpui::Pixels,
    caption: gpui::Pixels,
    scale: f32,
}

impl AgentView {
    fn render_header(&self, app: &Desktop, agent: &AgentRow, session: &str, look: &Look, cx: &Context<Self>) -> gpui::Div {
        let running = live(agent);
        let now = now_ms();
        let stop = app.stop_mark(session, agent);
        let what = if agent.main {
            tr("Stop turn")
        } else if agent.kind == AgentRowKind::Workflow {
            tr("Stop workflow")
        } else {
            tr("Stop agent")
        };
        let state_line = if agent.state == AgentState::Waiting {
            tr("needs you").to_owned()
        } else if running {
            trf("running {duration}", &[("duration", &duration(crate::display_time::run_time(agent.started_at, None, now)))])
        } else {
            let ran = agent
                .duration_ms
                .unwrap_or_else(|| agent.ended_at.unwrap_or(agent.started_at) - agent.started_at);
            let key = match agent.state {
                AgentState::Done => "done in {duration}",
                AgentState::Failed => "failed in {duration}",
                _ => "stopped in {duration}",
            };
            trf(key, &[("duration", &duration(ran))])
        };
        let mut meta: Vec<AnyElement> = vec![div().child(model_line(agent)).into_any_element()];
        if let Some(tier) = tier_label(agent) {
            meta.push(
                div()
                    .px(px(7.))
                    .rounded_full()
                    .bg(look.soft)
                    .text_size(look.caption)
                    .text_color(look.muted)
                    .child(tier)
                    .into_any_element(),
            );
        }
        if running {
            let steps = agent.steps.as_ref().map_or_else(String::new, |s| format!("{} · ", steps_text(s, now)));
            meta.push(div().child(format!("{steps}{}", agent.now)).into_any_element());
        }
        meta.push(div().child(state_line).into_any_element());
        if let Some(quiet) = quiet_for(agent, now) {
            let amber = app.palette.amber;
            meta.push(div().text_color(amber).child(trf("· quiet {duration}", &[("duration", &rough_duration(quiet, now))])).into_any_element());
        }
        if !agent.main {
            meta.push(div().child(trf("started {time}", &[("time", &hhmm(agent.started_at))])).into_any_element());
        }
        if let Some(tokens) = agent.tokens {
            let window = agent.window.map_or_else(String::new, |w| format!("/{}", token_count(w)));
            meta.push(div().child(trf("{used}{window} context", &[("used", &token_count(tokens)), ("window", &window)])).into_any_element());
        }
        if let Some(used) = agent.used.filter(|used| *used > 0.) {
            meta.push(div().child(trf("{count} tokens used", &[("count", &token_count(used))])).into_any_element());
        }
        if let Some(calls) = agent.tool_uses.filter(|calls| *calls > 0.) {
            meta.push(div().child(trf(if calls > 1. { "{n} tool calls" } else { "{n} tool call" }, &[("n", &calls)])).into_any_element());
        }
        let stop_button = (agent.can_stop && running).then(|| {
            let label = match stop {
                Some(StopMark::Stopping) => tr("Stopping…").to_owned(),
                Some(StopMark::Failed) => trf("Did not stop · {action}", &[("action", &what)]),
                None => what.to_owned(),
            };
            let (session, id) = (session.to_owned(), agent.id.clone());
            Button::new("stop-detail-agent")
                .cursor_pointer()
                .xsmall()
                .ghost()
                .text_size(look.meta)
                .text_color(look.muted)
                .child(div().flex().items_center().gap(px(6.)).child(stop_square(look.muted)).child(label))
                .accessibility_label(trf("Stop {name}", &[("name", &agent.name)]))
                .disabled(!app.can_write() || stop == Some(StopMark::Stopping))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.desktop.update(cx, |app, cx| app.stop_agent(session.clone(), &id, cx));
                }))
        });
        div()
            .flex_none()
            .pt(px(18.))
            .pb(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(18. * look.scale))
                    .child(app.agent_state_icon(agent, true))
                    .child(
                        div()
                            .id("agent-pane-title")
                            .role(Role::Heading)
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(agent.name.clone()),
                    )
                    .when(agent.kind == AgentRowKind::Workflow, |row| {
                        row.child(
                            div().px(px(7.)).rounded_full().bg(look.soft).text_size(look.caption).text_color(look.muted).child(tr("workflow")),
                        )
                    })
                    .child(div().flex_1())
                    .children(stop_button),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(16.))
                    .gap_y(px(4.))
                    .mt(px(6.))
                    .ml(px(26.))
                    .text_size(look.meta)
                    .text_color(look.faint)
                    .children(meta),
            )
    }

    fn render_step(&self, entry: &WatchEntry, running: bool, look: &Look, cx: &Context<Self>) -> AnyElement {
        let s = entry.s.clone().unwrap_or_default();
        let verb = match entry.k {
            WatchKind::Error => tr("error").to_owned(),
            WatchKind::Note => tr("step").to_owned(),
            _ => entry.verb.clone().unwrap_or_else(|| tr(match &entry.k {
                WatchKind::Agent => "agent",
                WatchKind::Permission => "permission",
                _ => "tool",
            }).to_owned()),
        };
        let row = |content: gpui::Div| content.flex().items_baseline().gap(px(8.)).min_w_0().mx(px(-6.)).px(px(6.)).py(px(4.)).rounded(px(6.));
        let verb_cell = |bad: bool| {
            div().flex_none().min_w(px(48.)).text_size(look.caption).text_color(if bad { look.red } else { look.faint }).child(verb.clone())
        };
        if entry.k == WatchKind::Note {
            let count = entry.n.map_or_else(String::new, |n| format!("{}/{n} · ", entry.d.unwrap_or_default()));
            return row(div())
                .child(verb_cell(false))
                .child(div().flex_1().min_w_0().truncate().text_color(look.muted).child(format!("{count}{s}")))
                .into_any_element();
        }
        let file = entry.k == WatchKind::Tool
            && matches!(entry.verb.as_deref(), Some("read" | "edit" | "write"))
            && !s.is_empty()
            && !s.starts_with('~');
        let busy = running && entry.end.is_none() && matches!(entry.k, WatchKind::Tool | WatchKind::Agent);
        let exit = entry.exit.filter(|exit| *exit != 0.);
        let bad = entry.err.is_some() || exit.is_some() || entry.k == WatchKind::Error;
        let took = entry.end.zip(entry.at).map(|(end, at)| end - at);
        let wide = entry.desc.is_some() || s.chars().count() > 60;
        let more = wide || entry.why.is_some() || entry.out.is_some() || file;
        let open = self.open_steps.contains(&entry.id);
        let mono = entry.verb.as_deref() == Some("run") && entry.desc.is_none();
        let line = row(div())
            .text_color(if open { look.ink } else { look.muted })
            .when(open, |row| row.bg(look.soft))
            .child(verb_cell(bad))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(look.ink)
                    .when(mono, |cell| cell.font_family(CODE_FONT))
                    .child(entry.desc.clone().unwrap_or_else(|| s.clone())),
            )
            .children(entry.add.map(|add| {
                div()
                    .flex_none()
                    .flex()
                    .gap(px(4.))
                    .font_family(CODE_FONT)
                    .child(div().text_color(look.green).child(format!("+{add}")))
                    .child(div().text_color(look.red).child(format!("−{}", entry.rm.unwrap_or_default())))
            }))
            .when(busy, |row| row.child(div().flex_none().text_size(look.caption).text_color(look.faint).child(tr("running"))))
            .map(|row| match exit {
                Some(exit) => row.child(div().flex_none().text_size(look.caption).text_color(look.red).child(trf("exit {code}", &[("code", &exit)]))),
                None if entry.err.is_some() => {
                    row.child(div().flex_none().text_size(look.caption).text_color(look.red).child(tr("failed")))
                }
                None => row,
            })
            .when(more, |row| {
                row.child(
                    div().flex_none().self_center().text_color(look.faint).child(
                        crate::dock::chrome_icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                            .with_size(gpui_component::Size::Size(px(10.))),
                    ),
                )
            });
        let key = entry.id.clone();
        let line = if more {
            line.id(format!("step-{}", entry.id))
                .role(Role::Button)
                .aria_expanded(open)
                .cursor_pointer()
                .hover(|row| row.bg(look.soft).text_color(look.ink))
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_step(key.clone(), cx)))
                .into_any_element()
        } else {
            line.into_any_element()
        };
        let path = s.clone();
        div()
            .child(line)
            .when(open, |step| {
                step.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .mt(px(4.))
                        .mb(px(8.))
                        .ml(px(56.))
                        .text_size(look.meta)
                        .text_color(look.muted)
                        .when(wide, |det| {
                            det.child(
                                div()
                                    .text_color(look.ink)
                                    .whitespace_normal()
                                    .when(entry.verb.as_deref() == Some("run") || file, |d| d.font_family(CODE_FONT))
                                    .child(s.clone()),
                            )
                        })
                        .children(entry.why.clone().map(|why| div().text_color(look.red).whitespace_normal().child(why)))
                        .children(entry.out.as_ref().map(|out| {
                            div()
                                .px(px(8.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .bg(look.soft)
                                .font_family(CODE_FONT)
                                .text_size(look.caption)
                                .whitespace_normal()
                                .children(out_tail(out).lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>())
                        }))
                        .when(took.is_some() || file, |det| {
                            det.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .text_size(look.caption)
                                    .text_color(look.faint)
                                    .children(took.map(|ms| {
                                        if ms < 1000. { tr("took under 1s").to_owned() } else { trf("took {duration}", &[("duration", &duration(ms))]) }
                                    }))
                                    .when(file, |row| {
                                        row.child(
                                            Button::new(format!("open-file-{}", entry.id))
                                                .cursor_pointer()
                                                .xsmall()
                                                .ghost()
                                                .text_size(look.meta)
                                                .text_color(look.muted)
                                                .label(tr("Open file"))
                                                .on_click(cx.listener(move |view, _, window, cx| {
                                                    let path = path.clone();
                                                    view.desktop.update(cx, |app, cx| {
                                                        app.open_file_view(&path, None, window, cx);
                                                    });
                                                })),
                                        )
                                    }),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    fn render_chat(&self, app: &Desktop, agent: &AgentRow, detail: &AgentDetail, look: &Look, cx: &Context<Self>) -> (Vec<AnyElement>, Option<usize>, bool) {
        let running = live(agent);
        let activity = has_activity(agent);
        let text = detail.text.as_ref().and_then(|text| text.as_ref());
        let mut report = text.and_then(|t| t.result.as_deref()).map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned);
        if report.is_some() && agent.error.as_ref().is_some_and(|error| squash(error) == squash(report.as_deref().unwrap_or_default())) {
            report = None;
        }
        let follows: Vec<(f64, String)> = text.map_or_else(Vec::new, |t| t.follow_ups.iter().map(|f| (f.at, f.text.clone())).collect());
        let loaded = text.is_some() && (!activity || detail.activity.is_some());
        let items = if activity {
            let live_msg = text.and_then(|t| t.live.as_ref()).and_then(|l| l.as_ref());
            let mut entries: Vec<Cow<WatchEntry>> = detail
                .activity
                .as_ref()
                .map_or(&[][..], |a| a.entries.as_slice())
                .iter()
                .filter(|e| !matches!(e.k, WatchKind::User | WatchKind::TurnEnd | WatchKind::Plan))
                .map(|e| {
                    let Some(lv) = live_msg.filter(|lv| e.mid.as_deref() == Some(lv.id.as_str())) else {
                        return Cow::Borrowed(e);
                    };
                    let mut e = e.clone();
                    let richer = (e.cut.is_some() || e.t.is_none())
                        && lv.text.trim().len() > e.t.as_ref().map_or(0, String::len);
                    e.at = e.at.map(|at| at.min(lv.at));
                    if richer {
                        e.t = Some(lv.text.trim().to_owned());
                        e.cut = lv.cut.clone();
                    }
                    Cow::Owned(e)
                })
                .collect();
            let unsaved = live_msg.filter(|lv| !lv.text.trim().is_empty() && !entries.iter().any(|e| e.mid.as_deref() == Some(lv.id.as_str())));
            if let Some(lv) = unsaved
                && let Ok(entry) = serde_json::from_value::<WatchEntry>(serde_json::json!({
                    "k": "text", "id": format!("live:{}", lv.id), "mid": lv.id, "at": lv.at, "t": lv.text.trim()
                }))
            {
                entries.push(Cow::Owned(entry));
            }
            let mut items = items_of(entries, &follows);
            if let Some(lv) = unsaved.filter(|_| running) {
                let key = format!("m:{}", lv.id);
                for item in &mut items {
                    if let Item::Say { key: k, streaming, .. } = item
                        && *k == key
                    {
                        *streaming = true;
                    }
                }
            }
            if let Some(report) = &report {
                match report_span(&items, report).filter(|_| !running) {
                    Some((start, end)) => {
                        let key = match &items[start] {
                            Item::Say { key, .. } => key.clone(),
                            _ => "report".to_owned(),
                        };
                        items.splice(start..end, [Item::Say { key, text: report.clone(), faint: false, capped: false, streaming: false, report: true }]);
                    }
                    None => items.push(Item::Say { key: "report".into(), text: report.clone(), faint: false, capped: false, streaming: false, report: true }),
                }
            }
            items
        } else {
            let mut items = items_of(Vec::new(), &follows);
            let body = report.clone().or_else(|| text.map(|t| t.text.trim().to_owned())).unwrap_or_default();
            if !body.is_empty() {
                items.push(Item::Say { key: "out".into(), text: body, faint: false, capped: false, streaming: running && report.is_none(), report: report.is_some() });
            }
            items
        };
        let last_steps = items.iter().rposition(|item| matches!(item, Item::Steps { .. }));
        let who = if agent.parent.is_some() || agent.kind == AgentRowKind::Workflow { tr("Prompt") } else { tr("Prompt from the main agent") };
        let mut out: Vec<AnyElement> = Vec::new();
        let mut report_at = None;
        let mono_scale = look.scale;
        if let Some(task) = text.map(|t| t.task.clone()).filter(|task| !task.is_empty()) {
            let long = task.chars().count() > PROMPT_FOLD || task.lines().count() > PROMPT_LINES;
            let folded = long && !self.prompt_all;
            out.push(
                div()
                    .max_w(px(760.))
                    .min_w_0()
                    .self_start()
                    .px(px(14.))
                    .pt(px(8.))
                    .pb(px(10.))
                    .rounded(px(12.))
                    .bg(look.soft)
                    .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), look.line).spread_radius(px(1.))])
                    .child(div().flex().items_center().min_h(px(22.)).mb(px(2.)).text_size(look.caption).text_color(look.faint).child(who))
                    .child(
                        div()
                            .text_size(px(16. * mono_scale))
                            .line_height(relative(1.5))
                            .when(folded, |body| body.max_h(px(220.)).overflow_hidden())
                            .child(markdown_view(format!("agent-prompt-{}", agent.id), task, app.palette, look.scale)),
                    )
                    .when(long, |bubble| {
                        bubble.child(
                            Button::new("agent-prompt-all")
                                .cursor_pointer()
                                .xsmall()
                                .ghost()
                                .text_size(look.meta)
                                .text_color(look.muted)
                                .label(if self.prompt_all { tr("Show less") } else { tr("Show all") })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.prompt_all = !view.prompt_all;
                                    cx.notify();
                                })),
                        )
                    })
                    .into_any_element(),
            );
        }
        if let Some(more) = detail.activity.as_ref().map(|a| a.more).filter(|more| *more > 0.) {
            out.push(div().text_size(look.meta).text_color(look.faint).child(trf("{n} earlier steps are not kept here", &[("n", &more)])).into_any_element());
        }
        let empty = items.is_empty();
        for (index, item) in items.into_iter().enumerate() {
            match item {
                Item::Say { key, text, faint, capped, report, .. } => {
                    let body = if capped { format!("{text}…") } else { text.clone() };
                    let view = markdown_view(format!("agent-say-{}-{key}", agent.id), body, app.palette, look.scale);
                    if report {
                        report_at = Some(out.len());
                        out.push(
                            div()
                                .mt(px(4.))
                                .px(px(16.))
                                .pt(px(12.))
                                .pb(px(14.))
                                .rounded(px(10.))
                                .bg(app.palette.surface)
                                .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), look.line).spread_radius(px(1.))])
                                .child(
                                    div()
                                        .mb(px(8.))
                                        .text_size(look.meta)
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(look.faint)
                                        .child(tr("REPORT")),
                                )
                                .child(div().text_size(px(18. * look.scale)).line_height(relative(1.6)).child(view))
                                .into_any_element(),
                        );
                    } else {
                        out.push(
                            div()
                                .text_size(px(18. * look.scale))
                                .line_height(relative(1.6))
                                .when(faint, |say| say.text_color(look.muted))
                                .child(view)
                                .into_any_element(),
                        );
                    }
                }
                Item::Follow { key, at, text } => out.push(
                    div()
                        .id(key)
                        .max_w(px(760.))
                        .self_start()
                        .px(px(14.))
                        .pt(px(8.))
                        .pb(px(10.))
                        .rounded(px(12.))
                        .bg(look.soft)
                        .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), look.line).spread_radius(px(1.))])
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .min_h(px(22.))
                                .mb(px(2.))
                                .text_size(look.caption)
                                .text_color(look.faint)
                                .child(tr("Follow-up"))
                                .child(hhmm(at)),
                        )
                        .child(div().text_size(px(16. * look.scale)).line_height(relative(1.5)).whitespace_normal().child(text))
                        .into_any_element(),
                ),
                Item::Steps { key, list } => {
                    let fold = !(running && Some(index) == last_steps);
                    let hide = if fold && !self.all_steps.contains(&key) && list.len() > FOLD { list.len() - SHOW } else { 0 };
                    let group = div()
                        .flex()
                        .flex_col()
                        .text_size(look.ui)
                        .when(hide > 0, |group| {
                            let key = key.clone();
                            group.child(
                                Button::new(format!("steps-more-{key}"))
                                    .cursor_pointer()
                                    .xsmall()
                                    .ghost()
                                    .self_start()
                                    .text_size(look.meta)
                                    .text_color(look.muted)
                                    .label(trf("{n} earlier tool calls", &[("n", &hide)]))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.all_steps.insert(key.clone());
                                        cx.notify();
                                    })),
                            )
                        })
                        .children(list[hide..].iter().map(|entry| self.render_step(entry, running, look, cx)));
                    out.push(group.into_any_element());
                }
            }
        }
        if loaded && empty {
            let note = if !running {
                tr("Nothing recorded for this run.")
            } else if agent.now.is_empty() {
                tr("Waiting for the agent's first step.")
            } else {
                tr("Steps show here as the agent records them.")
            };
            out.push(div().text_size(look.meta).text_color(look.faint).child(note).into_any_element());
        }
        // A null reply means the server has no text for this run; only a pending one reads as loading.
        for pending in &self.pending {
            out.push(div().max_w(px(760.)).self_start().rounded(px(10.))
                .border_1().border_dashed().border_color(app.palette.line2)
                .px(px(14.)).py(px(8.)).text_color(look.muted)
                .child(div().flex().items_center().justify_between().gap(px(8.))
                    .text_size(look.meta)
                    .child(if pending.relay { tr("Sent to the main agent to pass on") } else { tr("Sent") })
                    .children(local_time::clock(pending.at)))
                .child(div().text_size(px(16. * look.scale)).line_height(relative(1.5))
                    .whitespace_normal().child(pending.text.clone()))
                .into_any_element());
        }
        if !loaded && detail.text.is_none() {
            out.push(div().text_size(look.meta).text_color(look.faint).child(tr("Loading…")).into_any_element());
        }
        if let Some(files) = self.render_touched(app, agent, look, cx) {
            out.push(files);
        }
        out.push(self.render_tail(app, agent, look));
        (out, report_at, loaded)
    }

    // The files it touched, folded to one line that names what it edited (web `Touched`).
    fn render_touched(&self, app: &Desktop, agent: &AgentRow, look: &Look, cx: &Context<Self>) -> Option<AnyElement> {
        if agent.files.is_empty() {
            return None;
        }
        let more = agent.files_more.unwrap_or_default() as usize;
        let edited: Vec<_> = agent.files.iter().filter(|f| f.mode == FileTouchMode::Edited).collect();
        let names = edited.iter().take(3).map(|f| crate::dock::basename(&f.path)).collect::<Vec<_>>().join(", ");
        let count = agent.files.len() + more;
        let summary = format!(
            "{} · {}",
            trf(if count > 1 { "{n} files" } else { "{n} file" }, &[("n", &count)]),
            if edited.is_empty() {
                tr("read only").to_owned()
            } else if edited.len() > 3 {
                trf("edited {names} and {n} more", &[("names", &names), ("n", &(edited.len() - 3))])
            } else {
                trf("edited {names}", &[("names", &names)])
            }
        );
        let open = self.files_open;
        let cwd = app.store.selected().map(|s| s.cwd.trim_end_matches('/').to_owned()).unwrap_or_default();
        let now = now_ms();
        Some(
            div()
                .flex()
                .flex_col()
                .text_size(look.ui)
                .child(
                    div()
                        .id("agent-files")
                        .role(Role::Button)
                        .aria_expanded(open)
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .mx(px(-6.))
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(look.muted)
                        .when(open, |row| row.bg(look.soft))
                        .hover(|row| row.bg(look.soft))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.files_open = !view.files_open;
                            cx.notify();
                        }))
                        .child(div().flex_none().min_w(px(48.)).text_size(look.caption).text_color(look.faint).child(tr("files")))
                        .child(div().flex_1().min_w_0().truncate().text_color(look.ink).child(summary))
                        .child(
                            div().flex_none().self_center().text_color(look.faint).child(
                                crate::dock::chrome_icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                                    .with_size(gpui_component::Size::Size(px(10.))),
                            ),
                        ),
                )
                .when(open, |files| {
                    files.child(
                        div()
                            .flex()
                            .flex_col()
                            .mt(px(4.))
                            .mb(px(8.))
                            .text_size(look.meta)
                            .children(agent.files.iter().enumerate().map(|(index, file)| {
                                let shown = file
                                    .path
                                    .strip_prefix(&format!("{cwd}/"))
                                    .filter(|_| !cwd.is_empty())
                                    .unwrap_or(&file.path)
                                    .to_owned();
                                let (dir, name) = shown.rsplit_once('/').map_or((String::new(), shown.clone()), |(d, n)| (format!("{d}/"), n.to_owned()));
                                let age = now - file.at;
                                if age < 5000. {
                                    crate::display_time::change_at(file.at + 5000.);
                                } else {
                                    crate::display_time::elapsed(file.at, now, crate::display_time::duration_step(age));
                                }
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(14.))
                                    .py(px(5.))
                                    .when(index > 0, |row| row.border_t_1().border_color(look.soft))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(look.muted)
                                            .child(dir)
                                            .child(div().text_color(look.ink).font_weight(gpui::FontWeight::BOLD).child(name)),
                                    )
                                    .child(if file.mode == FileTouchMode::Edited {
                                        div()
                                            .flex()
                                            .gap(px(4.))
                                            .font_family(CODE_FONT)
                                            .child(div().text_color(look.green).child(format!("+{}", file.add)))
                                            .child(div().text_color(look.red).child(format!("−{}", file.rm)))
                                    } else {
                                        div().text_size(look.caption).text_color(look.faint).child(tr("read"))
                                    })
                                    .child(
                                        div()
                                            .text_size(look.caption)
                                            .text_color(look.faint)
                                            .child(if age < 5000. { "now".to_owned() } else { duration(age) }),
                                    )
                            }))
                            .when(more > 0, |list| list.child(div().py(px(5.)).text_color(look.muted).child(trf("+{n} more", &[("n", &more)])))),
                    )
                })
                .into_any_element(),
        )
    }

    // Where the run stands, at the end of the chat (web `Tail`).
    fn render_tail(&self, app: &Desktop, agent: &AgentRow, look: &Look) -> AnyElement {
        let p = app.palette;
        let ran = agent.duration_ms.or_else(|| agent.ended_at.map(|end| end - agent.started_at));
        let calls = agent
            .tool_uses
            .filter(|calls| *calls > 0.)
            .map_or_else(String::new, |calls| format!(" · {}", trf(if calls > 1. { "{n} tool calls" } else { "{n} tool call" }, &[("n", &calls)])));
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(8.))
            .gap_y(px(4.))
            .min_h(px(24.))
            .text_size(look.ui)
            .text_color(look.muted);
        match agent.state {
            AgentState::Running => {
                let on_screen = app.window_visible && !app.lite_mode() && app.store.connected();
                row.child(
                    div().size(px(16.)).flex().items_center().justify_center().child(Led::new(
                        format!("agent-tail-{}", agent.id),
                        led::activity_of(Some(&agent.now)),
                        p.accent,
                        p.faint.opacity(0.4),
                        on_screen,
                    )),
                )
                .child(div().min_w_0().child(if agent.now.is_empty() { tr("Working").to_owned() } else { agent.now.clone() }))
                .children(agent.steps.as_ref().map(|s| div().text_size(look.meta).text_color(look.faint).child(format!("{}/{}", s.done, s.total))))
                .children(agent.summary.clone().map(|summary| div().w_full().pl(px(24.)).text_size(look.meta).text_color(look.faint).child(summary)))
                .into_any_element()
            }
            AgentState::Waiting => {
                let coral = p.appearance.color("--coral").unwrap_or(p.accent);
                row.child(
                    div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(coral)
                        .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), coral.opacity(0.16)).spread_radius(px(3.))]),
                )
                .child(tr("Needs you: its request is waiting in the chat"))
                .into_any_element()
            }
            AgentState::Done => row
                .child(div().text_color(look.green).child(crate::dock::chrome_icon(IconName::Check).with_size(gpui_component::Size::Size(px(12.)))))
                .child(format!("{}{}{calls}", tr("Finished"), ran.map_or_else(String::new, |ms| trf(" in {duration}", &[("duration", &duration(ms))]))))
                .into_any_element(),
            AgentState::Failed => row
                .text_color(look.red)
                .child(crate::dock::chrome_icon(IconName::Close).with_size(gpui_component::Size::Size(px(12.))))
                .child(format!(
                    "{}{}{}",
                    tr("Failed"),
                    ran.map_or_else(String::new, |ms| trf(" after {duration}", &[("duration", &duration(ms))])),
                    agent.error.as_ref().map_or_else(String::new, |error| format!(": {error}"))
                ))
                .into_any_element(),
            _ => row
                .child(stop_square(look.decor))
                .child(format!("{}{}", tr("Stopped"), ran.map_or_else(String::new, |ms| trf(" after {duration}", &[("duration", &duration(ms))]))))
                .into_any_element(),
        }
    }
}

impl Render for AgentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl AgentView {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The box names the agent it writes to, as the web's "Message <name>".
        let picked = {
            let app = self.desktop.read(cx);
            app.panel_ui.agent_detail.as_ref().and_then(|detail| {
                app.agents().find(|agent| agent.id == detail.id).map(|agent| (agent.id.clone(), agent.name.clone()))
            })
        };
        if let Some((id, name)) = picked
            && self.placeholder_for.as_ref() != Some(&id)
        {
            self.placeholder_for = Some(id);
            self.draft.update(cx, |draft, cx| draft.set_placeholder(trf("Message {name}", &[("name", &name)]), window, cx));
        }
        let app = self.desktop.read(cx);
        let p = app.palette;
        let look = Look {
            ink: p.ink,
            muted: p.muted,
            faint: p.appearance.color("--faint").unwrap_or(p.muted),
            soft: p.soft,
            line: p.line,
            red: p.red,
            green: p.appearance.color("--green").unwrap_or(p.muted),
            decor: p.appearance.color("--decor").unwrap_or(p.faint),
            ui: app.text_scale.size(TypeRole::Ui),
            meta: app.text_scale.size(TypeRole::Meta),
            caption: app.text_scale.size(TypeRole::Caption),
            scale: app.text_scale.shell_ratio(),
        };
        let root = div()
            .flex()
            .flex_col()
            .map(|root| if self.inline { root.size_full() } else { root.h(px(560.).min(window.viewport_size().height * 0.72)) });
        let Some(detail) = &app.panel_ui.agent_detail else {
            return root;
        };
        let Some(agent) = app.agents().find(|agent| agent.id == detail.id) else {
            return root;
        };
        let session = detail.session.clone();
        if let Some(text) = detail.text.as_ref().and_then(Option::as_ref) {
            self.pending.retain(|pending| {
                let mut units = 0;
                let end = pending.text.char_indices().find_map(|(index, ch)| {
                    units += ch.len_utf16();
                    (units > 4000).then_some(index)
                }).unwrap_or(pending.text.len());
                let wanted = squash(&pending.text[..end]);
                let Some(ack) = text.follow_ups.iter().find(|follow| {
                    follow.at > pending.after && !self.acknowledged.contains(&follow.at)
                        && squash(&follow.text) == wanted
                }) else { return true };
                if self.acknowledged.len() == 20 {
                    self.acknowledged.pop_front();
                }
                self.acknowledged.push_back(ack.at);
                false
            });
        }
        let (items, report_at, loaded) = self.render_chat(app, agent, detail, &look, cx);
        let running = live(agent);
        let can_message = agent.can_message;
        let can_send = app.can_write() && app.is_selected(&session);
        let has_message = !self.draft.read(cx).value().trim().is_empty();
        let route = self.send_error.clone().unwrap_or_else(|| route_note(agent).to_owned());
        let off_note = if agent.parent.is_some() || agent.kind == AgentRowKind::Workflow {
            tr("Workflow agents do not take messages.")
        } else {
            tr("Messages cannot reach this agent now.")
        };
        let header = self.inline.then(|| self.render_header(app, agent, &session, &look, cx));
        let agent_id = agent.id.clone();
        // Opens on the report when the run finished with one, else at the newest line.
        if loaded && self.placed.as_deref() != Some(agent_id.as_str()) {
            self.placed = Some(agent_id.clone());
            match report_at.filter(|_| !running) {
                Some(index) => {
                    self.follow_live = false;
                    self.scroll.scroll_to_top_of_item(index);
                }
                None => self.scroll.scroll_to_bottom(),
            }
        } else if self.follow_live {
            if let Some(index) = report_at.filter(|_| !running) {
                self.follow_live = false;
                self.scroll.scroll_to_top_of_item(index);
            } else if running {
                self.scroll.scroll_to_bottom();
            }
        }
        // A centred reading column, the main chat's reply width (web `--acp`).
        let column = |content: gpui::Div| div().w_full().px(px(28.)).child(content.w_full().max_w(px(860.)).mx_auto());
        root.children(header.map(|header| div().flex_none().border_b_1().border_color(look.soft).child(column(header))))
            .child(
                div().relative().flex_1().min_h_0().child(div()
                    .id("agent-activity")
                    .role(Role::Log)
                    .aria_label(tr("Agent activity"))
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .pt(px(24.))
                    .pb(px(32.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|_, _, window, cx| {
                        let view = cx.weak_entity();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |view, cx| {
                                let follow = view.scroll.max_offset().y + view.scroll.offset().y <= px(24.);
                                if view.follow_live != follow {
                                    view.follow_live = follow;
                                    cx.notify();
                                }
                            });
                        });
                    }))
                    .children(items.into_iter().map(|item| {
                        column(div().whitespace_normal().child(item)).flex_none()
                    })))
                    .when(running && !self.follow_live, |body| body.child(
                        div().absolute().bottom(px(12.)).left_0().right_0().flex().justify_center()
                            .child(Button::new("agent-jump-live").ghost().cursor_pointer()
                                .icon(IconName::ArrowDown).h(px(36.)).rounded_full().px(px(14.))
                                .bg(p.fill).text_color(p.on_fill).label(tr("Jump to live"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.follow_live = true;
                                    view.scroll.scroll_to_bottom();
                                    cx.notify();
                                }))),
                    )),
            )
            .child(div().flex_none().border_t_1().border_color(look.soft).child(column(
                div()
                    .pt(px(12.))
                    .pb(px(16.))
                    .map(|composer| {
                        if !can_message {
                            return composer.text_size(look.meta).text_color(look.faint).child(off_note);
                        }
                        let label = trf("Message {name}", &[("name", &agent.name)]);
                        let draft = if !self.inline && can_send {
                            let focused = self.draft.focus_handle(cx).contains_focused(window, cx);
                            kit::text_area(&self.draft, label, false, p, window, cx)
                                .w_auto()
                                .flex_1()
                                .min_h(px(38.))
                                .px(px(11.))
                                .bg(p.surface)
                                .border_color(if focused { p.muted } else { p.line })
                        } else {
                            div()
                                .flex_1()
                                .min_w_0()
                                .min_h(px(38.))
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(8.))
                                .bg(p.surface)
                                .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), look.line).spread_radius(px(1.))])
                                .text_size(look.ui)
                                .child(
                                    Textarea::new(&self.draft)
                                        .appearance(false)
                                        .disabled(!can_send)
                                        .aria_label(label)
                                        .w_full(),
                                )
                        };
                        composer
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_end()
                                    .gap(px(8.))
                                    .child(draft)
                                    .child(
                                        Button::new("send-to-agent")
                                            .cursor_pointer()
                                            .ghost()
                                            .h(px(38.))
                                            .text_size(look.meta)
                                            .text_color(if has_message && can_send { look.muted } else { look.muted.opacity(0.45) })
                                            .label(tr("Send"))
                                            .disabled(!has_message || !can_send)
                                            .on_click(cx.listener(|view, _, window, cx| view.send(window, cx))),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(look.caption)
                                    .text_color(if self.send_error.is_some() { look.red } else { look.faint })
                                    .child(route),
                            )
                    }),
            )))
    }
}
