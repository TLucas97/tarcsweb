use super::Desktop;
use crate::i18n::{tr, trf};
use crate::protocol::{AgentRow, AgentState, SessionSummary};
use gpui::{Context, Window};
use std::collections::{HashMap, HashSet};

#[cfg(all(unix, not(target_os = "macos")))]
mod freedesktop;
mod jobs;
pub(super) use jobs::Jobs;
#[cfg(all(unix, not(target_os = "macos")))]
mod wayland;

#[cfg(all(unix, not(target_os = "macos")))]
enum Activation {
    Default,
    WithToken(String),
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) enum NoticeTag {
    Turn,
    Batch,
    Link,
    Agent(String),
    Job(String),
}

pub(super) const ICON: &[u8] = include_bytes!("../../../src-tauri/icons/32x32.png");

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn init(_: &Window, cx: &Context<Desktop>) {
    cx.spawn(async move |_, _| {
        let result = freedesktop::probe()
            .await
            .map_err(|error| error.to_string());
        super::platform::record("notifications", result);
    })
    .detach();
}

#[cfg(any(windows, target_os = "macos"))]
struct Pending {
    id: String,
    session: String,
    tag: NoticeTag,
    row: Option<String>,
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn init(window: &Window, cx: &Context<Desktop>) {
    let desktop = cx.weak_entity();
    let handle = window.window_handle();
    cx.on_system_notification_response(move |response, cx| {
        let _ = handle.update(cx, |_, window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                let pending = &mut app.desktop_notices.pending;
                let Some(index) = pending.iter().position(|p| p.id == response.tag.as_str()) else {
                    return;
                };
                let Some(notice) = pending.remove(index) else {
                    return;
                };
                cx.dismiss_system_notification(&notice.id);
                raise(window, cx, None);
                if let Some(row) = notice.row {
                    app.open_shell_target(notice.session, row, window, cx);
                } else if !notice.session.is_empty() {
                    app.open_session(notice.session, window, cx);
                }
                cx.notify();
            });
        });
    });
    #[cfg(target_os = "macos")]
    let result = objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|_| ())
        .ok_or_else(|| "missing app bundle identifier".to_owned());
    #[cfg(target_os = "macos")]
    super::platform::record("notifications", result);
}

