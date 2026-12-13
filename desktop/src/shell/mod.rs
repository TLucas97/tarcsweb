mod attention;
mod heads_up;
#[allow(unused_imports)]
pub(crate) use heads_up::VisiblePermission;
pub(crate) mod part;
pub(crate) mod platform;
pub(crate) use platform::platform_status;
mod prompt;
mod shortcuts;
mod sound;
mod switch;
mod terminal;
mod tray;

pub(crate) use sound::{SoundBus, WorkSound};

use crate::{
    conversation::{ConversationFind, ConversationReading, ConversationScroll},
    dock::{CardEdge, CardPlacement, DockLayout},
    i18n::{tr, trf},
    panels::PanelState,
    protocol::{
        ClientMessage, DockState, PerfProfile, SeqEvent, ServerEvent, ServerMessage,
        ServerMessageNoticeTone,
    },
    server::{self, Incoming, ServerRuntime},
    state::{ConnectionState, SessionState, Store},
    theme::{Appearance, GAP, Palette, TextScale, TypeRole},
    theme::focus_overlay::{FocusLayer, FocusMode, FocusOverlay, close_focus, focus_open, install_focus_layer, open_focus},
};
use async_channel::Sender;
use gpui::{
    Animation, AnimationExt, Context, Entity, FocusHandle, FollowMode,
    InteractiveElement, IntoElement, KeyBinding, ListAlignment, ListState, ParentElement, Pixels, Render,
    Role, SharedString, StatefulInteractiveElement, Styled, Task, Window, actions, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    Theme, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::TextareaState,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "../stress.rs"]
pub mod stress;
#[path = "../behave.rs"]
pub mod behave;

actions!(
    desktop,
    [
        Interrupt,
        JumpToLatest,
        PreviousPage,
        NextPage,
        FindInConversation,
        CloseConversationFind,
        ToggleReading,
        DenyVisiblePermission
    ]
);

pub struct Desktop {
    pub(crate) store: Store,
    pub(crate) palette: Palette,
    pub(crate) text_scale: TextScale,
    pub(crate) list: ListState,
    pub(crate) conversation_scroll: ConversationScroll,
    pub(crate) conversation_find: ConversationFind,
    pub(crate) conversation_reading: ConversationReading,
    pub(crate) practice: crate::conversation::PracticeUi,
    // Window y of the folded Work pill's bottom edge while it floats over the column (under 1024 px).
    pub(crate) work_pill_bottom: Option<Pixels>,
    pub(crate) plugin_notice_open: bool,
    pub(crate) plugin_attachment: Option<crate::conversation::PluginAttachment>,
    pub(crate) conversation_focus: FocusHandle,
    pub(crate) panel_tabs_focus: [FocusHandle; 9],
    pub(crate) pairing: crate::panels::pairing::PairingUi,
    pub(crate) pair_drafts: crate::conversation::PairDraftEditors,
    pub(crate) panel_toggle_focus: FocusHandle,
    pub(crate) composer: Entity<TextareaState>,
    pub(crate) composer_ui: crate::composer::ComposerState,
    pub(crate) composer_triggers: crate::composer::ComposerTriggers,
    pub(crate) dock_open: bool,
    pub(crate) dock_motion: crate::dock::DockMotion,
    pub(crate) dock_folder_focus: [FocusHandle; 3],
    pub(crate) rename_title_focus: FocusHandle,
    pub(crate) all_sessions_focus: FocusHandle,
    pub(crate) dock_tab_focus: HashMap<String, FocusHandle>,
    pub(crate) dock_menu_focus: Option<(crate::dock::ChromeMenu, FocusHandle)>,
    dock_layout_motion: DockLayoutMotion,
    pub(crate) top_dock_bounds: crate::dock::DockBounds,
    pub(crate) side_dock_bounds: crate::dock::DockBounds,
    pub(crate) sidebar_scroll: gpui::ScrollHandle,
    pub(crate) capture_hover_at: Option<gpui::Point<Pixels>>,
    /// Window bounds of the title row, which the notice stack centres under.
    pub(crate) title_row_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>,
    gutter: Gutter,
    pub(crate) panel: crate::panels::PanelId,
    pub(crate) call_active: bool,
    pub(crate) call: Option<crate::call::NativeCall>,
    pub(crate) call_transport: crate::call::CallTransport,
    pub(crate) panel_ui: PanelState,
    pub(crate) github: crate::panels::github::GithubPane,
    pub(crate) opening: Option<Instant>,
    pub(crate) stress: Option<stress::FrameProbe>,
    pub(crate) stress_composer: bool,
    runtime: Arc<ServerRuntime>,
    outbound: Sender<ClientMessage>,
    snapshot_number: u64,
    open_on_connect: Option<String>,
    first_paint: Option<stress::OpeningPaint>,
    reconnect_allowed: bool,
    reconnect_attempt: u32,
    reconnect_timer: Option<Task<()>>,
    pending_open: Option<Instant>,
    start_visible: bool,
    audio: sound::Audio,
    audio_due: Option<Instant>,
    audio_timer: Option<Task<()>>,
    prompt_suggestion: Option<String>,
    stale: bool,
    pending_switch: Option<switch::Pending>,
    switch_reveal: Option<Instant>,
    pub(crate) window_visible: bool,
    window_title: String,
    desktop_notices: attention::DesktopNotices,
    shell_jobs: attention::Jobs,
    shortcut_status: shortcuts::Status,
    tray: tray::Approvals,
    heads_up: heads_up::HeadsUpState,
    bottom_row_height: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    focus_layer: Entity<FocusLayer>,
    focus_lite: bool,
    work_focus: Option<FocusHandle>,
    work_restored: Option<Instant>,
    notice_last: Option<SharedString>,
    notice_info: Option<SharedString>,
    notice_timer: Option<Task<()>>,
    pub(crate) offline_replay: bool,
    toast_deadline: Option<f64>,
    toast_timer: Option<Task<()>>,
    toast_paused_since: Option<f64>,
    toast_pause_ms: f64,
    toast_leaving: std::collections::HashMap<String, f64>,
    show_all_toasts: bool,
    debug_toast_until: Option<f64>,
    pub(crate) parts: part::Parts,
}

