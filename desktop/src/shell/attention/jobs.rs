use super::{Desktop, NoticeTag};
use crate::{
    i18n::tr,
    protocol::{
        ClientMessage, ContentJob, ContentJobState, DockState, SeqEvent, ServerEvent, ServerMessage,
    },
};
use gpui::{Context, Window};
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
pub(in crate::shell) struct Jobs {
    peeks: Vec<String>,
    watching: HashMap<String, RunningTools>,
    content_finished: VecDeque<String>,
    content_ready: bool,
    reveal: Option<(String, String)>,
}

#[derive(Default)]
struct RunningTools {
    names: HashMap<String, &'static str>,
    seq: i64,
}

impl RunningTools {
    fn observe(&mut self, event: &SeqEvent) -> Option<(&'static str, bool)> {
        if event.seq <= self.seq {
            return None;
        }
        self.seq = event.seq;
        match &event.body {
            ServerEvent::Tool {
                name,
                id,
                verb,
                partial,
                ..
            } if *partial != Some(true) => {
                let job = match (name.as_str(), verb.as_str()) {
                    ("mcp__visual__render_ui", "Checking the visual") => "Visual render",
                    ("mcp__app__ask_prototype", "Checking the prototype") => "Prototype check",
                    ("mcp__replay__open", _) => "Replay",
                    ("mcp__app__generate_image", _) => "Image generation",
                    _ => return None,
                };
                self.names.insert(id.clone(), job);
                None
            }
            ServerEvent::ToolResult { id, error, .. } => {
                self.names.remove(id).map(|name| (name, error.is_some()))
            }
            ServerEvent::TurnEnd { .. } => {
                // Image jobs can finish after the turn that started them.
                self.names.retain(|_, name| *name == "Image generation");
                None
            }
            _ => None,
        }
    }
}

