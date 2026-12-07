use super::Desktop;
use crate::i18n::trf;
use crate::protocol::{AgentRow, AgentState, SessionSummary};
use gpui::{Context, Window};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use notify_rust::{Notification, NotificationResponse};
use std::collections::{HashMap, HashSet};

#[cfg(all(unix, not(target_os = "macos")))]
mod freedesktop;
#[cfg(all(unix, not(target_os = "macos")))]
mod wayland;

enum Activation {
    Default,
    #[cfg(all(unix, not(target_os = "macos")))]
    WithToken(String),
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) enum NoticeTag {
    Turn,
    Batch,
    Link,
    Agent(String),
}

#[derive(Default)]
struct AgentWatch {
    states: HashMap<String, AgentState>,
    spell: HashSet<String>,
}

#[derive(Default)]
pub(super) struct DesktopNotices {
    sequence: u64,
    open: HashMap<(String, NoticeTag), (u64, async_channel::Sender<()>)>,
    agents: HashMap<String, AgentWatch>,
}

impl DesktopNotices {
    pub(super) fn clear(&mut self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        self.open.clear();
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
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        let (cancel, cancelled) = async_channel::bounded(1);
        let key = (session.id.clone(), tag);
        let title = session.name.clone();
        self.open.insert(key.clone(), (sequence, cancel));
        cx.spawn_in(window, async move |weak, cx| {
            #[cfg(all(unix, not(target_os = "macos")))]
            let activation = freedesktop::show(&title, &body, cancelled)
                .await
                .ok()
                .flatten();
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            let activation = wait_for_notice(&title, &body, cancelled).await;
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
                    let activated = match activation {
                        Activation::Default => false,
                        #[cfg(all(unix, not(target_os = "macos")))]
                        Activation::WithToken(token) => wayland::activate(window, token).is_some(),
                    };
                    if !activated {
                        cx.activate(true);
                        window.activate_window();
                    }
                    app.open_session(key.0, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn wait_for_notice(
    title: &str,
    body: &str,
    cancelled: async_channel::Receiver<()>,
) -> Option<Activation> {
    let mut notice = Notification::new();
    notice
        .appname("tarcsweb")
        .summary(title)
        .body(body)
        .timeout(6000);
    #[cfg(target_os = "macos")]
    notice.action("open", crate::i18n::tr("Open session"));
    let (send, response) = async_channel::bounded(1);
    std::thread::spawn(move || {
        if let Ok(handle) = notice.show() {
            let _ = handle.wait_for_response(|reply: &NotificationResponse| {
                let _ = send.try_send(matches!(
                    reply,
                    NotificationResponse::Default | NotificationResponse::Action(_)
                ));
            });
        }
    });
    (response.recv().await.unwrap_or(false) && !cancelled.is_closed())
        .then_some(Activation::Default)
}