impl Desktop {
    pub fn new(
        runtime: Arc<ServerRuntime>,
        config: Option<stress::Config>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::bind_panel_keys(cx);
        crate::dock::bind_subsession_keys(cx);
        Self::bind_shortcut_actions(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-f", FindInConversation, Some("Tarcsweb")),
            KeyBinding::new("escape", CloseConversationFind, Some("ConversationFind")),
            KeyBinding::new("escape", CloseConversationFind, Some("ConversationReader")),
            KeyBinding::new("space", ToggleReading, Some("ConversationReader")),
            KeyBinding::new("n", DenyVisiblePermission, Some("Tarcsweb")),
        ]);
        let panel_ui = if config.is_some() {
            PanelState::default()
        } else {
            PanelState::load()
        };
        let palette = Palette::new(panel_ui.preferences.appearance(window));
        palette.install(window, cx);
        Theme::update(cx, |theme| {
            theme.font_family = panel_ui.preferences.app_font()
        });
        cx.observe_window_appearance(window, |app, window, cx| {
            if app.panel_ui.preferences.follows_system() {
                app.apply_native_appearance(window, cx);
            }
        })
        .detach();
        cx.observe_window_activation(window, |app, window, cx| {
            if window.is_window_active() {
                // The window used last gets the file manager's "open here".
                app.request(ClientMessage::Seen);
                app.desktop_notices.clear();
                if app.reconnect_allowed && !app.store.connected() {
                    app.reconnect(window, cx);
                } else {
                    app.claim_audio_speaker();
                }
            }
            cx.notify();
        })
        .detach();
        cx.observe_window_visibility(window, |app, visibility, window, cx| {
            app.window_visible = visibility.is_visible();
            if app.window_visible && app.reconnect_allowed && !app.store.connected() {
                app.reconnect(window, cx);
            }
            app.sync_audio(cx);
            cx.notify();
        })
        .detach();
        let open_on_connect = std::env::var("TARCSWEB_GPUI_SESSION")
            .ok()
            .or_else(|| panel_ui.preferences.last_session.clone());
        let panel = panel_ui
            .preferences
            .side_tab
            .unwrap_or(crate::panels::PanelId::Tasks);
        window.set_app_id(crate::APP_ID);
        window.on_next_frame(|window, cx| {
            if !window.is_maximized()
                && !window.is_fullscreen()
                && window.display(cx).is_some_and(|display| {
                    window.viewport_size().height >= display.bounds().size.height
                })
            {
                window.zoom_window();
            }
            crate::media::open_dev_hook(window, cx);
        });
        let composer = Self::init_composer(window, cx);
        let list = ListState::new(0, ListAlignment::Bottom, px(360.));
        list.set_follow_mode(FollowMode::Tail);
        let weak = cx.weak_entity();
        list.set_scroll_handler(move |_, window, cx| {
            let weak = weak.clone();
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |app, cx| {
                    app.conversation_scroll.manual_scroll();
                    app.conversation_scrolled(window, cx);
                    app.schedule_history_trim(cx);
                    cx.notify();
                });
            });
        });
        let offline_replay = Self::offline_replay_requested();
        let mut store = Store::default();
        let outbound = if offline_replay {
            store.connection = ConnectionState::Disconnected;
            async_channel::bounded(1).0
        } else {
            Self::connect(runtime.clone(), window, cx)
        };
        let probe = config.map(|config| stress::start(config, window, cx));
        let (shortcut_status, tray) = if probe.is_none() {
            attention::init(window, cx);
            (Self::start_global_shortcuts(window, cx), tray::Approvals::start(window, cx))
        } else {
            Default::default()
        };

        Self {
            store,
            palette,
            text_scale: panel_ui.preferences.text_scale(),
            list,
            conversation_scroll: ConversationScroll::default(),
            conversation_find: ConversationFind::default(),
            conversation_reading: ConversationReading::default(),
            practice: Default::default(),
            work_pill_bottom: None,
            plugin_notice_open: false,
            plugin_attachment: None,
            conversation_focus: cx.focus_handle(),
            panel_tabs_focus: std::array::from_fn(|_| cx.focus_handle()),
            pairing: Default::default(),
            pair_drafts: Default::default(),
            panel_toggle_focus: cx.focus_handle(),
            composer,
            composer_ui: Default::default(),
            composer_triggers: crate::composer::ComposerTriggers::new(cx),
            dock_open: false,
            dock_motion: crate::dock::DockMotion::default(),
            dock_folder_focus: std::array::from_fn(|_| cx.focus_handle()),
            rename_title_focus: cx.focus_handle(),
            all_sessions_focus: cx.focus_handle(),
            dock_tab_focus: HashMap::new(),
            dock_menu_focus: None,
            dock_layout_motion: DockLayoutMotion::default(),
            top_dock_bounds: crate::dock::DockBounds::default(),
            side_dock_bounds: crate::dock::DockBounds::default(),
            sidebar_scroll: gpui::ScrollHandle::new(),
            title_row_bounds: Default::default(),
            gutter: Gutter::default(),
            capture_hover_at: std::env::var("TARCSWEB_GPUI_CAPTURE_HOVER_AT")
                .ok()
                .and_then(|at| {
                    let (x, y) = at.split_once(',')?;
                    Some(gpui::point(px(x.trim().parse().ok()?), px(y.trim().parse().ok()?)))
                }),
            panel,
            call_active: false,
            call: None,
            call_transport: Default::default(),
            panel_ui,
            github: Default::default(),
            opening: None,
            stress: probe,
            stress_composer: false,
            outbound,
            runtime,
            snapshot_number: 0,
            open_on_connect,
            first_paint: None,
            reconnect_allowed: !offline_replay,
            reconnect_attempt: 0,
            reconnect_timer: None,
            pending_open: None,
            start_visible: false,
            audio: sound::Audio::default(),
            audio_due: None,
            audio_timer: None,
            prompt_suggestion: None,
            stale: false,
            pending_switch: None,
            switch_reveal: None,
            window_visible: window.is_visible(),
            window_title: String::new(),
            desktop_notices: attention::DesktopNotices::default(),
            shell_jobs: attention::Jobs::default(),
            shortcut_status,
            tray,
            heads_up: heads_up::HeadsUpState::default(),
            bottom_row_height: Default::default(),
            focus_layer: install_focus_layer(cx),
            focus_lite: false,
            work_focus: None,
            work_restored: None,
            notice_last: None,
            notice_info: None,
            notice_timer: None,
            offline_replay,
            toast_deadline: None,
            toast_timer: None,
            toast_paused_since: None,
            toast_pause_ms: 0.,
            toast_leaving: Default::default(),
            show_all_toasts: false,
            debug_toast_until: None,
            parts: part::Parts::new(cx),
        }
    }

    fn connect(
        runtime: Arc<ServerRuntime>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Sender<ClientMessage> {
        let (outbound, inbound) = server::start(runtime);
        cx.spawn_in(window, async move |weak, cx| {
            while let Ok(message) = inbound.recv().await {
                let updated = cx.update(|window, cx| {
                    weak.update(cx, |app, cx| {
                        if let Some(probe) = &app.stress {
                            probe.request_frame();
                        }
                        app.receive(message, window, cx);
                        for _ in 0..127 {
                            let Ok(message) = inbound.try_recv() else {
                                break;
                            };
                            app.receive(message, window, cx);
                        }
                        cx.notify();
                    })
                });
                if !matches!(updated, Ok(Ok(()))) {
                    break;
                }
            }
        })
        .detach();
        outbound
    }

    fn reconnect(&mut self, window: &Window, cx: &Context<Self>) {
        if !self.offline_replay && matches!(self.store.connection, ConnectionState::Disconnected) {
            self.reconnect_timer = None;
            self.reconnect_allowed = true;
            self.store.connection = ConnectionState::Connecting;
            self.outbound = Self::connect(self.runtime.clone(), window, cx);
        }
    }

    pub(crate) fn lite_mode(&self) -> bool {
        self.store.perf.as_ref().or_else(|| {
            self.store
                .settings
                .as_ref()
                .and_then(|settings| settings.perf.as_ref())
        }) == Some(&PerfProfile::Lite)
    }

    pub(crate) fn engine_ready(&mut self, generation: u64) {
        if generation > 0 {
            self.request(ClientMessage::EngineReady { r#gen: generation as f64 });
        }
    }

    pub(crate) fn request(&mut self, mut message: ClientMessage) -> bool {
        if self.offline_replay {
            return false;
        }
        // Behave mode drops writes before they leave and reports them as sent, like the web filter.
        if !behave::allows(&message, &self.store) {
            return true;
        }
        let opening = matches!(
            &message,
            ClientMessage::Open { .. }
                | ClientMessage::Resume { .. }
                | ClientMessage::ContinueInWorktree { .. }
        );
        if opening
            && self
                .pending_open
                .is_some_and(|at| at.elapsed() < Duration::from_secs(8))
        {
            return false;
        }
        if self.store.connected() {
            match &mut message {
                ClientMessage::Send { style, .. }
                | ClientMessage::Warm { style, .. }
                | ClientMessage::Reload { style, .. }
                | ClientMessage::ResumeTurn { style, .. } => {
                    if style.is_none() {
                        *style = self.panel_ui.preferences.reply_style();
                    }
                }
                _ => {}
            }
            let send = match &message {
                ClientMessage::Send {
                    session_id,
                    id: Some(id),
                    ..
                } => Some((session_id.clone(), id.clone())),
                _ => None,
            };
            if self.runtime.try_send(&self.outbound, message) {
                if opening {
                    self.pending_open = Some(Instant::now());
                }
                if let Some((session, id)) = send {
                    if self.is_selected(&session) {
                        self.stop_conversation_reading();
                    }
                    self.conversation_scroll.record_send(&session, &id);
                    self.audio.sent();
                }
                return true;
            }
        }
        self.store.notice = Some(tr("The server connection is unavailable.").into());
        false
    }

    pub(crate) fn select(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let was_pending = self.pending_switch.take().is_some();
        self.switch_reveal = None;
        let selected = self.is_selected(&id);
        if (selected && !was_pending) || !self.request(self.store.hello(Some(id.clone()))) {
            return;
        }
        if !selected {
            self.perform_selection(id, window, cx);
        }
    }

    fn perform_selection(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_conversation_position(&id);
        self.reset_link_ui(window, cx);
        self.start_visible = false;
        self.stop_conversation_reading();
        self.plugin_notice_open = false;
        self.plugin_attachment = None;
        self.heads_up.reset_viewport();
        self.prompt_suggestion = None;
        self.store.select(id.clone());
        self.sync_shell_peeks();
        self.sync_pair_panel();
        self.show_all_toasts = false;
        self.toast_paused_since = None;
        self.toast_pause_ms = 0.;
        self.toast_leaving.clear();
        self.panel_ui.expanded = false;
        self.panel_ui.work_sheet = false;
        self.panel_ui.panel_hidden_changed = None;
        self.panel_ui.hidden = self.panel_ui.preferences.minimized_sessions.contains(&id);
        if self.stress.is_none() && self.panel_ui.preferences.last_session.as_ref() != Some(&id) {
            self.panel_ui.preferences.last_session = Some(id);
            self.save_native_preferences();
        }
        self.reset_find_session(window, cx);
        self.conversation_scroll.history_error = None;
        self.conversation_scroll.edge_resume = None;
        self.conversation_scroll.notice_session_opened = Some(Instant::now());
        self.panel_ui.history_target = None;
        self.store.notice = None;
        self.opening = Some(Instant::now());
        self.first_paint = None;
        self.list.reset(self.store.active.transcript.rows.len());
        self.jump_to_latest();
        self.reset_composer(window, cx);
    }

    pub(crate) fn show_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.current.is_none() || !self.request(self.store.hello(None)) {
            return;
        }
        self.remember_conversation_position("");
        self.pending_switch = None;
        self.switch_reveal = None;
        self.stop_conversation_reading();
        self.store.leave_session();
        self.sync_shell_peeks();
        self.start_visible = true;
        self.opening = None;
        self.first_paint = None;
        self.panel_ui.expanded = false;
        self.panel_ui.work_sheet = false;
        self.panel_ui.history_target = None;
        self.plugin_notice_open = false;
        self.heads_up.reset_viewport();
        self.prompt_suggestion = None;
        self.reset_find_session(window, cx);
        self.list.reset(0);
        self.reset_composer(window, cx);
        cx.notify();
    }

    pub(crate) fn can_write(&self) -> bool {
        // The silent recap uses the normal reply button while request() blocks server actions.
        self.stress.is_none()
            && self.pending_switch.is_none()
            && (self.store.connected() || self.capture_has_session() && self.store.voice_on)
            && self.store.selected().is_some()
    }

    fn should_notify(&self, window: &Window) -> bool {
        self.stress.is_none()
            && self.panel_ui.preferences.desktop_notifications
            && !window.is_window_active()
    }

    fn observe_session_attention(
        &mut self,
        roster: &[crate::protocol::SessionSummary],
        window: &Window,
        cx: &Context<Self>,
    ) {
        self.desktop_notices.retain_sessions(roster);
        let show = self.should_notify(window);
        for session in roster {
            let Some(previous) = self.store.roster.iter().find(|row| row.id == session.id) else { continue };
            if session.link_unread.unwrap_or(0.) <= previous.link_unread.unwrap_or(0.) {
                continue;
            }
            // A new link note chimes even with the window in front; the notice follows the usual rule.
            self.audio.link_note();
            if show {
                let body = self.store.links.get(&session.id).and_then(|link| match link {
                    crate::protocol::LinkState::Case3 { peer, feed, .. } => feed
                        .iter()
                        .find(|f| f.from == crate::protocol::LinkFeedItemFrom::Peer
                            && f.author != crate::protocol::LinkFeedItemAuthor::App && f.seen.is_none())
                        // A secret's text is its value; the notice names it only.
                        .map(|f| match f.kind {
                            crate::protocol::LinkFeedItemKind::Secret => match &f.name {
                                Some(name) => trf("{peer}: secret {name}", &[("peer", &peer.name), ("name", name)]),
                                None => trf("{peer}: secret", &[("peer", &peer.name)]),
                            },
                            _ => format!("{}: {}", peer.name, f.text.chars().take(140).collect::<String>()),
                        }),
                    _ => None,
                });
                self.desktop_notices.show(session, attention::NoticeTag::Link, body.unwrap_or_else(|| tr("New link note").into()), window, cx);
            }
        }
        if !show {
            return;
        }
        let before: std::collections::HashMap<_, _> = self
            .store
            .roster
            .iter()
            .map(|session| (session.id.as_str(), session))
            .collect();
        for session in roster {
            let Some(previous) = before.get(session.id.as_str()) else {
                continue;
            };
            let waiting = session.needs_you && !previous.needs_you;
            let finished = previous.state == DockState::Working
                && matches!(session.state, DockState::Done | DockState::Idle);
            if waiting || finished {
                self.desktop_notices.show(
                    session,
                    attention::NoticeTag::Turn,
                    tr(if waiting {
                        "Waiting for your answer"
                    } else {
                        "Finished"
                    }).into(),
                    window,
                    cx,
                );
            }
        }
    }

    fn observe_agent_attention(&mut self, session_id: &str, window: &Window, cx: &Context<Self>) {
        let Some(session) = self.store.roster.iter().find(|session| session.id == session_id) else {
            return;
        };
        if let Some(panel) = self.store.panels.get(session_id) {
            let show = self.should_notify(window);
            self.desktop_notices.observe_agents(session, &panel.agents, show, window, cx);
        }
    }

    fn sync_window_feedback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.store.selected().map_or_else(
            || "tarcsweb".to_owned(),
            |session| format!("{} · {}", session.name, crate::dock::basename(&session.cwd)),
        );
        let title = if self.store.roster.iter().any(|session| session.needs_you) {
            format!("● {name}")
        } else {
            name
        };
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        if self.store.notice != self.notice_last {
            self.notice_last.clone_from(&self.store.notice);
            self.notice_timer = self.store.notice.clone().filter(|_| !self.offline_replay).map(|notice| {
                let timer = cx.background_executor().timer(Duration::from_secs(6));
                cx.spawn(async move |weak, cx| {
                    timer.await;
                    let _ = weak.update(cx, |app, cx| {
                        if app.store.notice.as_ref() == Some(&notice) {
                            app.store.notice = None;
                            app.notice_info = None;
                            cx.notify();
                        }
                    });
                })
            });
        }
    }

    pub(crate) fn load_history(&mut self) {
        if !self.store.active.history_loading
            && let (Some(session_id), Some(before)) =
                (self.store.current.clone(), self.store.active.older)
        {
            self.store.active.history_loading = self.request(ClientMessage::HistoryLoad {
                session_id,
                before,
                id: None,
                until: None,
            });
        }
    }

    pub(crate) fn receive(&mut self, incoming: Incoming, window: &mut Window, cx: &mut Context<Self>) {
        let message = match incoming {
            Incoming::Connected(endpoint) => {
                self.store.connection_generation += 1;
                self.reconnect_attempt = 0;
                self.reconnect_timer = None;
                self.store.notice = None;
                // The server resends live links after hello, so a removal missed while away cannot linger.
                self.store.links.clear();
                self.store.connection = ConnectionState::Connected {
                    port: endpoint.port,
                    web_port: endpoint.web_port,
                    owned: endpoint.owned,
                };
                if self.stress.is_none() {
                    let mode = if endpoint.owned { "owned" } else { "attached" };
                    eprintln!("Connected to {mode} tarcsweb on port {}", endpoint.port);
                }
                self.request(self.store.hello(self.store.current.clone()));
                // A client opened by a view engine switch reports itself once it is connected.
                if self.store.connection_generation == 1 {
                    self.engine_ready(crate::single::engine_gen());
                }
                self.request(ClientMessage::SettingsLoad);
                self.request(ClientMessage::ClaudeAccountsList);
                self.request(ClientMessage::VoiceCapabilities { native: false });
                self.request(ClientMessage::ListPast { fresh: None });
                if window.is_window_active() {
                    self.claim_audio_speaker();
                }
                return;
            }
            Incoming::Closed => {
                self.panel_ui.stop_account_checks();
                self.call_disconnected(cx);
                self.outbound.close();
                self.heads_up.clear_answers();
                self.pairing_disconnected(window, cx);
                self.pending_switch = None;
                self.pending_open = None;
                self.panel_ui.runbar.disconnected();
                self.panel_ui.search_disconnected();
                self.github_disconnected();
                self.link_disconnected();
                self.switch_reveal = None;
                self.audio.disconnected();
                self.sync_audio(cx);
                self.store.connection = ConnectionState::Disconnected;
                self.reset_shell_connection();
                self.sync_tray();
                if self.store.active.history_loading {
                    self.conversation_scroll.history_error = Some(Instant::now());
                    self.store.active.history_loading = false;
                }
                self.composer_disconnected();
                self.panel_ui.history_target = None;
                self.panel_ui.settings_request = None;
                self.opening = None;
                if self.reconnect_attempt == 0 {
                    self.store.notice = Some(tr(if self.store.connection_generation == 0 {
                        "Can't reach the local server. Retrying…"
                    } else {
                        "Disconnected from the local server."
                    }).into());
                }
                if self.reconnect_allowed && self.stress.is_none() {
                    let delay = (300_u64 << self.reconnect_attempt.min(5)).min(5000);
                    self.reconnect_attempt = self.reconnect_attempt.saturating_add(1);
                    let timer = cx.background_executor().timer(Duration::from_millis(delay));
                    self.reconnect_timer = Some(cx.spawn_in(window, async move |weak, cx| {
                        timer.await;
                        let _ = cx.update(|window, cx| {
                            let _ = weak.update(cx, |app, cx| {
                                if app.reconnect_allowed {
                                    app.reconnect(window, cx);
                                }
                                cx.notify();
                            });
                        });
                    }));
                }
                return;
            }
            Incoming::Message(message) => *message,
        };
        let Some(message) = self.stage_switch_message(message, window, cx) else {
            return;
        };
        if let ServerMessage::OpenFolder { cwd, resume } = message {
            // Raise by the current title before the switch renames the window.
            self.request(ClientMessage::Raise { title: self.window_title.clone() });
            cx.activate(true);
            window.activate_window();
            match resume {
                Some(id) => self.open_session(id, window, cx),
                None => self.open_folder(cwd, window, cx),
            }
            cx.notify();
            return;
        }
        self.observe_call(&message, cx);
        self.observe_call_panel(&message, cx);
        self.observe_audio(&message, window, cx);
        self.panel_ui
            .observe(&message, self.store.current.as_deref());
        self.github_observe(&message, cx);
        self.observe_pairing(&message, window, cx);
        self.observe_link(&message, window, cx);
        self.observe_practice(&message, window, cx);
        if self.observe_composer_message(&message, window, cx) {
            return;
        }
        let panel_session = match &message {
            ServerMessage::Panel { session_id, .. } => Some(session_id.clone()),
            _ => None,
        };
        let pt_br = crate::i18n::pt_br();
        let tray_updated = matches!(&message, ServerMessage::Events { .. } | ServerMessage::PeekEvents { .. } | ServerMessage::ContentJob { .. } | ServerMessage::Settings { .. });
        self.observe_shell_message(&message, window, cx);
        crate::content::observe(&message);
        let message = self.store.apply_message(message);
        if crate::i18n::pt_br() != pt_br {
            self.list.remeasure();
            self.retranslate_sidebar_search(window, cx);
            self.retranslate_link_note(window, cx);
            cx.refresh_windows();
        }
        if let Some(session_id) = panel_session {
            self.observe_agent_attention(&session_id, window, cx);
        }
        if tray_updated || crate::i18n::pt_br() != pt_br {
            self.sync_tray();
        }
        let Some(message) = message else {
            return;
        };
        match message {
            ServerMessage::Event(event) if self.is_selected(&event.session_id) => {
                let start = self.store.active.transcript.rows.len();
                let changed = self.apply_shell_event(event, window, cx);
                self.resize_rows(start, changed);
                self.schedule_send_pin(window, cx);
                self.observe_new_conversation_rows(start);
                self.recount_conversation_find();
                self.schedule_history_trim(cx);
                self.reveal_shell_target(window, cx);
            }
            ServerMessage::Sessions { open, .. } => {
                self.observe_session_attention(&open, window, cx);
                if self.store.roster.is_empty() && self.stress.is_none() {
                    // Web dock order: saved order, then the restored session, then the roster (store.ts selectSession, mergeDock).
                    let mut order = self.panel_ui.preferences.tab_order.clone();
                    for id in self.open_on_connect.iter().chain(&self.store.tab_order) {
                        if !order.contains(id) {
                            order.push(id.clone());
                        }
                    }
                    self.store.tab_order = order;
                }
                let selected_roots: Vec<_> = self.store.view_roots.keys().cloned().collect();
                self.store.replace_roster(open);
                self.sync_pair_panel();
                for id in selected_roots {
                    if self.store.view_root(&id).is_none() {
                        self.github_root_changed(&id, cx);
                    }
                }
                let open: std::collections::HashSet<String> = self.store.roster.iter().map(|s| s.id.clone()).collect();
                crate::blocks::forget_closed_replays(|id| open.contains(id), cx);
                self.dock_tab_focus.retain(|id, _| self.store.tab_order.contains(id));
                for id in &self.store.tab_order {
                    self.dock_tab_focus.entry(id.clone()).or_insert_with(|| cx.focus_handle());
                }
                if let Some(id) = self
                    .open_on_connect
                    .take()
                    .filter(|id| self.store.tab_order.contains(id))
                {
                    self.select(id, window, cx);
                } else if self.stress.is_none()
                    && !self.start_visible
                    && self.store.selected().is_none()
                {
                    if let Some(id) = self.store.tab_order.first().cloned() {
                        self.select(id, window, cx);
                    } else {
                        self.store.current = None;
                        self.store.active = SessionState::default();
                        self.list.reset(0);
                        self.reset_composer(window, cx);
                    }
                }
                self.sync_shell_peeks();
                self.sync_tray();
            }
            ServerMessage::Opened { session_id, widget } => {
                self.pending_open = None;
                if widget.is_none() {
                    self.select(session_id, window, cx);
                    self.focus_composer(window, cx);
                }
            }
            ServerMessage::Hello {
                session_id,
                found,
                server_id,
                defaults,
                browser_key,
                protocol,
                reset,
                ..
            } => {
                if reset || self.store.server_id.as_ref() != Some(&server_id) {
                    self.store.invalidate_cache();
                }
                self.store.server_id = Some(server_id);
                self.store.defaults = Some(defaults);
                self.store.browser_key = Some(browser_key);
                self.stale = protocol
                    .is_some_and(|version| version != f64::from(crate::protocol::PROTOCOL_VERSION));
                if session_id.as_ref().is_some_and(|id| self.is_selected(id)) && !found {
                    self.opening = None;
                    self.store.notice = Some(tr("This session could not be opened.").into());
                }
            }
            ServerMessage::Events {
                session_id,
                events,
                older,
                status,
                replace,
            } if self.is_selected(&session_id) => {
                if replace.is_some() {
                    self.reset_composer_queue();
                    self.store.active = SessionState {
                        older: older.flatten(),
                        ..Default::default()
                    };
                    self.list.reset(0);
                    self.jump_to_latest();
                }
                let start = self.store.active.transcript.rows.len();
                let changed: HashSet<_> = events
                    .into_iter()
                    .filter_map(|event| self.apply_event(event))
                    .collect();
                if let Some(status) = status {
                    self.store.active.transcript.set_snapshot_status(status);
                }
                self.resize_rows(start, changed);
                self.schedule_send_pin(window, cx);
                self.observe_new_conversation_rows(start);
                self.schedule_history_trim(cx);
                self.snapshot_number += 1;
                self.reveal_shell_target(window, cx);
                if let Some(started) = self.opening.take()
                    && self.stress.is_none()
                {
                    self.capture_conversation_row(window, cx);
                    self.capture_conversation_find(window, cx);
                    self.capture_composer_menu(window, cx);
                    self.capture_link_fixture(window, cx);
                    self.first_paint = Some(stress::OpeningPaint::new(
                        started,
                        self.store.active.loaded_events,
                        self.store.active.transcript.rows.len(),
                    ));
                }
            }
            ServerMessage::History {
                session_id,
                before,
                events,
                older,
                error,
            } if self.is_selected(&session_id) && self.store.active.older == Some(before) => {
                self.store.active.history_loading = false;
                let reveal = self.conversation_scroll.reveal_after_history.take();
                let find = self.panel_ui.history_target.take();
                if let Some(error) = error {
                    self.conversation_scroll.capture_history = false;
                    self.conversation_scroll.history_error = Some(Instant::now());
                    self.store.notice = Some(error.into());
                    self.complete_find_history(false, window, cx);
                    return;
                }
                self.conversation_scroll.history_error = None;
                let (added, changed) = self.store.active.prepend(events, older);
                self.list.splice(0..0, added);
                for index in changed {
                    self.list.remeasure_items(index + added..index + added + 1);
                }
                // The former first row drew the 28 px history-top slot; its cached height is stale now.
                if added > 0 {
                    self.list.remeasure_items(added..added + 1);
                }
                self.complete_find_history(true, window, cx);
                if self.conversation_scroll.capture_history {
                    self.capture_conversation_row(window, cx);
                }
                self.schedule_history_trim(cx);
                if let Some(id) = reveal
                    && !self.jump_to_conversation_item(&id, window, cx)
                {
                    self.store.notice = Some(tr("The message could not be opened.").into());
                }
                if let Some(id) = find
                    && !self.reveal_history_match(&id, window, cx)
                {
                    self.store.notice = Some(tr("The search result could not be opened.").into());
                }
            }
            ServerMessage::HistoryFound {
                session_id,
                query,
                hits,
                more,
                error,
            } if self.is_selected(&session_id) => {
                self.found_in_conversation(&query, hits, more, error.is_some(), window, cx);
            }
            ServerMessage::Notice { message, tone, .. } => {
                if tone != Some(ServerMessageNoticeTone::Info) {
                    self.pending_open = None;
                }
                let notice = SharedString::from(message);
                self.notice_info =
                    (tone == Some(ServerMessageNoticeTone::Info)).then(|| notice.clone());
                self.store.notice = Some(notice);
            }
            ServerMessage::UiPrompt {
                session_id,
                id,
                op,
                text,
                mode,
            } => {
                self.answer_ui_prompt(session_id, id, op, text, mode, window, cx);
            }
            ServerMessage::RunFullLog { folder, id, text } => {
                self.open_project_log(folder, id, text, window, cx);
            }
            ServerMessage::Bye | ServerMessage::Quitting => {
                self.reconnect_allowed = false;
                self.reconnect_timer = None;
                self.tray_quit_confirmed(cx);
            }
            ServerMessage::OpenSurfaceResult { id, error: Some(error) } if id.starts_with("gpui-tray-") => {
                attention::raise(window, cx, None);
                self.store.notice = Some(error.into());
            }
            // Another view engine opened after this client started; the server stays up for it.
            ServerMessage::EngineOpened { mode, r#gen } if mode != crate::protocol::OpenMode::Native
                && r#gen > crate::single::engine_gen() as f64
                && self.stress.is_none() =>
            {
                self.reconnect_allowed = false;
                self.runtime.release();
                cx.quit();
            }
            _ => {}
        }
    }

    pub(crate) fn show_restored_prompt_notice(&mut self, notice: SharedString) {
        self.notice_info = Some(notice.clone());
        self.store.notice = Some(notice);
    }

    pub(crate) fn is_selected(&self, id: &str) -> bool {
        self.store.current.as_deref() == Some(id)
    }

    fn apply_event(&mut self, event: SeqEvent) -> Option<usize> {
        if event.seq > self.store.active.last_seq {
            if let ServerEvent::PermissionResolved { id, .. } = &event.body {
                self.heads_up.finish_answer(&event.session_id, id);
            }
            self.observe_composer_event(&event);
            self.conversation_scroll.acknowledge(&event);
        }
        self.store.active.apply(event)
    }

    pub(crate) fn resize_rows(&self, old_count: usize, changed: impl IntoIterator<Item = usize>) {
        let added = self.store.active.transcript.rows.len() - old_count;
        if added > 0 {
            self.list.splice(old_count..old_count, added);
        }
        for index in changed {
            if index < old_count {
                self.list.remeasure_items(index..index + 1);
            }
        }
    }

    pub(crate) fn page(&mut self, down: bool) {
        let height = self.list.viewport_bounds().size.height;
        self.scroll_by(height * if down { 0.85 } else { -0.85 });
    }

    fn scroll_by(&mut self, distance: gpui::Pixels) {
        self.conversation_scroll.manual_scroll();
        let end = self.list.max_offset_for_scrollbar().y;
        let top = (-self.list.scroll_px_offset_for_scrollbar().y).min(end);
        self.list
            .set_offset_from_scrollbar(gpui::point(px(0.), -(top + distance).clamp(px(0.), end)));
        if distance < px(0.) && self.list.logical_scroll_top().item_ix < 3 {
            self.load_history();
        }
    }

    pub(crate) fn jump_to_latest(&mut self) {
        self.conversation_scroll.clear_pin();
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to_end();
    }

    pub(crate) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = Palette::new(self.palette.appearance.next());
        self.palette.install(window, cx);
        self.list.remeasure();
    }

    pub(crate) fn web_url(&self) -> Option<String> {
        match self.store.connection {
            ConnectionState::Connected { web_port, .. } => {
                Some(format!("http://127.0.0.1:{web_port}"))
            }
            _ => None,
        }
    }

    fn connection_notice_top(&self, viewport: Pixels) -> Pixels {
        self.title_row_bounds.get()
            .map_or(px(if viewport >= px(1600.) { 48. } else { 86. }), |bounds| bounds.bottom() + px(8.))
    }

    fn show_connection_status(&self) -> bool {
        !self.store.connected() && !self.capture_has_session()
    }

    pub(crate) fn connection_notice_bottom(&self, viewport: Pixels) -> Option<Pixels> {
        (self.store.notice.is_some() || self.show_connection_status())
            .then(|| self.connection_notice_top(viewport) + px(CONNECTION_NOTICE_HEIGHT))
    }

    fn render_connection_notice(&self, viewport: Pixels, top: Pixels, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        let disconnected = self.show_connection_status();
        let notice = self.store.notice.clone().or_else(|| {
            disconnected.then(|| {
                tr(if !self.reconnect_allowed {
                    "Disconnected from the local server."
                } else if self.store.connection_generation == 0 && self.reconnect_attempt == 0 {
                    "Connecting…"
                } else {
                    "Reconnecting…"
                }).into()
            })
        })?;
        let info = self.store.notice.is_none() || self.notice_info.as_ref() == Some(&notice);
        let notice = display_notice(notice);
        let tooltip = notice.clone();
        let p = self.palette;
        Some(div().absolute().top(top).left_0().right_0().flex().justify_center()
            .child(div().id("connection-notice").role(if info { Role::Status } else { Role::Alert })
                .aria_label(notice.clone()).h(px(CONNECTION_NOTICE_HEIGHT)).max_w((viewport * 0.60).min(px(560.)))
                .min_w_0().px(px(8.)).rounded(px(6.)).bg(p.soft).flex().items_center().gap(px(6.))
                .text_color(if info { p.muted } else { p.red }).text_size(self.text_scale.size(TypeRole::Meta))
                .tooltip(move |window, cx| crate::theme::Tip::new(tooltip.clone()).build(window, cx))
                .child(div().min_w_0().truncate().child(notice))
                .children((!self.offline_replay && matches!(self.store.connection, ConnectionState::Disconnected)).then(|| {
                    Button::new("reconnect").cursor_pointer().ghost().h(px(22.)).px(px(6.))
                        .label(tr("Retry")).tooltip(tr("Retry connection"))
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.reconnect(window, cx);
                            cx.notify();
                        }))
                })))
            .into_any_element())
    }

    fn render_toasts(&mut self, top: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        let held = self
                .store
                .selected()
                .is_some_and(|session| session.needs_you);
        if held {
            self.toast_paused_since.get_or_insert(now);
        } else if let Some(paused) = self.toast_paused_since.take() {
            self.toast_pause_ms += (now - paused).max(0.);
        }
        let fade = if cx.reduce_motion() { 0. } else { 160. };
        let mut visible: Vec<_> = self
            .store
            .current
            .as_ref()
            .filter(|_| self.window_visible && !held)
            .and_then(|id| self.store.notifications.get(id))
            .into_iter()
            .flat_map(|notices| {
                notices.toasts.iter().filter_map(|toast| {
                    let until = (toast.until + self.toast_pause_ms).min(
                        self.toast_leaving
                            .get(&toast.id)
                            .copied()
                            .unwrap_or(f64::INFINITY),
                    );
                    (until > now && !notices.dismissed_toasts.contains(&toast.id))
                        .then(|| (toast.clone(), until))
                })
            })
            .collect();
        if let Some(until) = self.debug_toast_until.filter(|until| *until > now && self.window_visible) {
            visible.push((crate::protocol::Toast {
                id: "debug-toast".into(),
                text: tr("This is a debug toast.").into(),
                until,
            }, until));
        }
        let deadline = visible
            .iter()
            .map(|(_, until)| {
                if until - now > fade {
                    until - fade
                } else {
                    *until
                }
            })
            .min_by(f64::total_cmp);
        let hidden = if self.show_all_toasts {
            0
        } else {
            visible.len().saturating_sub(2)
        };
        if deadline != self.toast_deadline {
            self.toast_deadline = deadline;
            self.toast_timer = deadline.map(|deadline| {
                let timer = cx
                    .background_executor()
                    .timer(Duration::from_millis((deadline - now).ceil() as u64));
                cx.spawn(async move |weak, cx| {
                    timer.await;
                    let _ = weak.update(cx, |_, cx| cx.notify());
                })
            });
        }
        let toasts = self.store.current.clone();
        let palette = self.palette;
        div()
            .id("toast-slot")
            .absolute()
            .top(top)
            .left(px(16.))
            .right(px(16.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .text_size(self.text_scale.size(TypeRole::Ui) / 0.9)
            .when(hidden > 0, |slot| {
                slot.child(
                    Button::new("more-toasts").cursor_pointer()
                        .ghost()
                        .h(px(24.)).px(px(10.)).rounded_full()
                        .bg(palette.fill).text_color(palette.on_fill)
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .label(trf("+{n} more", &[("n", &hidden)]))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.show_all_toasts = true;
                            cx.notify();
                        })),
                )
            })
            .children(visible.into_iter().skip(hidden).map(|(toast, until)| {
                let session = toasts.clone();
                let id = toast.id.clone();
                let tooltip = toast.text.clone();
                let toast_row = div()
                    .id(format!("toast-{}", toast.id))
                    .role(Role::Status)
                    .aria_label(toast.text.clone())
                    .rounded(px(10.))
                    .bg(palette.fill)
                    .text_color(palette.on_fill)
                    .shadow(vec![gpui::BoxShadow {
                        color: if palette.appearance.is_light() {
                            gpui::Hsla::from(gpui::rgb(0x3c321e)).opacity(0.55)
                        } else {
                            gpui::black().opacity(0.88)
                        },
                        offset: gpui::point(px(0.), px(10.)),
                        // GPUI blur is the Gaussian sigma; CSS 28px blur is sigma 14.
                        blur_radius: px(14.),
                        spread_radius: px(-10.),
                        inset: false,
                    }])
                    .pl(px(14.))
                    .pr(px(7.))
                    .py(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .max_w(px(560.))
                    .child(div().id("toast-text").min_w_0().font_weight(gpui::FontWeight::NORMAL)
                        .whitespace_normal().line_clamp(3).text_ellipsis()
                        .tooltip(move |window, cx| crate::theme::Tip::new(tooltip.clone()).build(window, cx))
                        .child(toast.text))
                    .child(
                        Button::new(SharedString::from(format!("dismiss-toast-{}", toast.id))).cursor_pointer()
                            .ghost()
                            .size(px(24.))
                            // Kit's 10px button padding clipped the glyph to 4px.
                            .p(px(0.))
                            .rounded(px(6.))
                            .child(
                                gpui_component::Icon::empty()
                                    .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M4 4l6 6M10 4l-6 6" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>"#)
                                    .size(px(14.))
                                    .text_color(palette.on_fill.opacity(0.60)),
                            )
                            .accessibility_label(tr("Dismiss"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if id == "debug-toast" {
                                    app.debug_toast_until = None;
                                    cx.notify();
                                    return;
                                }
                                if fade > 0. && app.toast_leaving.contains_key(&id) {
                                    return;
                                }
                                if fade > 0. {
                                    let now = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_secs_f64()
                                        * 1000.;
                                    app.toast_leaving.insert(id.clone(), now + fade);
                                    cx.notify();
                                } else if let Some(notices) = session
                                    .as_ref()
                                    .and_then(|id| app.store.notifications.get_mut(id))
                                {
                                    notices.dismissed_toasts.insert(id.clone());
                                    cx.notify();
                                }
                            })),
                    );
                if fade > 0. && until - now <= fade {
                    toast_row
                        .with_animation(
                            SharedString::from(format!("toast-exit-{}", toast.id)),
                            Animation::new(Duration::from_millis((until - now).ceil() as u64)),
                            |row, progress| row.opacity(1. - progress),
                        )
                        .into_any_element()
                } else if !cx.reduce_motion() {
                    toast_row
                        .with_animation(
                            SharedString::from(format!("toast-enter-{}", toast.id)),
                            Animation::new(Duration::from_millis(260))
                                .with_easing(crate::dock::chrome_ease),
                            |row, progress| {
                                row.relative()
                                    .top(px(6. * (1. - progress)))
                                    .opacity(progress)
                            },
                        )
                        .into_any_element()
                } else {
                    toast_row.into_any_element()
                }
            }))
    }

    pub(crate) fn capture_debug_toast(&mut self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.;
        self.debug_toast_until = Some(now + 8_000.);
    }

    pub(crate) fn capture_hover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(position) = self.capture_hover_at.take() {
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(450)).await;
                let _ = cx.update(|window, cx| {
                    window.dispatch_event(
                        gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                            position,
                            ..Default::default()
                        }),
                        cx,
                    );
                    window.refresh();
                });
            })
            .detach();
        }
    }
}