impl Desktop {
    pub(in crate::shell) fn sync_shell_peeks(&mut self) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let mut candidates: Vec<_> = self
            .store
            .roster
            .iter()
            .filter(|session| !self.is_selected(&session.id))
            .filter(|session| {
                session.needs_you
                    || matches!(session.state, DockState::Working | DockState::Waiting)
                    || session.background_work.unwrap_or(session.background)
                    || self
                        .shell_jobs
                        .watching
                        .get(&session.id)
                        .is_some_and(|watch| !watch.names.is_empty())
            })
            .collect();
        candidates.sort_by_key(|session| !session.needs_you);
        let ids: Vec<_> = candidates
            .into_iter()
            .take(3)
            .map(|session| session.id.clone())
            .collect();
        if self.shell_jobs.peeks != ids && self.request(ClientMessage::Peek { ids: ids.clone() }) {
            self.shell_jobs.peeks = ids;
        }
        let selected = self.store.current.as_deref();
        let peeks = &self.shell_jobs.peeks;
        let tracked = |id: &str| selected == Some(id) || peeks.iter().any(|peek| peek == id);
        self.shell_jobs.watching.retain(|id, _| tracked(id));
        self.tray.retain_sessions(tracked);
    }

    pub(in crate::shell) fn reset_shell_connection(&mut self) {
        self.shell_jobs.peeks.clear();
        self.shell_jobs.watching.clear();
        self.shell_jobs.content_ready = false;
        self.shell_jobs.reveal = None;
        self.tray.disconnect();
    }

    pub(in crate::shell) fn observe_shell_message(
        &mut self,
        message: &ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match message {
            ServerMessage::Hello { .. } => self.shell_jobs.content_ready = true,
            ServerMessage::Events {
                session_id,
                events,
                replace,
                ..
            } if self.is_selected(session_id) => {
                self.observe_shell_events(session_id, events, replace.is_some(), false, window, cx);
            }
            ServerMessage::PeekEvents {
                session_id,
                events,
                replace,
            } if !self.is_selected(session_id)
                && (self.offline_replay || self.shell_jobs.peeks.contains(session_id)) =>
            {
                self.observe_shell_events(
                    session_id,
                    events,
                    replace.is_some(),
                    replace.is_none(),
                    window,
                    cx,
                );
            }
            ServerMessage::ContentJob { job } => {
                self.tray.observe_content(job);
                self.observe_content_notice(job, window, cx);
            }
            _ => {}
        }
    }

    pub(in crate::shell) fn apply_shell_event(
        &mut self,
        event: SeqEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if event.seq <= self.store.active.last_seq {
            return None;
        }
        let tray_updated = matches!(
            &event.body,
            ServerEvent::Permission { .. }
                | ServerEvent::PermissionResolved { .. }
                | ServerEvent::ToolResult { .. }
        );
        self.tray
            .observe_events(&event.session_id, std::slice::from_ref(&event), false);
        let completed = self
            .shell_jobs
            .watching
            .entry(event.session_id.clone())
            .or_default()
            .observe(&event);
        let notice = match (&event.body, completed) {
            (ServerEvent::ToolResult { id, .. }, Some((title, failed))) => {
                Some((event.session_id.clone(), id.clone(), title, failed))
            }
            _ => None,
        };
        let index = self.apply_event(event);
        if let Some((session, id, title, failed)) = notice {
            self.notify_shell_job(
                &session,
                &id,
                &id,
                index,
                tr(title).to_owned(),
                failed,
                window,
                cx,
            );
        }
        if tray_updated {
            self.sync_tray();
        }
        index
    }

    fn observe_shell_events(
        &mut self,
        session: &str,
        events: &[SeqEvent],
        replace: bool,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if replace {
            self.shell_jobs.watching.remove(session);
        }
        self.tray.observe_events(session, events, replace);
        let watching = self
            .shell_jobs
            .watching
            .entry(session.to_owned())
            .or_default();
        let notices: Vec<_> = events
            .iter()
            .filter_map(|event| {
                let (title, failed) = watching.observe(event)?;
                let ServerEvent::ToolResult { id, .. } = &event.body else {
                    return None;
                };
                live.then_some((id, title, failed))
            })
            .collect();
        for (id, title, failed) in notices {
            self.notify_shell_job(
                session,
                id,
                id,
                None,
                tr(title).to_owned(),
                failed,
                window,
                cx,
            );
        }
    }

    fn observe_content_notice(
        &mut self,
        job: &ContentJob,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(job.state, ContentJobState::Done | ContentJobState::Failed)
            || self.shell_jobs.content_finished.contains(&job.id)
        {
            return;
        }
        // Keep recent terminal IDs so a repeated job update cannot stack notices.
        if self.shell_jobs.content_finished.len() == 256 {
            self.shell_jobs.content_finished.pop_front();
        }
        self.shell_jobs.content_finished.push_back(job.id.clone());
        if !self.shell_jobs.content_ready && !self.offline_replay {
            return;
        }
        let row = job.tool_use_id.as_ref().map(|id| format!("content:{id}"));
        let index = row.as_ref().and_then(|id| {
            self.store
                .active
                .transcript
                .rows
                .iter()
                .rposition(|row| row.id == id.as_str())
        });
        self.notify_shell_job(
            job.session_id.as_deref().unwrap_or(""),
            &job.id,
            row.as_deref().unwrap_or(""),
            index,
            job.title.chars().take(100).collect(),
            job.state == ContentJobState::Failed,
            window,
            cx,
        );
    }

    fn notify_shell_job(
        &mut self,
        session: &str,
        job: &str,
        row: &str,
        index: Option<usize>,
        title: String,
        failed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stress.is_some()
            || !self.panel_ui.preferences.desktop_notifications
            || (window.is_window_active()
                && self.is_selected(session)
                && !self.panel_ui.expanded
                && !super::super::modal_open(window, cx)
                && index.is_some_and(|index| {
                    self.list.bounds_for_item(index).map_or_else(
                        // A bottom-aligned tail reports an end sentinel instead of painted bounds.
                        || self.list.logical_scroll_top().item_ix == self.list.item_count(),
                        |bounds| bounds.intersects(&self.list.viewport_bounds()),
                    )
                }))
        {
            return;
        }
        self.desktop_notices.post(
            session.to_owned(),
            title,
            NoticeTag::Job(job.to_owned()),
            tr(if failed {
                "Failed##job"
            } else {
                "Finished##job"
            })
            .to_owned(),
            (!row.is_empty() && !session.is_empty()).then(|| row.to_owned()),
            window,
            cx,
        );
    }

    pub(in crate::shell) fn open_shell_target(
        &mut self,
        session: String,
        row: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if session.is_empty() {
            return;
        }
        self.shell_jobs.reveal = None;
        self.panel_ui.expanded = false;
        if !self.is_selected(&session) {
            self.open_session(session.clone(), window, cx);
            self.shell_jobs.reveal = Some((session, row));
        } else if !self.jump_to_conversation_item(&row, window, cx) {
            self.shell_jobs.reveal = Some((session, row));
        }
    }

    pub(in crate::shell) fn reveal_shell_target(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((session, row)) = self.shell_jobs.reveal.take() {
            if self.is_selected(&session) {
                self.jump_to_conversation_item(&row, window, cx);
            } else {
                self.shell_jobs.reveal = Some((session, row));
            }
        }
    }
}