pub(super) fn raise(window: &Window, cx: &mut gpui::App, token: Option<String>) {
    #[cfg(all(unix, not(target_os = "macos")))]
    if token.is_some_and(|token| wayland::activate(window, token).is_some()) {
        return;
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = token;
    cx.activate(true);
    window.activate_window();
}

#[derive(Default)]
struct AgentWatch {
    states: HashMap<String, AgentState>,
    spell: HashSet<String>,
}

#[derive(Default)]
pub(super) struct DesktopNotices {
    #[cfg(any(windows, target_os = "macos"))]
    pending: std::collections::VecDeque<Pending>,
    #[cfg(all(unix, not(target_os = "macos")))]
    sequence: u64,
    #[cfg(all(unix, not(target_os = "macos")))]
    open: HashMap<(String, NoticeTag), (u64, async_channel::Sender<()>)>,
    agents: HashMap<String, AgentWatch>,
}

impl DesktopNotices {
    pub(super) fn clear(&mut self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        // Plasma may focus the window before delivering a notification's action.
        self.open.retain(|(_, tag), _| matches!(tag, NoticeTag::Job(_)));
    }

    pub(super) fn retain_sessions(&mut self, roster: &[SessionSummary]) {
        let ids: HashSet<_> = roster.iter().map(|session| session.id.as_str()).collect();
        self.agents.retain(|session, _| ids.contains(session.as_str()));
    }

    pub(super) fn observe_agents(
        &mut self,
        session: &SessionSummary,
        rows: &[AgentRow],
        show: bool,
        window: &Window,
        cx: &Context<Desktop>,
    ) {
        let active = |state: &AgentState| matches!(state, AgentState::Running | AgentState::Waiting);
        let first = !self.agents.contains_key(&session.id);
        let watch = self.agents.entry(session.id.clone()).or_default();
        let mut states = HashMap::new();
        let mut notices = Vec::new();
        for agent in rows.iter().filter(|agent| !agent.main) {
            let previous = watch.states.get(&agent.id);
            if active(&agent.state) || (!first && previous.is_none()) {
                watch.spell.insert(agent.id.clone());
            }
            if show && !first && agent.state == AgentState::Failed && previous != Some(&AgentState::Failed) {
                notices.push((NoticeTag::Agent(agent.id.clone()), trf("Agent failed: {name}", &[("name", &agent.name)])));
            }
            states.insert(agent.id.clone(), agent.state.clone());
        }
        if !watch.spell.is_empty() && !states.values().any(active) {
            let mut count = 0;
            let mut failed = 0;
            for (id, state) in &states {
                if watch.spell.contains(id) {
                    count += 1;
                    failed += usize::from(*state == AgentState::Failed);
                }
            }
            watch.spell.clear();
            if show && count > 0 {
                let mut body = trf(if count == 1 { "{n} agent finished" } else { "{n} agents finished" }, &[("n", &count)]);
                if failed > 0 {
                    body = trf("{done} · {n} failed", &[("done", &body), ("n", &failed)]);
                }
                notices.push((NoticeTag::Batch, body));
            }
        }
        watch.states = states;
        for (tag, body) in notices {
            self.show(session, tag, body, window, cx);
        }
    }

    pub(super) fn show(
        &mut self,
        session: &SessionSummary,
        tag: NoticeTag,
        body: String,
        window: &Window,
        cx: &Context<Desktop>,
    ) {
        self.post(session.id.clone(), session.name.clone(), tag, body, None, window, cx);
    }

    pub(super) fn post(
        &mut self,
        session: String,
        title: String,
        tag: NoticeTag,
        body: String,
        row: Option<String>,
        window: &Window,
        cx: &Context<Desktop>,
    ) {
        let key = (session, tag);
        let action = if row.is_some() {
            tr("Open result")
        } else if key.0.is_empty() {
            tr("Show window")
        } else {
            tr("Open session")
        };
        #[cfg(any(windows, target_os = "macos"))]
        {
            let _ = window;
            // Native centers report clicks but may never report dismissal.
            let previous = self
                .pending
                .iter()
                .position(|p| p.session == key.0 && p.tag == key.1);
            if let Some(index) = previous.or_else(|| (self.pending.len() >= 128).then_some(0))
                && let Some(old) = self.pending.remove(index)
            {
                cx.dismiss_system_notification(&old.id);
            }
            let id = format!("gpui-{:016x}", rand::random::<u64>());
            self.pending.push_back(Pending {
                id: id.clone(),
                session: key.0,
                tag: key.1,
                row,
            });
            cx.show_system_notification(gpui::SystemNotification {
                tag: id.into(),
                title: title.into(),
                body: body.into(),
                actions: vec![gpui::SystemNotificationAction {
                    id: "open".into(),
                    label: action.into(),
                }],
            });
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            self.sequence = self.sequence.wrapping_add(1);
            let sequence = self.sequence;
            let (cancel, cancelled) = async_channel::bounded(1);
            self.open.insert(key.clone(), (sequence, cancel));
            cx.spawn_in(window, async move |weak, cx| {
                let activation = freedesktop::show(&title, &body, action, cancelled)
                    .await
                    .ok()
                    .flatten();
                let _ = weak.update_in(cx, |app, window, cx| {
                    if !app
                        .desktop_notices
                        .open
                        .get(&key)
                        .is_some_and(|(id, _)| *id == sequence)
                    {
                        return;
                    }
                    app.desktop_notices.open.remove(&key);
                    if let Some(activation) = activation {
                        let token = match activation {
                            Activation::Default => None,
                            Activation::WithToken(token) => Some(token),
                        };
                        raise(window, cx, token);
                        if let Some(row) = row {
                            app.open_shell_target(key.0, row, window, cx);
                        } else if !key.0.is_empty() {
                            app.open_session(key.0, window, cx);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}