const MIN_COLUMN: f32 = 360.;
const CONNECTION_NOTICE_HEIGHT: f32 = 24.;

#[derive(Clone, Copy)]
struct ColumnInsets {
    left: Pixels,
    right: Pixels,
    composer_left: Pixels,
    composer_right: Pixels,
}

impl ColumnInsets {
    // Match the served conversation padding and composer edges at each dock breakpoint.
    /// `card` is None when the Work card is folded to its pill, so the column takes that room back.
    fn for_dock(layout: DockLayout, layout_width: Pixels, viewport: Pixels, card: Option<Pixels>, browser: Pixels) -> Self {
        let narrow = viewport < px(720.);
        let wide = viewport >= px(1024.) && card.is_some();
        let card = card.unwrap_or_default();
        let left = match layout {
            DockLayout::Top => px(if narrow { 14. } else { 16. }),
            DockLayout::Rail => px(GAP + 44. + 14.),
            DockLayout::Sidebar => layout_width + px(if viewport >= px(1024.) { 54. } else { GAP + 14. }),
        };
        let right = if viewport >= px(1024.) && !wide {
            // The folded card leaves the corner to the project commands pill.
            px(240.)
        } else if !wide {
            px(if narrow { 38. } else { 68. })
        } else if layout == DockLayout::Sidebar {
            card + px(GAP + 80.)
        } else {
            card.max(browser) + px(3. * GAP + 64.)
        };
        // From 1024px the column (at most 1080) centres on the window, the title's axis, and narrows on both sides near the
        // dock or the Work card instead of moving (web `--half`).
        let (left, right) = if viewport >= px(1024.) {
            let half = px(540.).min(viewport / 2. - left).min(viewport / 2. - right).max(px(0.));
            (viewport / 2. - half, viewport / 2. - half)
        } else {
            (left, right)
        };
        let (composer_left, composer_right) = if narrow { (px(12.), px(12.)) } else { (left, right) };
        Self {
            left,
            right,
            composer_left,
            composer_right,
        }
    }

