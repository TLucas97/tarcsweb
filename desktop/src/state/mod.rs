#![allow(dead_code)]

use crate::{
    conversation::Transcript,
    protocol::{
        ClientMessage, DockState, Folder, GroupState, HeadsUp, Panel, PanelPatch, PastSession,
        PinnedAsk, SeqEvent, ServerEvent, ServerMessage, ServerMessageMapCutTurn,
        SessionSummary, Settings, SettingsView, TerminalSession, Toast, ToolDetail, UiNode,
    },
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

const CACHED_CONVERSATIONS: usize = 4;
const RETAINED_EVENTS: usize = 16_384;

#[derive(Clone, Copy, Default)]
pub enum ConnectionState {
    #[default]
    Connecting,
    Connected {
        port: u16,
        web_port: u16,
        owned: bool,
    },
    Disconnected,
}

#[derive(Default)]
pub struct SessionState {
    pub events: VecDeque<Arc<SeqEvent>>,
    pub transcript: Transcript,
    pub last_seq: i64,
    pub older: Option<i64>,
    pub history_loading: bool,
    pub loaded_events: usize,
    pub pending_asks: HashMap<String, Arc<SeqEvent>>,
}

impl SessionState {
    pub fn apply(&mut self, event: SeqEvent) -> Option<usize> {
        if event.seq <= self.last_seq {
            return None;
        }
        self.last_seq = event.seq;
        self.loaded_events += 1;
        let event = Arc::new(event);
        self.track_ask(&event);
        let changed = self.transcript.apply_at(&event.body, event.at);
        if let Some(index) = changed {
            self.transcript.rows[index]
                .first_seq
                .get_or_insert(event.seq);
        }
        self.events.push_back(event);
        if self.events.len() > RETAINED_EVENTS {
            self.events.pop_front();
        }
        changed
    }

    pub fn prepend(
        &mut self,
        events: Vec<SeqEvent>,
        older: Option<i64>,
    ) -> (usize, std::collections::HashSet<usize>) {
        let page_len = events.len();
        self.loaded_events += page_len;
        self.older = older;
        let mut page = Transcript::default();
        page.root = self.transcript.root.clone();
        for event in &events {
            if let Some(index) = page.apply_at(&event.body, event.at) {
                page.rows[index].first_seq.get_or_insert(event.seq);
            }
        }
        self.events.extend(events.into_iter().map(Arc::new));
        self.events.make_contiguous().rotate_right(page_len);
        self.events
            .drain(..self.events.len().saturating_sub(RETAINED_EVENTS));
        self.transcript.prepend(page)
    }

    pub(crate) fn discard_history_prefix(&mut self, rows: usize, before: i64) {
        self.transcript.discard_prefix(rows);
        let first = self.events.partition_point(|event| event.seq < before);
        self.events.drain(..first);
        self.loaded_events = self.loaded_events.saturating_sub(first);
        self.older = Some(before);
    }

    fn track_ask(&mut self, event: &Arc<SeqEvent>) {
        match &event.body {
            ServerEvent::Permission { id, .. }
            | ServerEvent::Tool {
                id,
                detail:
                    Some(
                        ToolDetail::Choice { .. }
                        | ToolDetail::Round { .. }
                        | ToolDetail::Checklist { .. }
                        | ToolDetail::Upload { .. }
                        | ToolDetail::Prototype { .. }
                        | ToolDetail::VisualMode { .. },
                    ),
                partial: None | Some(false),
                ..
            } => {
                self.pending_asks.insert(id.clone(), Arc::clone(event));
            }
            ServerEvent::ToolResult { id, .. } | ServerEvent::PermissionResolved { id, .. } => {
                self.pending_asks.remove(id);
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct Notifications {
    pub heads_ups: Vec<HeadsUp>,
    pub pairs: Vec<crate::protocol::pairing::PairRow>,
    pub group_asks: Vec<PinnedAsk>,
    pub toasts: Vec<Toast>,
    pub dismissed_toasts: HashSet<String>,
    pub cut_turn: Option<ServerMessageMapCutTurn>,
    pub working_step: String,
    pub compacting: bool,
    pub handoff: Option<crate::protocol::HandoffState>,
}

#[derive(Default)]
pub struct Store {
    pub roster: Vec<SessionSummary>,
    pub accounts: Vec<crate::protocol::ClaudeAccountView>,
    pub view_roots: HashMap<String, String>,
    pub tab_order: Vec<String>,
    pub recent: VecDeque<String>,
    pub folders: Vec<Folder>,
    pub folder_tabs: HashMap<String, Vec<String>>,
    pub groups: Vec<GroupState>,
    pub group_summaries: HashMap<String, String>,
    pub past: Vec<PastSession>,
    pub past_loaded: bool,
    pub home: String,
    pub current: Option<String>,
    pub active: SessionState,
    pub defaults: Option<Settings>,
    pub settings: Option<SettingsView>,
    pub session_settings: HashMap<String, Settings>,
    pub connection: ConnectionState,
    pub connection_generation: u64,
    pub server_id: Option<String>,
    pub browser_key: Option<String>,
    pub terminal: Vec<TerminalSession>,
    pub notifications: HashMap<String, Notifications>,
    pub plugin_bands: HashMap<String, UiNode>,
    pub panels: HashMap<String, Panel>,
    pub notice: Option<gpui::SharedString>,
    pub perf: Option<crate::protocol::PerfProfile>,
    pub unknown_messages: VecDeque<serde_json::Value>,
    pub voice_on: bool,
    // Session links by session id; a session without one has no key.
    pub links: HashMap<String, crate::protocol::LinkState>,
    // Each session's practice block snapshot; null from the server removes it.
    pub practice: HashMap<String, Practice>,
    cache: VecDeque<(String, SessionState)>,
}

pub struct Practice {
    pub view: crate::protocol::PracticeView,
    // The figure page, kept as one Arc so each frame's spec compare does not copy it.
    pub figure: Option<Arc<str>>,
}

impl Store {
    pub fn view_root(&self, session: &str) -> Option<&str> {
        self.view_roots.get(session).map(String::as_str)
    }

    pub fn selected_view_root(&self) -> Option<&str> {
        self.view_root(self.current.as_deref()?)
    }

    pub fn invalidate_cache(&mut self) {
        self.cache.clear();
    }
    pub fn selected(&self) -> Option<&SessionSummary> {
        let id = self.current.as_deref()?;
        self.roster.iter().find(|session| session.id == id)
    }

    pub(crate) fn active_account_id(&self) -> &str {
        self.selected().and_then(|session| session.account_id.as_deref()).unwrap_or("main")
    }

    pub(crate) fn past_for_active_account(&self) -> impl Iterator<Item = &PastSession> {
        self.past_for_account(self.active_account_id())
    }

    pub(crate) fn past_for_account<'a>(&'a self, account: &'a str) -> impl Iterator<Item = &'a PastSession> {
        self.past.iter().filter(move |session| session.account_id.as_deref().unwrap_or("main") == account)
    }

    pub fn connected(&self) -> bool {
        matches!(self.connection, ConnectionState::Connected { .. })
    }

    pub fn hello(&self, session_id: Option<String>) -> ClientMessage {
        let after_seq = if session_id == self.current {
            self.active.last_seq
        } else {
            self.cache
                .iter()
                .find(|(id, _)| Some(id) == session_id.as_ref())
                .map_or(0, |(_, session)| session.last_seq)
        };
        ClientMessage::Hello {
            session_id,
            after_seq,
            server_id: self.server_id.clone(),
            native_call: cfg!(target_os = "linux").then_some(crate::protocol::LiteralBool),
        }
    }

    pub fn select(&mut self, id: String) {
        // Web `selectSession`: a session not yet in the dock order joins its end.
        if !self.tab_order.contains(&id) {
            self.tab_order.push(id.clone());
        }
        self.recent.retain(|seen| seen != &id);
        self.recent.push_front(id.clone());
        let next = self
            .cache
            .iter()
            .position(|(key, _)| *key == id)
            .and_then(|index| self.cache.remove(index))
            .map(|(_, session)| session)
            .unwrap_or_default();
        self.leave_session();
        let mut next = next;
        next.transcript.root.home.clone_from(&self.home);
        if let Some(session) = self.roster.iter().find(|session| session.id == id) {
            next.transcript.root.cwd.clone_from(&session.cwd);
        }
        self.current = Some(id);
        self.active = next;
    }

    pub fn leave_session(&mut self) {
        let mut session = std::mem::take(&mut self.active);
        if let Some(old) = self.current.take() {
            session.history_loading = false;
            if self.roster.iter().any(|row| row.id == old) {
                self.cache.push_front((old, session));
                self.cache.truncate(CACHED_CONVERSATIONS);
            }
        }
    }

    pub fn session(&self, id: &str) -> Option<&SessionState> {
        if self.current.as_deref() == Some(id) {
            return Some(&self.active);
        }
        self.cache
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, session)| session)
    }

    pub fn replace_roster(&mut self, mut roster: Vec<SessionSummary>) {
        self.view_roots.retain(|id, path| {
            roster.iter().find(|s| &s.id == id)
                .and_then(|s| s.work_roots.as_ref())
                .is_some_and(|roots| roots.iter().any(|root| &root.path == path))
        });
        let mut remaining = roster
            .iter()
            .map(|session| session.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        self.tab_order.retain(|id| remaining.remove(id.as_str()));
        self.tab_order.extend(
            roster
                .iter()
                .filter(|session| remaining.contains(session.id.as_str()))
                .map(|session| session.id.clone()),
        );
        let keep = self
            .tab_order
            .iter()
            .map(String::as_str)
            .collect::<std::collections::HashSet<_>>();
        self.cache.retain(|(id, _)| keep.contains(id.as_str()));
        self.recent.retain(|id| keep.contains(id.as_str()));
        self.notifications
            .retain(|id, _| keep.contains(id.as_str()));
        self.group_summaries
            .retain(|id, _| keep.contains(id.as_str()));
        self.plugin_bands.retain(|id, _| keep.contains(id.as_str()));
        self.panels.retain(|id, _| keep.contains(id.as_str()));
        self.session_settings
            .retain(|id, _| keep.contains(id.as_str()));
        self.links.retain(|id, _| keep.contains(id.as_str()));
        self.practice.retain(|id, _| keep.contains(id.as_str()));
        roster.sort_by_key(|session| std::cmp::Reverse(session.last_active));
        // A session selected before the roster listed it learns its folder here.
        if self.active.transcript.root.cwd.is_empty()
            && let Some(session) = roster.iter().find(|session| Some(&session.id) == self.current.as_ref())
        {
            self.active.transcript.root.cwd.clone_from(&session.cwd);
        }
        self.roster = roster;
        let order = std::mem::take(&mut self.tab_order);
        self.reorder_tabs(order);
    }

    pub fn reorder_tabs(&mut self, mut order: Vec<String>) {
        let mut sessions = self
            .roster
            .iter()
            .map(|row| (row.id.as_str(), row))
            .collect::<HashMap<_, _>>();
        order.retain(|id| sessions.remove(id.as_str()).is_some());
        order.extend(
            self.roster
                .iter()
                .filter(|row| sessions.contains_key(row.id.as_str()))
                .map(|row| row.id.clone()),
        );
        self.tab_order = order;
        self.folder_tabs.clear();
        for id in &self.tab_order {
            if let Some(session) = self.roster.iter().find(|session| &session.id == id) {
                let folder = session.worktree_repo.as_ref().unwrap_or(&session.cwd);
                self.folder_tabs
                    .entry(folder.clone())
                    .or_default()
                    .push(id.clone());
            }
        }
    }

    pub fn apply_message(&mut self, message: ServerMessage) -> Option<ServerMessage> {
        match message {
            ServerMessage::Groups { groups } => self.groups = groups,
            ServerMessage::GroupSummary { session_id, text } => {
                self.group_summaries.insert(session_id, text);
            }
            ServerMessage::Past {
                sessions,
                folders,
                home,
            } => {
                self.past = sessions;
                self.past_loaded = true;
                self.folders = folders;
                self.active.transcript.root.home.clone_from(&home);
                self.home = home;
            }
            ServerMessage::Terminal { sessions } => self.terminal = sessions,
            ServerMessage::Link { session_id, link } => match link {
                Some(link) => {
                    self.links.insert(session_id, link);
                }
                None => {
                    self.links.remove(&session_id);
                }
            },
            ServerMessage::Practice { session_id, view } => match view {
                Some(view) => {
                    let figure = view.item.as_ref().map(|item| item.figure.html.as_str());
                    let kept = self.practice.get(&session_id).and_then(|old| {
                        old.figure.clone().filter(|html| Some(&**html) == figure)
                    });
                    let figure = kept.or_else(|| figure.map(Arc::from));
                    self.practice.insert(session_id, Practice { view, figure });
                }
                None => {
                    self.practice.remove(&session_id);
                }
            },
            ServerMessage::Settings { settings, .. } => {
                crate::i18n::set_pt_br(settings.language == crate::protocol::ConfigLanguage::PtBr);
                self.settings = Some(settings);
            }
            ServerMessage::Perf { perf, .. } => self.perf = Some(perf),
            ServerMessage::VoiceOn { on, .. } => self.voice_on = on.unwrap_or(false),
            ServerMessage::SettingsResult {
                session_id,
                settings,
                error,
                ..
            } => {
                self.session_settings.insert(session_id, settings);
                if let Some(error) = error {
                    self.notice = Some(error.into());
                }
            }
            ServerMessage::Panel {
                session_id,
                active,
                full,
                agents,
                procs,
                agent_order,
                proc_order,
            } => {
                self.update_panel(
                    session_id,
                    PanelPatch {
                        active,
                        full,
                        agents,
                        procs,
                        agent_order,
                        proc_order,
                    },
                );
            }
            ServerMessage::Map {
                session_id,
                heads_ups,
                toasts,
                cut_turn,
                above,
                now,
                usage,
                handoff,
                group_asks,
                pairs,
                group_ask_order,
                full,
                ..
            } => {
                let notices = self.notifications.entry(session_id.clone()).or_default();
                notices
                    .dismissed_toasts
                    .retain(|id| toasts.iter().any(|toast| &toast.id == id));
                notices.heads_ups = heads_ups;
                notices.toasts = toasts;
                notices.cut_turn = cut_turn;
                notices.working_step = now;
                notices.compacting = usage.compacting;
                notices.handoff = handoff;
                notices.pairs = pairs.unwrap_or_default();
                if full {
                    notices.group_asks = group_asks.unwrap_or_default();
                } else if group_asks.is_some() || group_ask_order.is_some() {
                    merge_rows(
                        &mut notices.group_asks,
                        group_asks.unwrap_or_default(),
                        group_ask_order,
                        |pin| &pin.id,
                    );
                }
                if let Some(above) = above {
                    self.plugin_bands.insert(session_id, above);
                } else {
                    self.plugin_bands.remove(&session_id);
                }
            }
            ServerMessage::Unknown(raw) => {
                if self.unknown_messages.len() == 16 {
                    self.unknown_messages.pop_front();
                }
                self.unknown_messages.push_back(raw);
            }
            message => return Some(message),
        }
        None
    }

    fn update_panel(&mut self, id: String, patch: PanelPatch) {
        let panel = self.panels.entry(id).or_insert_with(|| Panel {
            active: false,
            agents: Vec::new(),
            procs: Vec::new(),
        });
        panel.active = patch.active;
        if patch.full {
            panel.agents = patch.agents;
            panel.procs = patch.procs;
        } else {
            merge_rows(&mut panel.agents, patch.agents, patch.agent_order, |row| {
                &row.id
            });
            merge_rows(&mut panel.procs, patch.procs, patch.proc_order, |row| {
                &row.id
            });
        }
    }
}

fn merge_rows<T>(
    rows: &mut Vec<T>,
    changes: Vec<T>,
    order: Option<Vec<String>>,
    id: impl Fn(&T) -> &str,
) {
    let mut changes = changes
        .into_iter()
        .map(|row| (id(&row).to_owned(), row))
        .collect::<HashMap<_, _>>();
    if let Some(order) = order {
        changes.extend(
            rows.drain(..)
                .filter_map(|row| {
                    let key = id(&row).to_owned();
                    (!changes.contains_key(&key)).then_some((key, row))
                })
                .collect::<Vec<_>>(),
        );
        rows.extend(order.iter().filter_map(|key| changes.remove(key)));
    } else {
        for row in rows.iter_mut() {
            if let Some(new) = changes.remove(id(row)) {
                *row = new;
            }
        }
        rows.extend(changes.into_values());
    }
}

impl SessionSummary {
    // Agents or background commands still at work after the turn ended; the server leaves dev servers out.
    pub fn at_background(&self) -> bool {
        self.background || self.background_procs.is_some()
    }

    // The session list's word for a stuck call (web: subLabel's "stuck · N min").
    pub fn stuck_label(&self) -> Option<String> {
        self.stuck.as_ref().map(|call| crate::i18n::trf("stuck · {time}", &[("time", &run_for(call.since))]))
    }

    // A background command that exited right after starting; shown once the session is idle.
    pub fn early_exit_label(&self) -> Option<String> {
        self.early_exit.as_ref().map(|exit| crate::i18n::trf("{name} exited · code {code}", &[("name", &exit.name), ("code", &(exit.code as i64))]))
    }
}

// Seconds under a minute, then minutes; the view redraws when the text would change.
pub fn run_for(since: f64) -> String {
    use crate::{display_time, i18n::trf};
    let now = display_time::now();
    let seconds = ((now - since).max(0.) / 1000.).floor() as i64;
    if seconds < 60 {
        display_time::elapsed(since, now, 1000.);
        return trf("{n} s", &[("n", &seconds)]);
    }
    display_time::elapsed(since, now, 60_000.);
    let minutes = seconds / 60;
    if minutes < 60 {
        trf("{n} min", &[("n", &minutes)])
    } else {
        trf("{h} h {m} min", &[("h", &(minutes / 60)), ("m", &(minutes % 60))])
    }
}

// What a session runs in the background: agents keep their words, commands get count, name and time.
pub fn background_title(session: &SessionSummary) -> String {
    match &session.background_procs {
        Some(procs) if !session.background => {
            let key = if procs.count == 1. { "{n} process · {name} · {time}" } else { "{n} processes · {name} · {time}" };
            crate::i18n::trf(key, &[("n", &(procs.count as i64)), ("name", &procs.name), ("time", &run_for(procs.since))])
        }
        _ => crate::i18n::tr("Agents running in the background").to_owned(),
    }
}

pub fn dock_status(state: &DockState) -> &'static str {
    crate::i18n::tr(match state {
        DockState::Working => "Working",
        DockState::Waiting => "Waiting",
        DockState::Done => "Done",
        _ => "Idle",
    })
}