    fn interpolate(self, target: Self, progress: f32) -> Self {
        let lerp = |from, to| from + (to - from) * progress;
        Self {
            left: lerp(self.left, target.left),
            right: lerp(self.right, target.right),
            composer_left: lerp(self.composer_left, target.composer_left),
            composer_right: lerp(self.composer_right, target.composer_right),
        }
    }
}

#[derive(Default)]
struct DockLayoutMotion {
    layout: Option<DockLayout>,
    current: Option<ColumnInsets>,
    transition: Option<(Instant, DockLayout, ColumnInsets, f32)>,
    sidebar: f32,
    flight: Option<crate::dock::DockFlight>,
    frame_log: Option<std::rc::Rc<std::cell::RefCell<std::fs::File>>>,
}

impl DockLayoutMotion {
    fn update(
        &mut self,
        layout: DockLayout,
        target: ColumnInsets,
        [top_dock_bounds, side_dock_bounds]: [&crate::dock::DockBounds; 2],
        window: &mut Window,
        reduced_motion: bool,
    ) -> (ColumnInsets, f32, f32) {
        let entering = layout == DockLayout::Sidebar;
        if let Some(previous) = self.layout.replace(layout)
            && previous != layout
        {
            self.transition = self.current.map(|from| (Instant::now(), previous, from, self.sidebar));
            self.flight = match (previous, layout) {
                _ if reduced_motion => None,
                (DockLayout::Top, DockLayout::Sidebar) => Some(top_dock_bounds.flight(false)),
                (DockLayout::Sidebar, DockLayout::Top) => Some(side_dock_bounds.flight(true)),
                _ => None,
            };
            self.frame_log = std::env::var_os("TARCSWEB_GPUI_CAPTURE_MOTION_LOG")
                .and_then(|path| std::fs::File::create(path).ok())
                .map(|file| std::rc::Rc::new(std::cell::RefCell::new(file)));
        }
        let mut insets = target;
        self.sidebar = f32::from(entering);
        let mut rail_opacity = f32::from(layout == DockLayout::Rail);
        if let Some((start, previous, from, from_sidebar)) = self.transition {
            let elapsed = start.elapsed().as_secs_f32() * 1000.;
            let changing_size = previous != DockLayout::Top && layout != DockLayout::Top;
            let duration = if changing_size { 300. } else { 420. + 4. * 14. };
            if !reduced_motion && elapsed < duration {
                let progress = if changing_size {
                    let t = elapsed * 0.030;
                    1. - (1. + t) * (-t).exp()
                } else {
                    crate::theme::bezier([0.16, 1., 0.30, 1.], (elapsed / duration).min(1.))
                };
                insets = from.interpolate(target, progress);
                self.sidebar = from_sidebar + (f32::from(entering) - from_sidebar) * progress;
                if changing_size {
                    rail_opacity = (1. - self.sidebar * 256. / 32.).clamp(0., 1.);
                }
                if let Some(flight) = &mut self.flight {
                    flight.tick(elapsed);
                }
                window.request_animation_frame();
            } else {
                self.transition = None;
                self.flight = None;
            }
        }
        self.current = Some(insets);
        (insets, self.sidebar, rail_opacity)
    }
}

impl Desktop {
    pub(crate) fn dock_flight(&self) -> Option<&crate::dock::DockFlight> {
        self.dock_layout_motion.flight.as_ref()
    }
}

impl Desktop {
    fn sync_shell_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lite = self.lite_mode();
        if self.focus_lite != lite {
            self.focus_lite = lite;
            self.focus_layer.update(cx, |layer, cx| {
                layer.set_lite(lite);
                cx.notify();
            });
        }
        let expanded = self.panel_ui.expanded && self.store.selected().is_some();
        if let Some(handle) = &self.work_focus {
            if !expanded && handle.contains_focused(window, cx) {
                close_focus(window, cx);
            }
            return;
        }
        if !expanded {
            return;
        }
        let desktop = cx.weak_entity();
        let restore = desktop.clone();
        let overlay = FocusOverlay::new(tr("Work"), self.palette, FocusMode::Fill, move |_, _, cx| {
            desktop.update(cx, |app, cx| {
                div().size_full().child(app.render_panel(cx)).into_any_element()
            })
                .unwrap_or_else(|_| gpui::Empty.into_any_element())
        })
        .work()
        .on_close(move |window, cx| {
            window.defer(cx, move |window, cx| {
                let _ = restore.update(cx, |app, cx| {
                    app.work_focus = None;
                    app.panel_ui.expanded = false;
                    app.panel_ui.agent_search = None;
                    if window.viewport_size().width < px(1024.) {
                        app.set_side_panel_hidden(!app.panel_ui.work_sheet, window, cx);
                    } else {
                        app.work_restored = Some(Instant::now());
                        if window.focused(cx).is_none() {
                            app.panel_tab_focus(app.panel).focus(window, cx);
                        }
                    }
                    cx.notify();
                });
            });
        });
        open_focus(overlay, window, cx);
        self.work_focus = window.focused(cx);
    }

    pub(crate) fn bottom_obstruction(&self, window: &Window) -> Pixels {
        self.bottom_row_height.get().unwrap_or_else(|| {
            let working = if window.viewport_size().width >= px(720.) && self.store.selected().is_some() {
                self.working_strip_height()
            } else {
                px(0.)
            };
            self.composer_triggers.layout_height() + self.heads_up.flow_height() + working + px(GAP + 3.)
        })
    }

    pub(crate) fn heads_up_room(&self, window: &Window) -> Pixels {
        let viewport = window.viewport_size();
        let header = self.title_row_bounds.get().map_or(px(82.), |bounds| bounds.bottom());
        let strip = if viewport.width >= px(720.) && self.store.selected().is_some() {
            self.working_strip_height()
        } else {
            px(0.)
        };
        (viewport.height - header - self.composer_triggers.layout_height()
            - strip - px(GAP + 3. + 30. + 48.)).max(px(40.))
    }

    fn title_part(&self, max_width: Pixels, viewport: Pixels, cx: &Context<Self>) -> gpui::AnyElement {
        self.parts.place("title", part::Fit::Measured, move |app, _, cx| app.render_title_row(max_width, viewport, cx).into_any_element())
            .unwrap_or_else(|| self.render_title_row(max_width, viewport, cx).into_any_element())
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl Desktop {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let render_started = Instant::now();
        self.parts.begin_frame(window, cx);
        self.watch_project_commands();
        self.watch_changed_files(cx);
        self.capture_replay(window, cx);
        self.select_capture_view(window, cx);
        self.sync_expanded_agent(window, cx);
        self.sync_shell_focus(window, cx);
        self.sync_window_feedback(window, cx);
        self.sync_audio(cx);
        let palette = self.palette;
        let heads_ups = self.render_action_heads_ups(window, cx);
        let backdrop = self.panel_ui.preferences.backdrop;
        let carbon = palette.appearance == Appearance::Carbon;
        let show_grid = backdrop != crate::theme::backdrop::Backdrop::Plain
            && !carbon;
        let light_grid = backdrop.animated()
            && window.is_window_active()
            && self.window_visible
            && self.stress.is_none()
            && !self.lite_mode()
            && !cx.reduce_motion();
        let (dock_layout, sidebar_width, sidebar_preview, sidebar_handle) =
            self.sidebar_geometry(window, cx);
        let dock_layout = sidebar_preview.as_ref().map_or(dock_layout, |preview| preview.layout);
        self.gutter.reset(dock_layout == DockLayout::Top);
        let layout_width = if dock_layout == DockLayout::Sidebar {
            sidebar_preview.as_ref().map_or(sidebar_width, |preview| preview.width)
        } else {
            dock_layout.width()
        };
        if dock_layout == DockLayout::Sidebar {
            self.init_sidebar_search(window, cx);
            self.init_arrange_trigger(cx);
        }
        let viewport = window.viewport_size().width;
        let viewport_height = window.viewport_size().height;
        let content_width = viewport - layout_width;
        // From 1024px the title shares the chat column's axis, the window centre; the top dock keeps it on its own row
        // under the tabs until 1600px, centred there too (web .title).
        let center_title = viewport >= px(1600.) || (viewport >= px(1024.) && dock_layout != DockLayout::Top);
        let notice_top = self.connection_notice_top(viewport);
        let connection_notice = self.render_connection_notice(viewport, notice_top, cx);
        let toast_top = self.connection_notice_bottom(viewport).map_or(notice_top, |bottom| bottom + px(6.));
        let title_inset = match dock_layout {
            DockLayout::Top => self.top_dock_bounds.frame().map_or(px(0.), |frame| frame.right() + px(16.)),
            DockLayout::Rail => px(0.),
            DockLayout::Sidebar => layout_width + px(22.),
        };
        let title_max_width = (viewport * 0.36).min(px(560.));
        let card_width = {
            // Rail included: the width dragged on its edge, else the large sidebar's widest (dock/appearance.rs SIDEBAR_MAX).
            self.panel_ui.preferences.card_width.map_or_else(
                || (viewport * 0.4).clamp(px(240.), px(480.)),
                |width| px(f32::from(width)).min(viewport * 0.5),
            ) - crate::panels::RAIL_WIDTH
        };
        let side_width = card_width + crate::panels::RAIL_WIDTH;
        // While the edge is held only the card resizes; the column moves once on release, as on the web.
        let browser_width = (viewport * 0.24).clamp(px(320.), px(460.));
        let expanded = self.panel_ui.expanded && self.store.selected().is_some();
        // Up in every open session, empty ones too, so GitHub is reachable before the first message.
        let has_panel = self.store.selected().is_some();
        // A minimized Work card gives its room back to the column; a docked browser keeps it.
        let card_room = (has_panel && !self.panel_ui.hidden)
            || (self.browser_open() && !self.panel_ui.browser_full);
        let mut target = ColumnInsets::for_dock(dock_layout, layout_width, viewport, Some(side_width), browser_width);
        // Below a 360 px column the open Work card folds to its pill instead of crushing the composer.
        let cramped = viewport - target.left - target.right < px(MIN_COLUMN);
        if cramped || !card_room {
            target = ColumnInsets::for_dock(dock_layout, layout_width, viewport, None, browser_width);
        }
        let (insets, sidebar_progress, rail_opacity) =
            self.dock_layout_motion.update(
                dock_layout, target, [&self.top_dock_bounds, &self.side_dock_bounds], window,
                sidebar_preview.is_some() || cx.reduce_motion(),
            );
        let flight = self.dock_flight();
        let old_dock_frame = flight.and_then(|flight| Some((flight.old_frame()?, flight.old_radius())));
        // Into the sidebar it holds still while its parts fade in; back to the top it leaves only the old box.
        let to_top = flight.is_some_and(crate::dock::DockFlight::to_top);
        let sidebar_travel = sidebar_width + px(6.) - DockLayout::Rail.width();
        let sidebar_x = if let Some(preview) = &sidebar_preview {
            preview.x
        } else if flight.is_some() {
            px(6.)
        } else {
            px(6.) - sidebar_travel * (1. - sidebar_progress)
        };
        let sidebar_opacity = if let Some(preview) = &sidebar_preview {
            preview.opacity
        } else if to_top {
            0.
        } else if flight.is_some() {
            1.
        } else {
            ((sidebar_progress * f32::from(sidebar_travel) - 10.) / 37.).clamp(0., 1.)
        };
        let rail_opacity = sidebar_preview.as_ref().map_or(rail_opacity, |preview| preview.rail_opacity);
        let show_sidebar = dock_layout == DockLayout::Sidebar || sidebar_opacity > 0.;
        let side_title_x = if flight.is_some() || sidebar_preview.is_some() {
            px(0.)
        } else {
            let title_travel = sidebar_width - DockLayout::Rail.width() + px(GAP - 5.);
            title_travel * (sidebar_progress - f32::from(dock_layout == DockLayout::Sidebar))
        };
        let motion_marker = self.dock_layout_motion.transition.and_then(|(started, _, _, _)| {
            let file = self.dock_layout_motion.frame_log.clone()?;
            Some(gpui::canvas(|_, _, _| (), move |_, _, _, _| {
                use std::io::Write as _;
                let since_start = render_started.saturating_duration_since(started).as_secs_f64() * 1000.;
                let render_ms = render_started.elapsed().as_secs_f64() * 1000.;
                let _ = writeln!(file.borrow_mut(), "{since_start:.2}\t{render_ms:.2}\t{sidebar_x:?}\t{:?}", insets.composer_left);
            }).absolute().size(px(1.)))
        });
        let dock_width = (content_width
            - if content_width >= px(1024.) {
                browser_width + px(2. * GAP)
            } else if content_width >= px(900.) {
                px(200. + 2. * GAP)
            } else {
                px(112. + GAP)
            })
        .max(px(100.));
        let marker = stress::paint_marker(self);
        let browser_open = self.browser_open();
        let browser_full = self.panel_ui.browser_full && browser_open;
        let browser_docked =
            browser_open && !browser_full && content_width >= px(1024.) && !expanded;
        let (conversation_opacity, reveal) = self.switch_progress(window, cx);
        let wide = viewport >= px(1024.);
        if wide && self.panel_ui.work_sheet {
            self.panel_ui.work_sheet = false;
            self.panel_ui.hidden = self.store.current.as_ref().is_some_and(|id| {
                self.panel_ui.preferences.minimized_sessions.contains(id)
            });
            self.github_sync(cx);
        }
        let work_sheet = !wide && self.panel_ui.work_sheet && !expanded && !browser_full;
        let panel_fits = wide && !cramped && !expanded && (!browser_open || browser_docked);
        let show_panel = has_panel && !self.panel_ui.hidden && panel_fits;
        if !show_panel {
            self.panel_ui.card_drag = None;
        }
        let card_drag = self.panel_ui.card_drag;
        let live_side_width = card_drag.filter(|drag| drag.edge.resizes_width())
            .map_or(side_width, |drag| drag.width(viewport));
        let panel_transition = self
            .panel_ui
            .panel_hidden_changed
            .filter(|_| !cx.reduce_motion() && !self.lite_mode() && window.is_visible())
            .map(|started| started.elapsed().as_secs_f32() * 1000.);
        let elapsed = panel_transition.unwrap_or(f32::INFINITY);
        let restore_opacity = if let Some(restored) = self.work_restored.take()
            && show_panel && window.is_visible() && !cx.reduce_motion() && !self.lite_mode()
        {
            let progress = restored.elapsed().as_secs_f32() * 1000.
                / crate::theme::focus_overlay::WORK_RESTORE_FADE_MS;
            if progress < 1. {
                self.work_restored = Some(restored);
                window.request_animation_frame();
            }
            crate::dock::css_ease(progress.min(1.))
        } else {
            1.
        };
        let panel_enter = if show_panel {
            crate::dock::css_ease((elapsed / 200.).min(1.)) * restore_opacity
        } else {
            0.
        };
        let panel_travel = if show_panel {
            12. * (1. - crate::dock::css_out((elapsed / 240.).min(1.)))
        } else {
            0.
        };
        let pill_enter = crate::dock::css_ease(((elapsed - 60.) / 200.).clamp(0., 1.));
        let pill_progress = crate::dock::css_out(((elapsed - 60.) / 240.).clamp(0., 1.));
        let pill_travel = 8. * (1. - pill_progress);
        let pill_scale = 0.96 + 0.04 * pill_progress;
        let panel_leaving =
            has_panel && self.panel_ui.hidden && elapsed < 160. && panel_fits;
        if elapsed < 300. {
            window.request_animation_frame();
        }
        let conversation_width = (viewport - insets.left - insets.right).max(px(1.));
        let column_left = insets.left;
        let composer_width = (viewport - insets.composer_left - insets.composer_right)
            .max(px(1.));
        let composer_left = insets.composer_left;
        let mini_panel = (has_panel || self.call_active) && !show_panel && !expanded && !work_sheet;
        let pill_leaving = show_panel && elapsed < 160.;
        // Matches the pill's own placement below: `top(58)` and 40 px tall when the window is under 1024 px.
        self.work_pill_bottom = ((mini_panel || pill_leaving) && !browser_full && !wide && !browser_docked)
            .then(|| px(58. + 40.));
        // Focus mode floats over the panels, so they keep the resting composer's room and never move.
        let composer_height = self.composer_triggers.layout_height();
        let project_commands = (!expanded && !browser_full)
            .then(|| self.render_project_commands(window, composer_height, cx))
            .flatten();
        let mut work_bottom = composer_height + px(2. * GAP);
        if project_commands.is_some() && viewport >= px(720.) {
            work_bottom = work_bottom.max(px(GAP + crate::dock::runbar::PILL_CLEARANCE));
        }
        let work_room = (viewport_height - px(GAP) - work_bottom).max(px(0.));
        let split = ((work_room - px(GAP)) / 2.).max(px(0.));
        let (placement, work_limit) = if browser_docked {
            // Leave room for the browser controls and its page.
            let room = (work_room - px(GAP) - split.min(px(200.))).max(px(0.));
            (CardPlacement { top: px(GAP), height: split.min(px(520.)) }, px(GAP) + room)
        } else {
            let height = work_room.min(px(570.));
            (CardPlacement { top: px(GAP) + (work_room - height) / 2., height }, px(GAP) + work_room)
        };
        let placement = self.panel_ui.preferences.card_placement
            .unwrap_or(placement).clamp(work_limit);
        let CardPlacement { top: work_top, height: work_height } = card_drag
            .filter(|drag| drag.edge != CardEdge::Left)
            .map_or(placement, |drag| drag.placement(work_limit));
        let (browser_top, browser_bottom) = if browser_docked {
            let top = if show_panel || panel_leaving {
                work_top + work_height + px(GAP)
            } else {
                px(2. * GAP + 40.)
            };
            (top, work_bottom)
        } else {
            (px(52.), px(78.))
        };
        let mut timing = frame_timing(render_started, self.parts.mode());
        let first_mark = timing.as_mut().map(|(first, _)| std::mem::replace(first, gpui::Empty.into_any_element()));
        let root = Self::window_key_context(cx)
            .when(self.composer_focus_open(), |root| root.key_context("ComposerFocus"))
            .capture_action(cx.listener(|app, _: &Interrupt, window, cx| {
                if app.pair_draft_focused(window, cx)
                    || (!modal_open(window, cx) && !app.call_full_open(cx) && app.dismiss_folder_color(cx)) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, window, cx| {
                if modal_open(window, cx) || app.call_full_open(cx) {
                    return;
                }
                if app.composer_focus_open() {
                    let key = &event.keystroke;
                    let mods = key.modifiers;
                    if key.key == "escape" {
                        window.dispatch_action(Box::new(Interrupt), cx);
                    } else if !(mods.control && key.key == "tab"
                        || (mods.alt || mods.control)
                            && matches!(key.key.as_bytes(), [b'[' | b']' | b'`' | b'1'..=b'9']))
                    {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape"
                    && (app.close_arrange(window, cx) || app.dismiss_usage_on_escape(window, cx))
                {
                    cx.stop_propagation();
                    return;
                }
                if app.native_dock_shortcut(event, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape"
                    && app.dock_menu_focus.as_ref().is_some_and(|(kind, _)| app.dock_motion.menu_open(kind))
                {
                    app.close_chrome_menu(window, cx);
                    app.restore_dock_menu_trigger(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|app, _, window, cx| {
                app.restore_dock_menu_trigger(window, cx);
                app.restore_composer_trigger_after_press(window, cx);
            }))
            .on_action(cx.listener(|app, _: &DenyVisiblePermission, window, cx| {
                if modal_open(window, cx) || !app.deny_visible_permission(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &shortcuts::Dictate, window, cx| {
                if !modal_open(window, cx) {
                    app.dictation_shortcut(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &FindInConversation, window, cx| {
                if !modal_open(window, cx) {
                    app.open_conversation_find(window, cx);
                }
            }))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .on_drop(cx.listener(|app, image: &crate::conversation::images::ImageFileDrag, window, cx| {
                if !modal_open(window, cx) && app.can_write() {
                    image.attach(app, window, cx);
                }
            }))
            .on_drop(cx.listener(|app, paths: &gpui::ExternalPaths, window, cx| {
                if modal_open(window, cx) {
                    return;
                }
                if app.can_write() {
                    app.attach_paths(paths.paths().to_vec(), window, cx);
                    app.focus_composer(window, cx);
                } else if app.stress.is_none() {
                    app.store.notice = Some(
                        tr(if app.store.connected() {
                            "Open a session to attach files."
                        } else {
                            "Reconnect to attach files."
                        })
                        .into(),
                    );
                    cx.notify();
                }
            }))
            .bg(palette.bg)
            .font_family(self.panel_ui.preferences.app_font())
            .text_color(palette.ink)
            .children(first_mark)
            .when(carbon, |root| {
                root.child(self.parts.carbon.layer(backdrop))
            })
            .children(crate::theme::backdrop::sheen(palette))
            .when(show_grid, |root| root.child(self.parts.grid(palette, backdrop, light_grid, self.lite_mode(), cx)))
            .child(
                div()
                    .size_full()
                    .flex()
                    .min_h_0()
                    .when(dock_layout != DockLayout::Top, |row| {
                        row.child(div().flex_none().w(layout_width))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(GAP))
                                    .px(px(GAP))
                                    .pt(px(GAP))
                                    .when(dock_layout == DockLayout::Top, |header| {
                                        header.pt(px(GAP - 1.)).child(self.render_dock(dock_width, window, cx))
                                    })
                                    .when(dock_layout != DockLayout::Top, |header| {
                                        header
                                            .h(px(44.))
                                            .pt(px(6.))
                                            .when(dock_layout == DockLayout::Rail, |header| header.pl(px(5.)))
                                            .when(!center_title, |header| header.child(self.place_dock_control(
                                                false,
                                                crate::dock::DockItem::Title,
                                                div().relative().left(side_title_x).top(px(1.)).min_w_0()
                                                    .child(self.title_part(title_max_width, viewport, cx)),
                                            )))
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_none()
                                            .gap(px(4.))
                                            .when(dock_layout == DockLayout::Top, |actions| {
                                                actions.relative().top(px(-4.))
                                            })
                                            .ml_auto()
                                            .child(self.parts.place("header-actions", part::Fit::Measured, |app, _, cx| {
                                                app.render_header_actions(cx).into_any_element()
                                            }).unwrap_or_else(|| self.render_header_actions(cx).into_any_element())),
                                    ),
                            )
                            .children(self.render_tab_picker(cx))
                            .when(
                                !self.conversation_find_open() && dock_layout == DockLayout::Top,
                                |root| {
                                    let row = div().h(px(32.)).flex_none();
                                    if center_title {
                                        root.child(row)
                                    } else {
                                        root.child(self.place_dock_control(
                                            true,
                                            crate::dock::DockItem::Title,
                                            row.relative().top(px(2.))
                                                .when(viewport >= px(1024.), |row| row.flex().justify_center())
                                                .child(self.title_part(title_max_width, viewport, cx)),
                                        ))
                                    }
                                },
                            )
                            .when(
                                center_title && !self.conversation_find_open(),
                                |root| root.child(
                                    div()
                                        .absolute()
                                        .left(title_inset - layout_width)
                                        .right(title_inset)
                                        .top(px(6.))
                                        .flex()
                                        .justify_center()
                                        .child(self.place_dock_control(
                                            dock_layout == DockLayout::Top,
                                            crate::dock::DockItem::Title,
                                            div().flex_none().max_w_full().child(self.title_part(title_max_width, viewport, cx)),
                                        )),
                                ),
                            )
                            .when(self.stale, |root| {
                                root.child(
                    div()
                        .id("stale-client")
                        .role(Role::Alert)
                        .aria_label(tr("A newer version is available. Update and reopen tarcsweb."))
                        .mx(px(GAP))
                        .mb(px(6.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(palette.line)
                        .bg(palette.surface)
                        .text_color(palette.red)
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .child(tr("A newer version is available. Update and reopen tarcsweb.")),
                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_h_0()
                                    .on_scroll(cx.listener(|app, event: &gpui::ScrollEvent, window, cx| {
                                        if !app.composer_focus_open() && !app.over_chrome(event.position) {
                                            app.scroll_conversation_gutter(event, window, cx);
                                        }
                                    }))
                                    .child(
                                        div()
                                            .relative()
                                            .flex_none()
                                            .w(conversation_width + px(80.))
                                            .min_w_0()
                                            .min_h_0()
                                            .flex()
                                            .left(column_left - layout_width - px(16.))
                                            .font_family(self.panel_ui.preferences.message_font())
                                            .opacity(conversation_opacity)
                                            .child({
                                                let offset = (viewport - conversation_width - px(80.)) / 2. - column_left + px(16.);
                                                let narrow = window.viewport_size().width < px(720.);
                                                let fill = gpui::StyleRefinement::default().flex_1().min_w_0().min_h_0();
                                                self.parts.place("conversation", part::Fit::Fill(fill), move |app, _, cx| {
                                                    app.render_conversation(conversation_width, offset, narrow, cx).into_any_element()
                                                })
                                                .unwrap_or_else(|| self.render_conversation(conversation_width, offset, narrow, cx).into_any_element())
                                            })
                                            .child(self.parts.edge_fades(
                                                palette,
                                                show_grid.then_some(backdrop),
                                                self.conversation_scroll.edges.clone(),
                                            ))
                                            .children(reveal.map(|elapsed| {
                                                div()
                                                    .absolute()
                                                    .size_full()
                                                    .top_0()
                                                    .left_0()
                                                    .flex()
                                                    .children((0..3).map(move |column| {
                                                        let delay = column as f32 * 0.016;
                                                        let opacity = 1.
                                                            - ((elapsed - delay) / 0.08)
                                                                .clamp(0., 1.);
                                                        div()
                                                            .h_full()
                                                            .flex_1()
                                                            .bg(palette.bg.opacity(opacity))
                                                    }))
                                            })),
                                    ),
                            )
                            .child({
                                let wide = window.viewport_size().width >= px(720.);
                                let working = (wide && self.store.selected().is_some())
                                    .then(|| self.parts.working_slot());
                                let bottom_row_height = self.bottom_row_height.clone();
                                div()
                                    .flex_none()
                                    .w(composer_width)
                                    .relative()
                                    .left(composer_left - layout_width)
                                    .pb(px(GAP))
                                    .pt(px(3.))
                                    .font_family(self.panel_ui.preferences.message_font())
                                    .text_size(self.text_scale.size(TypeRole::Body))
                                    .child(gpui::canvas(
                                        move |bounds, window, _| {
                                            if bottom_row_height.replace(Some(bounds.size.height)) != Some(bounds.size.height) {
                                                window.request_animation_frame();
                                            }
                                        },
                                        |_, _, _, _| {},
                                    ).absolute().inset_0())
                                    .child(Gutter::measure(&self.gutter.bottom_row))
                                    .children(heads_ups)
                                    // Above the working line, as on the web, so the line keeps its gap to the composer.
                                    .children(self.render_pair_waiting(cx).map(|card| div().pb(px(6.)).child(card)))
                                    .children(self.render_prompt_suggestion(cx))
                                    .children(working)
                                    .child({
                                        // The editor can wrap during layout, including on a robot frame.
                                        let part = self.parts.place("composer", part::Fit::Live, move |app, window, cx| {
                                            app.render_composer(composer_width, window, cx).into_any_element()
                                        });
                                        part.unwrap_or_else(|| self.render_composer(composer_width, window, cx).into_any_element())
                                    })
                            })
                            .when(show_panel || panel_leaving, |root| {
                                let travel = if show_panel { panel_travel } else {
                                    12. * crate::dock::css_out((elapsed / 160.).min(1.))
                                };
                                let opacity = if show_panel { panel_enter } else {
                                    1. - crate::dock::css_ease((elapsed / 140.).min(1.))
                                };
                                let tuck = 0.03 * if show_panel {
                                    1. - crate::dock::css_out((elapsed / 240.).min(1.))
                                } else {
                                    crate::dock::css_out((elapsed / 160.).min(1.))
                                };
                                root.child(
                                    div()
                                        .absolute()
                                        .top(work_top + work_height * tuck * 0.5)
                                        .h(work_height * (1. - tuck))
                                        .right(px(GAP - travel))
                                        .opacity(opacity)
                                        .w(live_side_width * (1. - tuck))
                                        .child(Gutter::measure(&self.gutter.work_card))
                                        .child(self.render_panel(cx))
                                        .when(show_panel && work_height > px(0.), |card| {
                                            let mut handle = |edge| {
                                                self.render_card_edge(edge, viewport, live_side_width,
                                                    CardPlacement { top: work_top, height: work_height },
                                                    work_limit, true, cx)
                                            };
                                            card.child(handle(CardEdge::Top))
                                                .child(handle(CardEdge::Bottom))
                                                .child(handle(CardEdge::Left))
                                                .child(handle(CardEdge::TopLeft))
                                                .child(handle(CardEdge::BottomLeft))
                                        }),
                                )
                            })
                            .children(project_commands)
                            .when((mini_panel || pill_leaving) && !browser_full, |root| {
                                let (travel, opacity, scale) = if pill_leaving {
                                    let t = crate::dock::css_out(elapsed / 160.);
                                    (8. * t, 1. - crate::dock::css_ease((elapsed / 140.).min(1.)), 1. - 0.04 * t)
                                } else {
                                    (pill_travel, pill_enter, pill_scale)
                                };
                                root.child(
                                    div()
                                        .absolute()
                                        .right(px(GAP - travel))
                                        .opacity(opacity)
                                        .when(wide && !browser_docked, |mini| {
                                            mini.top(gpui::relative(0.5)).mt(px(-52.))
                                        })
                                        .when(!wide, |mini| mini.top(px(58.)))
                                        .when(browser_docked, |mini| mini.top(px(GAP)))
                                        .child(Gutter::measure(&self.gutter.work_pill))
                                        .child(self.render_work_pill(!wide || panel_fits, scale, pill_leaving, cx)),
                                )
                            })
                            .when(browser_open && !browser_full, |root| {
                                root.child(
                                    div()
                                        .absolute()
                                        .right(px(GAP))
                                        .min_h_0()
                                        .top(browser_top)
                                        .bottom(browser_bottom)
                                        .w(if browser_docked {
                                            browser_width
                                        } else {
                                            px(640.).min(content_width - px(2. * GAP))
                                        })
                                        .child(Gutter::measure(&self.gutter.browser))
                                        .children(self.render_browser()),
                                )
                            }),
                    ),
            )
            .children(old_dock_frame.map(|((bounds, opacity), radius)| {
                div().absolute().left(bounds.left()).top(bounds.top())
                    .w(bounds.size.width).h(bounds.size.height).rounded(px(radius))
                    .bg(palette.surface).opacity(opacity)
                    .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), palette.line).spread_radius(px(1.))])
            }))
            .when(rail_opacity > 0. || show_sidebar, |root| {
                root.when(rail_opacity > 0., |root| {
                    root.child(
                        div().absolute().top_0().bottom_0().left_0().opacity(rail_opacity)
                            .child(self.render_side_dock(DockLayout::Rail, DockLayout::Rail.width(), viewport_height, cx)),
                    )
                })
                .when(show_sidebar, |root| {
                    root.child(
                        div().absolute().top(px(6.)).bottom(px(GAP))
                            .left(sidebar_x)
                            .opacity(sidebar_opacity)
                            .child(self.render_side_dock(DockLayout::Sidebar, sidebar_width, viewport_height, cx)),
                    )
                })
            })
            .children(sidebar_handle)
            .children(motion_marker)
            .children(self.render_click_ripple())
            .children(self.render_chrome_menu(window, cx))
            .children(self.render_arrange(window, cx))
            .children(connection_notice)
            .child(self.render_toasts(toast_top, cx))
            .when(work_sheet, |root| {
                let height = (viewport_height - composer_height - px(3. * GAP)).clamp(px(0.), px(640.));
                root.child(div().id("work-sheet-scrim").absolute().inset_0().occlude()
                    .bg(self.chrome_scrim(0.22))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_side_panel_hidden(true, window, cx);
                        cx.notify();
                    })))
                    .child(div().id("work-sheet").absolute().top(px(GAP)).right(px(GAP))
                        .w((viewport - px(2. * GAP)).clamp(px(0.), px(480.))).h(height)
                        .occlude().child(self.render_panel(cx)))
            })
            .children(self.render_find(window.viewport_size().width < px(720.), cx))
            .children(self.render_settings_scrim(window, cx))
            .children(self.render_connect_gate(cx))
            .child(self.focus_layer.clone())
            .children(self.render_call_panel(window, cx))
            .children(marker)
            .child(self.parts.watch_input());
        root.children(timing.map(|(_, last)| last))
    }
}

type BoundsCell = std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>;

// Window chrome that keeps its own wheel; any other empty background scrolls the conversation, as on the web.
#[derive(Default)]
struct Gutter {
    top_dock: std::cell::Cell<bool>,
    work_card: BoundsCell,
    work_pill: BoundsCell,
    browser: BoundsCell,
    bottom_row: BoundsCell,
}

impl Gutter {
    fn reset(&self, top_dock: bool) {
        self.top_dock.set(top_dock);
        for cell in [&self.work_card, &self.work_pill, &self.browser, &self.bottom_row] {
            cell.set(None);
        }
    }

    fn measure(cell: &BoundsCell) -> impl IntoElement {
        let cell = cell.clone();
        gpui::canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, _, _, _| {}).absolute().inset_0()
    }
}

impl Desktop {
    fn over_chrome(&self, at: gpui::Point<Pixels>) -> bool {
        let dock = if self.gutter.top_dock.get() { &self.top_dock_bounds } else { &self.side_dock_bounds };
        self.dock_motion.has_open_menu()
            || dock.frame().is_some_and(|frame| frame.contains(&at))
            || [&self.gutter.work_card, &self.gutter.work_pill, &self.gutter.browser, &self.gutter.bottom_row]
                .iter()
                .any(|cell| cell.get().is_some_and(|bounds| bounds.contains(&at)))
    }
}

pub(crate) fn modal_open(window: &mut Window, cx: &mut gpui::App) -> bool {
    window.has_active_dialog(cx) || focus_open(cx)
}

/// Web `displayNotice`: the server keeps its own in English because clients match on them; the rest are this client's.
fn display_notice(notice: SharedString) -> SharedString {
    if let Some(error) = notice.strip_prefix("Delete failed: ") {
        return trf("Delete failed: {error}", &[("error", &error)]).into();
    }
    match notice.as_ref() {
        "Session reloaded" => tr("Session reloaded").into(),
        "Session is busy, try again when it finishes" => tr("Session is busy, try again when it finishes").into(),
        "Agents are still running, try again later" => tr("Agents are still running, try again later").into(),
        "Not connected" => tr("Not connected").into(),
        "Not in this session's folder" => tr("Not in this session's folder").into(),
        "The outbox is full. Retry or discard an outgoing message." => tr("The outbox is full. Retry or discard an outgoing message.").into(),
        _ => notice,
    }
}

/// `TARCSWEB_GPUI_FRAME_TIMING=file` logs, per frame, ms from render start to the end of layout, prepaint and paint.
fn frame_timing(started: Instant, mode: &'static str) -> Option<(gpui::AnyElement, gpui::AnyElement)> {
    static LOG: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    static MARKS: std::sync::Mutex<[f64; 2]> = std::sync::Mutex::new([0.; 2]);
    LOG.get_or_init(|| std::env::var_os("TARCSWEB_GPUI_FRAME_TIMING").and_then(|path| std::fs::File::create(path).ok()).map(std::sync::Mutex::new)).as_ref()?;
    let ms = move || started.elapsed().as_secs_f64() * 1000.;
    let first = gpui::canvas(move |_, _, _| MARKS.lock().unwrap()[0] = ms(), |_, _, _, _| {})
        .absolute().size(px(0.)).into_any_element();
    let last = gpui::canvas(move |_, _, _| MARKS.lock().unwrap()[1] = ms(), move |_, _, _, _| {
        use std::io::Write as _;
        let [layout, prepaint] = *MARKS.lock().unwrap();
        if let Some(Some(file)) = LOG.get() {
            let _ = writeln!(file.lock().unwrap(), "{mode} layout {layout:.3} prepaint {prepaint:.3} paint {:.3}", ms());
        }
    }).absolute().size(px(0.)).into_any_element();
    Some((first, last))
}
