use crate::i18n::tr;
use crate::{
    protocol::{
        AiHit, ChangeIndexFile, ClientMessage, CodexLoginState, CodexModel, CodexStatus,
        ConnectStatus, Effort, FindHit, Limits, LoginState, Mode, OpencodeStatus, Provider,
        SearchHit, ServerMessage, SessionUsage, SkillCatalog, SkillUse,
    },
    shell::Desktop,
};
use gpui::{
    App, AppContext, Context, Div, Focusable, InteractiveElement, IntoElement, KeyBinding,
    ParentElement, Role, StatefulInteractiveElement, Styled, WeakEntity, Window, actions, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
};

use super::{
    ChangedFile, Lru, PanelEvents, PanelId,
    agent::{AgentCache, AgentDetail},
    diff::{DiffAsk, DiffKey},
    diff::DiffBrowse,
    files_view::FileBrowse,
    settings::NativePreferences,
    skills::{SkillLocation, SkillSuggestion},
};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

const CAPTURE_SESSION: &str = "local-replay";

type ChangedFiles = std::rc::Rc<BTreeMap<String, ChangedFile>>;

actions!(
    panels,
    [
        ShowPalette,
        FindConversation,
        NewSession,
        CloseSession,
        ShowSettings
    ]
);

#[derive(Default)]
pub(crate) struct PanelState {
    pub hidden: bool,
    pub(crate) work_sheet: bool,
    pub(crate) panel_hidden_changed: Option<std::time::Instant>,
    pub expanded: bool,
    pub(crate) card_drag: Option<crate::dock::CardDrag>,
    pub agent: Option<(String, String)>,
    pub pinned: Vec<String>,
    pub preferences: NativePreferences,
    pub(super) settings_pane: std::cell::Cell<super::settings::Pane>,
    #[cfg(target_os = "linux")]
    pub(super) rebuild: super::settings::rebuild::Rebuild,
    pub(crate) runbar: crate::dock::runbar::RunBar,
    pub(super) task_groups: std::collections::HashMap<(String, String), bool>,
    pub(super) task_scroll: gpui::ScrollHandle,
    pub(super) task_step_seen: std::rc::Rc<RefCell<Option<(String, String, usize)>>>,
    pub(crate) agent_search: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub(super) agent_cleared:
        std::collections::HashMap<String, std::collections::HashMap<String, f64>>,
    pub(super) process_cleared:
        std::collections::HashMap<String, std::collections::HashMap<String, f64>>,
    // Owner groups folded in Processes, by (session, owner key).
    pub(super) process_folded: std::collections::HashSet<(String, String)>,
    pub(super) agent_stop_armed: Option<String>,
    pub(super) agent_hovered: Option<(String, String)>,
    // Stops sent from here, by "session|agent", for "Stopping…" and "Did not stop".
    pub(super) agent_stops: std::collections::HashMap<String, std::time::Instant>,
    // The one live poller of the open agent detail: session, agent and its generation.
    pub(super) agent_poll: Option<(String, String, u64)>,
    pub(super) agent_poll_gen: u64,
    // Focus for each full-screen timeline row, so arrow keys move focus with the pick.
    pub(super) agent_row_focus: RefCell<std::collections::HashMap<String, gpui::FocusHandle>>,
    click_ripple: Option<(gpui::Point<gpui::Pixels>, usize)>,
    pub connect: Option<ConnectStatus>,
    pub codex: Option<CodexStatus>,
    pub opencode: Option<OpencodeStatus>,
    pub(super) checking_claude: bool,
    pub(super) checking_codex: bool,
    pub login: Option<LoginState>,
    // Main first; None with a server that has no accounts.
    pub accounts: Option<Vec<crate::protocol::ClaudeAccountView>>,
    pub account_logins: std::collections::HashMap<String, LoginState>,
    // The account the composer's chip asked Settings to show.
    pub account_wanted: Option<String>,
    pub codex_login: Option<CodexLoginState>,
    pub codex_models: Vec<CodexModel>,
    pub(super) codex_agent_fast: Option<(bool, bool)>,
    pub(super) claude_models: Vec<crate::protocol::ClaudeModel>,
    pub(super) opencode_models: Vec<crate::protocol::OpencodeModel>,
    pub call_voices: Vec<String>,
    // Plan limits by Claude account id; read through Desktop::current_limits.
    pub limits: BTreeMap<String, Limits>,
    pub usage: Option<(String, SessionUsage)>,
    pub(super) search: Option<SearchResults>,
    pub(super) ai_search: Option<AiSearch>,
    pub found: Option<(String, String, Vec<FindHit>, Option<String>)>,
    pub(crate) found_folders: Option<(String, Vec<crate::protocol::Dir>)>,
    pub history_target: Option<String>,
    pub settings_request: Option<String>,
    pub settings_result: Option<String>,
    pub(super) link_relay_input: Option<gpui::Entity<InputState>>,
    pub(super) file_browse: Option<FileBrowse>,
    pub(super) diff: Option<DiffBrowse>,
    pub(super) work_diff: Option<DiffBrowse>,
    pub(super) work_diff_view: Option<gpui::Entity<super::diff::DiffView>>,
    pub(super) work_file_pick: Option<(String, String)>,
    pub(super) work_files_session: Option<String>,
    pub(super) work_files_dirty: bool,
    pub(super) work_file_focus: RefCell<std::collections::HashMap<String, gpui::FocusHandle>>,
    pub(super) work_file_scroll: gpui::ScrollHandle,
    pub(super) browser: Option<gpui::Entity<super::browser::BrowserView>>,
    pub(super) browser_captures: std::rc::Rc<RefCell<super::browser::CaptureTray>>,
    pub(crate) browser_full: bool,
    header_browser_address: Option<gpui::Entity<InputState>>,
    header_browser_running: bool,
    header_search_focus: Option<gpui::FocusHandle>,
    pub(super) overlay_input_scheduled: bool,
    pub(super) capture_switcher_index: std::cell::Cell<Option<usize>>,
    pub(super) diff_unified: bool,
    pub(super) skill_location: SkillLocation,
    pub(super) skills_catalog: Option<Arc<SkillCatalog>>,
    pub(super) skill_usage: Vec<SkillUse>,
    pub(super) skill_suggestion: Option<SkillSuggestion>,
    pub(super) skills_organize_progress: Option<(f64, f64)>,
    pub(super) skills_organize_result: Option<Result<SkillsOrganizeReport, String>>,
    pub(super) agent_detail: Option<AgentDetail>,
    pub(super) agent_pane: Option<gpui::Entity<super::agent::AgentView>>,
    pub(super) process_log: Option<super::processes::ProcessLog>,
    pub(super) work_process_pick: Option<(String, String)>,
    pub(super) process_rows_focus: RefCell<std::collections::HashMap<String, gpui::FocusHandle>>,
    pub(super) process_rows_scroll: gpui::ScrollHandle,
    pub(super) events: RefCell<PanelEvents>,
    pub(super) files_request: Option<(String, i64, String)>,
    pub(super) files_net: Vec<ChangeIndexFile>,
    pub(super) files_ready: bool,
    pub(super) files_debounce: Option<gpui::Task<()>>,
    // Each session's last server list and the revision it answered.
    pub(super) files_net_cache: Lru<String, (i64, Vec<ChangeIndexFile>), 16>,
    // Bumped whenever files_net, files_ready or files_request change; part of the changed-files memo key.
    pub(super) files_gen: u64,
    pub(super) changed_memo: RefCell<Option<(u64, ChangedFiles)>>,
    pub(super) agent_cache: Lru<(String, String), AgentCache, 16>,
    pub(super) diff_cache: Lru<DiffKey, Arc<crate::protocol::FileDiff>, 48>,
    // In-flight changes-loads per file: the card revision asked, how many are out, and whether they disagreed.
    // Replies carry no request id, so only a lone request at one revision is cached.
    pub(super) diff_asked: std::collections::HashMap<(String, String, String), DiffAsk>,
    pub(super) plugin_focus: RefCell<super::plugin::PluginFocus>,
    pub(super) integrations: super::integrations::Integrations,
    pub(crate) metrics: super::metrics::MetricsState,
    capture_view: Option<String>,
    // The server's answer to `quit-check`; None while it is pending.
    pub(crate) quit_work: Option<crate::protocol::QuitWork>,
    pub(crate) quit_owned_fixture: bool,
}

pub(super) struct SkillsOrganizeReport {
    pub(super) found: f64,
    pub(super) checked: f64,
    pub(super) sorted: Option<f64>,
}

pub(super) struct SearchResults {
    pub query: String,
    pub cwd: Option<String>,
    pub hits: Vec<SearchHit>,
    pub indexing: bool,
}

pub(super) struct AiSearch {
    pub owner: gpui::EntityId,
    pub query: String,
    pub cwd: Option<String>,
    pub result: Option<Result<Vec<AiHit>, String>>,
}

impl PanelState {
    pub(crate) fn search_disconnected(&mut self) {
        // Unanswered loads never answer, and a restarted server may reuse revisions for other content.
        self.diff_asked.clear();
        self.diff_cache.clear();
        self.agent_cache.clear();
        self.files_net_cache.clear();
        self.search = None;
        if let Some(ai) = &mut self.ai_search
            && ai.result.is_none()
        {
            ai.result = Some(Err(tr("Not connected").to_owned()));
        }
    }

    pub fn load() -> Self {
        let preferences = NativePreferences::load();
        Self {
            pinned: preferences.pinned.clone(),
            diff_unified: preferences.diff_unified,
            preferences,
            capture_view: std::env::var("TARCSWEB_GPUI_OPEN")
                .or_else(|_| std::env::var("SHOT_VIEW"))
                .ok(),
            ..Self::default()
        }
    }

    pub fn observe(&mut self, message: &ServerMessage, current: Option<&str>) {
        self.integrations.observe(message);
        self.metrics.observe(message);
        self.runbar.observe(message);
        if let Some(browse) = &mut self.file_browse {
            browse.observe(message);
        }
        if let Some(diff) = &mut self.diff {
            diff.observe(message);
        }
        if let Some(diff) = &mut self.work_diff {
            diff.observe(message);
        }
        if let Some(log) = &mut self.process_log {
            log.observe(message);
        }
        match message {
            ServerMessage::Panel { session_id, .. } if Some(session_id.as_str()) == current => {
                self.work_files_dirty = true;
            }
            ServerMessage::Events { session_id, replace: None, .. } | ServerMessage::History { session_id, .. }
                if Some(session_id.as_str()) == current =>
            {
                self.work_files_dirty = true;
            }
            ServerMessage::Found { query, dirs } => {
                self.found_folders = Some((query.clone(), dirs.clone()));
            }
            ServerMessage::Skills { catalog, used } => {
                self.skills_catalog = Some(Arc::new(catalog.clone()));
                self.skill_usage.clone_from(used);
            }
            ServerMessage::SkillsOrganizeProgress { done, total } => {
                self.skills_organize_progress = Some((*done, *total));
                self.skills_organize_result = None;
            }
            ServerMessage::SkillsOrganized { found, checked, sorted, error } => {
                self.skills_organize_progress = None;
                self.skills_organize_result = Some(match error {
                    Some(error) => Err(error.clone()),
                    None => Ok(SkillsOrganizeReport { found: *found, checked: *checked, sorted: *sorted }),
                });
            }
            ServerMessage::SkillsSuggestStep { session_id, step } => {
                if let Some(suggestion) = self
                    .skill_suggestion
                    .as_mut()
                    .filter(|suggestion| suggestion.session == *session_id)
                {
                    suggestion.step = *step as usize;
                }
            }
            ServerMessage::SkillsSuggested {
                session_id,
                picks,
                error,
            } => {
                if let Some(suggestion) = self
                    .skill_suggestion
                    .as_mut()
                    .filter(|suggestion| suggestion.session == *session_id)
                {
                    suggestion.result = Some(match error {
                        Some(error) => Err(error.clone()),
                        None => Ok(picks.clone()),
                    });
                }
            }
            ServerMessage::Events {
                session_id,
                replace: Some(_),
                ..
            } if Some(session_id.as_str()) == current => {
                *self.events.get_mut() = PanelEvents::default();
                self.files_request = None;
                self.files_ready = false;
                self.files_debounce = None;
                self.files_gen += 1;
                self.work_files_dirty = true;
            }
            ServerMessage::ChangesIndexed {
                session_id,
                req,
                files,
            } if self
                .files_request
                .as_ref()
                .is_some_and(|(owner, _, token)| owner == session_id && token == req) =>
            {
                let revision = self.files_request.as_ref().map_or(0, |(_, revision, _)| *revision);
                self.files_net_cache.put(session_id.clone(), (revision, files.clone()));
                self.files_net.clone_from(files);
                self.files_ready = true;
                self.files_gen += 1;
                self.work_files_dirty = true;
            }
            ServerMessage::ChangesDetail { session_id, id, path, diff } => {
                let key = (session_id.clone(), id.clone(), path.clone());
                let ask = self.diff_asked.get_mut(&key).map(|ask| {
                    ask.out = ask.out.saturating_sub(1);
                    DiffAsk { revision: ask.revision, out: ask.out, mixed: ask.mixed }
                });
                if let Some(ask) = ask.as_ref().filter(|ask| ask.out == 0) {
                    self.diff_asked.remove(&key);
                    // Only a lone load at one revision is known to hold that revision's patch.
                    if !ask.mixed && let Some(diff) = diff {
                        self.diff_cache.put((key.0.clone(), key.1.clone(), key.2.clone(), ask.revision), Arc::new(diff.clone()));
                    }
                }
                for view in [&mut self.diff, &mut self.work_diff].into_iter().flatten() {
                    view.answer(&key, diff, ask.as_ref());
                }
            }
            ServerMessage::ConnectStatus { status } => {
                self.connect = Some(status.clone());
                self.checking_claude = false;
            }
            ServerMessage::CodexStatus { status } => {
                self.codex = Some(status.clone());
                self.checking_codex = false;
            }
            ServerMessage::OpencodeStatus { status } => self.opencode = Some(status.clone()),
            ServerMessage::Login { login } => self.login = Some(login.clone()),
            ServerMessage::ClaudeAccounts { accounts } => self.accounts = Some(accounts.clone()),
            ServerMessage::ClaudeAccountLogin { account_id, login } => {
                self.account_logins.insert(account_id.clone(), login.clone());
            }
            ServerMessage::CodexLogin { login } => self.codex_login = Some(login.clone()),
            ServerMessage::CodexModels { models, .. } => self.codex_models.clone_from(models),
            ServerMessage::CodexAgentFast { session_id: None, installed, available } => {
                self.codex_agent_fast = Some((*installed, *available));
            }
            ServerMessage::ClaudeModels { models, .. } => self.claude_models.clone_from(models),
            ServerMessage::OpencodeModels { models, .. } => self.opencode_models.clone_from(models),
            ServerMessage::CallVoices { voices } => self.call_voices.clone_from(voices),
            ServerMessage::Limits { limits, account_id } => {
                self.limits.insert(account_id.clone().unwrap_or_else(|| "main".to_owned()), limits.clone());
            }
            ServerMessage::Map { session_id, usage, .. } if Some(session_id.as_str()) == current => {
                self.usage = Some((session_id.clone(), usage.clone()));
            }
            ServerMessage::SearchFound {
                query,
                hits,
                cwd,
                indexing,
            } => {
                self.search = Some(SearchResults {
                    query: query.clone(),
                    cwd: cwd.clone(),
                    hits: hits.clone(),
                    indexing: *indexing,
                });
            }
            ServerMessage::SearchAiFound {
                query,
                cwd,
                hits,
                error,
            } => {
                if let Some(search) = self.ai_search.as_mut()
                    && search.result.is_none()
                    && search.query == *query
                    && search.cwd == *cwd
                {
                    search.result = Some(match error {
                        Some(error) => Err(error.clone()),
                        None => Ok(hits.clone()),
                    });
                }
            }
            ServerMessage::HistoryFound {
                session_id,
                query,
                hits,
                error,
                ..
            } if Some(session_id.as_str()) == current => {
                self.found = Some((
                    session_id.clone(),
                    query.clone(),
                    hits.clone(),
                    error.clone(),
                ));
            }
            ServerMessage::Settings {
                reply: Some(reply), ..
            } if self.settings_request.as_ref() == Some(&reply.id) => {
                self.settings_request = None;
                self.settings_result =
                    Some(reply.error.clone().unwrap_or_else(|| tr("Saved").to_owned()));
            }
            ServerMessage::EngineSwitchResult { id, error, later }
                if self.settings_request.as_ref() == Some(id) =>
            {
                self.settings_request = None;
                self.settings_result = Some(match (error, later) {
                    (Some(error), _) => error.clone(),
                    (None, Some(true)) => {
                        tr("Saved. It opens the next time you start the desktop app.").to_owned()
                    }
                    (None, _) => tr("Opened").to_owned(),
                });
            }
            ServerMessage::AgentDetail {
                session_id,
                id,
                detail,
            } => {
                if let Some(view) = &mut self.agent_detail
                    && &view.session == session_id
                    && &view.id == id
                {
                    view.text = Some(detail.clone());
                    view.text_arrived();
                    if let Some(entry) = view.cache_entry() {
                        self.agent_cache.put((session_id.clone(), id.clone()), entry);
                    }
                }
            }
            ServerMessage::AgentActivity { session_id, subs } => {
                if let Some(view) = &mut self.agent_detail {
                    view.observe_activity(session_id, subs);
                }
            }
            ServerMessage::QuitCheck { work } => self.quit_work = Some(work.clone()),
            _ => {}
        }
    }

    pub(crate) fn stop_account_checks(&mut self) {
        self.checking_claude = false;
        self.checking_codex = false;
    }
}

pub(super) fn menu_request(
    label: impl Into<gpui::SharedString>,
    enabled: bool,
    message: ClientMessage,
    desktop: WeakEntity<Desktop>,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .disabled(!enabled)
        .on_click(move |_, _, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if app.stress.is_none() {
                    app.request(message.clone());
                    cx.notify();
                }
            });
        })
}

impl Desktop {
    // While Find is open the web trigger keeps it open and refocuses its field.
    fn header_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_ui.header_search_focus.get_or_insert_with(|| cx.focus_handle()).focus(window, cx);
        if self.store.selected().is_some() {
            self.open_conversation_find(window, cx);
        } else {
            self.open_palette(false, window, cx);
        }
    }

    fn header_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kind = crate::dock::ChromeMenu::Browser;
        if self.dock_motion.menu_open(&kind) {
            self.close_chrome_menu(window, cx);
            return;
        }
        let Some(anchor) = self.dock_motion.browser_menu_anchor() else {
            return;
        };
        let address = self
            .panel_ui
            .header_browser_address
            .get_or_insert_with(|| {
                let address = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(tr("localhost:3000, or any address"))
                });
                cx.subscribe_in(&address, window, |app, input, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        app.open_browser_address(input.read(cx).value().as_str(), window, cx);
                    }
                })
                .detach();
                address
            })
            .clone();
        self.toggle_chrome_menu(kind, anchor, window, cx);
        if !self.dock_motion.menu_open(&crate::dock::ChromeMenu::Browser) {
            return;
        }
        self.header_browser_status(cx);
        let desktop = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if app.dock_motion.menu_open(&crate::dock::ChromeMenu::Browser) {
                    address.update(cx, |address, cx| {
                        address.focus(window, cx);
                        address.select_all(window, cx);
                    });
                }
            });
        });
    }

    fn header_browser_status(&mut self, cx: &mut Context<Self>) {
        use crate::{protocol::{BrowserServerMessage, BrowserStatus}, state::ConnectionState};
        use std::{net::{Ipv4Addr, SocketAddr, TcpStream}, time::Duration};
        use tungstenite::client::IntoClientRequest as _;

        self.panel_ui.header_browser_running = false;
        if std::env::var("TARCSWEB_GPUI_OPEN").as_deref() == Ok("header:globe:running")
            && self.store.selected().is_some_and(|session| {
                session.cwd.ends_with("/gpui-scratch")
                    && std::env::var("TARCSWEB_GPUI_SESSION").as_deref() == Ok(session.id.as_str())
            })
        {
            self.panel_ui.header_browser_running = true;
            return;
        }
        let ConnectionState::Connected { port, web_port, .. } = self.store.connection else {
            return;
        };
        let Some(key) = self.store.browser_key.clone().filter(|key| {
            !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        }) else {
            return;
        };
        let status = cx.background_executor().spawn(async move {
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            let timeout = Duration::from_millis(500);
            let stream = TcpStream::connect_timeout(&address, timeout).ok()?;
            stream.set_read_timeout(Some(timeout)).ok()?;
            stream.set_write_timeout(Some(timeout)).ok()?;
            let mut request = format!("ws://127.0.0.1:{port}/ws/browser?watch=1&key={key}")
                .into_client_request().ok()?;
            request.headers_mut().insert("Origin", format!("http://127.0.0.1:{web_port}").parse().ok()?);
            let mut socket = tungstenite::client(request, stream).ok()?.0;
            let running = (0..4).find_map(|_| {
                let message = socket.read().ok()?;
                let BrowserServerMessage::Run { status, .. } =
                    serde_json::from_str(message.to_text().ok()?).ok()? else { return None };
                Some(matches!(status, BrowserStatus::Live | BrowserStatus::Starting))
            });
            let _ = socket.close(None);
            running
        });
        cx.spawn(async move |desktop, cx| {
            let running = status.await.unwrap_or(false);
            let _ = desktop.update(cx, |app, cx| {
                if app.dock_motion.menu_open(&crate::dock::ChromeMenu::Browser) {
                    app.panel_ui.header_browser_running = running;
                    cx.notify();
                }
            });
        }).detach();
    }

    fn open_browser_address(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = super::browser::address_url(input) else {
            return;
        };
        if self.can_write() && self.request(ClientMessage::OpenUrl { url }) {
            self.close_chrome_menu(window, cx);
        }
    }

    pub(crate) fn render_header_browser_menu(&self, cx: &Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(4.))
            .children(
                self.panel_ui
                    .header_browser_address
                    .as_ref()
                    .map(|address| {
                        let input = address.clone();
                        div()
                            .flex()
                            .gap(px(6.))
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(address).size(px(34.)).w_full().bg(p.soft).aria_label(tr("Address"))),
                            )
                            .child(
                                Button::new("open-chrome-address").cursor_pointer()
                                    .primary()
                                    .h(px(34.))
                                    .px(px(14.))
                                    .bg(p.fill)
                                    .text_color(p.on_fill)
                                    .label(tr("Open"))
                                    .disabled(!self.can_write())
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.open_browser_address(
                                            input.read(cx).value().as_str(),
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                    }),
            )
            .child(
                div()
                    .text_color(p.faint)
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .child(tr("Opens a tab in your Chrome.")),
            )
            // Always offered: opening the panel starts the agents' browser when it is stopped.
            .child(
                Button::new("show-agent-browser").cursor_pointer()
                    .ghost()
                    .small()
                    .w_full()
                    .justify_start()
                    .label(if self.panel_ui.header_browser_running {
                        tr("Show the agents’ Browser panel")
                    } else {
                        tr("Open the agents’ browser")
                    })
                    .disabled(!self.store.connected() || self.store.browser_key.is_none())
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.close_chrome_menu(window, cx);
                        app.open_browser_panel(false, window, cx);
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn set_side_panel_hidden(
        &mut self,
        hidden: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if window.viewport_size().width < px(1024.) {
            self.panel_ui.work_sheet = !hidden;
        }
        if self.panel_ui.hidden != hidden {
            self.panel_ui.hidden = hidden;
            self.panel_ui.panel_hidden_changed = Some(std::time::Instant::now());
            self.github_sync(cx);
        }
        let focus = if hidden {
            self.panel_toggle_focus.clone()
        } else {
            self.panel_tab_focus(self.panel).clone()
        };
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        if window.viewport_size().width < px(1024.) || self.stress.is_some() || self.offline_replay {
            return;
        }
        if let Some(id) = &self.store.current {
            let minimized = &mut self.panel_ui.preferences.minimized_sessions;
            minimized.retain(|session| session != id);
            if hidden {
                minimized.insert(0, id.clone());
                minimized.truncate(200);
            }
            self.save_native_preferences();
        }
    }

    pub(crate) fn select_capture_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offline_view = match self.panel_ui.capture_view.as_deref() {
            Some("settings:general") => Self::offline_settings_capture(),
            Some("confirm:pair-close") => std::env::var("WAYLAND_DISPLAY").as_deref() == Ok("tarcsweb-shot")
                && std::env::var("TARCSWEB_WS_URL").as_deref() == Ok("ws://127.0.0.1:1/ws"),
            _ => false,
        };
        if self.store.selected().is_none() && !offline_view {
            return;
        }
        let Some(view) = self.panel_ui.capture_view.as_deref() else {
            self.capture_hover(window, cx);
            return;
        };
        let waiting = view.split(',').map(str::trim).any(|view| match view {
            view if view.starts_with("panel:diff") => {
                self.panel_ui.events.get_mut().changes.is_empty()
            }
            "panel:file-tree" | "panel:skills" | "panel:browser" | "panel:browser:full" => {
                !self.store.connected()
            }
            view if view.starts_with("panel:file:") => !self.store.connected(),
            "dock:folders:bottom" | "dock:clock" => self.store.home.is_empty(),
            "dock:sidebar:recent" => self.store.past.is_empty(),
            _ => false,
        });
        if waiting {
            return;
        }
        let Some(view) = self.panel_ui.capture_view.take() else {
            return;
        };
        if let Some(open) = match view.as_str() {
            "dock:folders:exit" => Some("dock:folders"),
            "dock:tab-menu:exit" => Some("dock:tab-menu"),
            "header:globe:exit" => Some("header:globe"),
            _ => None,
        } {
            self.apply_capture_view(open, window, cx);
            self.capture_action(window, cx, Self::close_chrome_menu);
            return;
        }
        if matches!(view.as_str(), "settings:pane-switch" | "settings:switch-toggle") {
            self.panel_ui.settings_pane.set(super::settings::Pane::Appearance);
            let desktop = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = desktop.update(cx, |app, cx| app.open_settings(window, cx));
            });
            return;
        }
        if view.split(',').any(|part| part.trim() == "dock:sidebar:collapse") {
            self.apply_capture_view("dock:sidebar", window, cx);
        } else if view.split(',').any(|part| part.trim() == "dock:rail:expand") {
            self.apply_capture_view("dock:rail", window, cx);
        }
        self.capture_action(window, cx, move |app, window, cx| {
            for part in view.split(',').map(str::trim).filter(|part| !part.is_empty()) {
                match part {
                    "dock:sidebar:collapse" => app.apply_capture_view("dock:rail", window, cx),
                    "dock:rail:expand" => app.apply_capture_view("dock:sidebar", window, cx),
                    part => app.apply_capture_view(part, window, cx),
                }
            }
            app.capture_hover(window, cx);
            cx.notify();
        });
    }

    fn apply_capture_view(&mut self, view: &str, window: &mut Window, cx: &mut Context<Self>) {
        match view {
            "tasks" | "panel:tasks" => self.panel = PanelId::Tasks,
            "agents" | "panel:agents" => self.panel = PanelId::Agents,
            "processes" | "panel:processes" => self.panel = PanelId::Processes,
            view if view.starts_with("panel:agents:") => self.capture_agents_hook(view, window, cx),
            "files" | "panel:files" => self.panel = PanelId::Files,
            "pair" | "panel:pair" => self.panel = PanelId::Pair,
            "assets" | "panel:assets" => self.panel = PanelId::Assets,
            "github" | "panel:github" => {
                self.panel = PanelId::Github;
                self.github_sync(cx);
            }
            // metrics[:incidents|:weeks][:expanded]
            view if view.starts_with("metrics") => {
                self.panel = PanelId::Metrics;
                self.panel_ui.hidden = false;
                self.panel_ui.expanded = view.ends_with(":expanded");
                self.panel_ui.metrics.show(if view.contains(":incidents") {
                    super::metrics::View::Incidents
                } else if view.contains(":weeks") {
                    super::metrics::View::Weeks
                } else {
                    super::metrics::View::Timeline
                });
                self.load_metrics();
            }
            "panel:expanded" | "panel:tasks:expanded" => {
                if view == "panel:tasks:expanded" {
                    self.panel = PanelId::Tasks;
                }
                self.panel_ui.hidden = false;
                self.panel_ui.expanded = true;
            }
            "panel:minimized" => {
                self.panel_ui.hidden = true;
                self.panel_ui.work_sheet = false;
                self.panel_ui.panel_hidden_changed = Some(std::time::Instant::now());
                self.panel_ui.expanded = false;
            }
            "toast" => self.capture_debug_toast(),
            "project-commands" => self.open_project_commands(window, cx),
            "composer:model" | "composer:mode" | "composer:plus" => {
                self.capture_composer_overlay(view, window, cx);
            }
            "confirm:quit" => self.confirm_quit(window, cx),
            // The dialog a paired target's close opens; both actions do nothing here.
            "confirm:pair-close" => crate::theme::dialog::confirm_or(window, cx, self.palette, tr("Close this paired session?"), None,
                tr("Keep pairing"), |_, _| {}, tr("Unpair"), |_, _| {}),
            // Dialog captures for the current session; each closes on Escape without acting.
            "dialog:rename" | "dialog:handoff" => {
                let id = self.store.current.clone().unwrap_or_default();
                let view = view.to_owned();
                let desktop = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| match view.as_str() {
                        "dialog:rename" => app.rename_session(id, window, cx),
                        _ => app.take_to_session(id, window, cx),
                    });
                });
            }
            // Shows the owned-server copy without starting a server.
            "confirm:quit:owned" => {
                self.panel_ui.quit_owned_fixture = true;
                self.confirm_quit(window, cx);
            }
            "heads-up" => self.capture_heads_up_stack(window, cx),
            "heads-up:plugin" | "heads-up:plugin-long" | "heads-up:plugin-long-xl" => {
                if view.ends_with("xl") {
                    self.text_scale = crate::theme::TextScale::ExtraLarge;
                }
                self.capture_plugin_heads_up(view.contains("long"), cx);
            }
            "dock:rail" => self.panel_ui.preferences.dock_layout = crate::dock::DockLayout::Rail,
            "dock:sidebar" | "dock:sidebar:recent" => {
                self.panel_ui.preferences.dock_layout = crate::dock::DockLayout::Sidebar;
                if view == "dock:sidebar:recent" {
                    cx.spawn_in(window, async move |desktop, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                        let _ = desktop.update_in(cx, |app, _, cx| {
                            let scroll = &app.sidebar_scroll;
                            scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y));
                            cx.notify();
                        });
                    }).detach();
                }
            }
            "dock:folders" => {
                self.capture_chrome_menu(crate::dock::ChromeMenu::Folders, window, cx)
            }
            "dock:folders:bottom" => {
                self.capture_chrome_menu(crate::dock::ChromeMenu::Folders, window, cx);
                let desktop = cx.weak_entity();
                window.defer(cx, move |_, cx| {
                    let _ = desktop.update(cx, |app, cx| app.scroll_chrome_menu_to_end(cx));
                });
            }
            "dock:clock" => {
                if let Some(id) = self.recent_clock_session()
                    .filter(|session| session.cwd.ends_with("/gpui-scratch"))
                    .map(|session| session.id.clone())
                {
                    self.open_session(id, window, cx);
                }
            }
            "dock:all" => self.open_all_sessions(window, cx),
            "header:search" => self.header_search(window, cx),
            "header:globe" | "header:globe:running" => self.header_browser(window, cx),
            // Opens the link popover on the current session without starting an invite.
            "title:link" | "title:link:join" => {
                let join = view == "title:link:join";
                let desktop = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| app.capture_link_popover(join, window, cx));
                });
            }
            "dock:tab-menu" => {
                if let Some(id) = self.store.current.clone() {
                    self.capture_chrome_menu(crate::dock::ChromeMenu::Tab(id), window, cx);
                }
            }
            "dock:tab-hover" => {
                self.dock_motion.hover_dock(true, cx);
                if let Some(id) = self.store.current.as_deref() {
                    self.dock_motion.hover_tab(id, true, cx);
                }
            }
            "subsession" | "dock:sidebar:subsession" => {
                if view == "dock:sidebar:subsession" {
                    self.panel_ui.preferences.dock_layout = crate::dock::DockLayout::Sidebar;
                }
                let id = self.store.current.clone().unwrap_or_default();
                let desktop = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| app.open_subsession(id, window, cx));
                });
            }
            view if view.starts_with("palette:search:") => {
                let query = view["palette:search:".len()..].to_owned();
                let desktop = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ =
                        desktop.update(cx, |app, cx| app.show_session_switcher(query, window, cx));
                });
            }
            view if view.starts_with("panel:diff")
                || view == "panel:file-tree"
                || view == "panel:skills"
                || view.starts_with("panel:browser")
                || view.starts_with("panel:file:") =>
            {
                let view = view.to_owned();
                let desktop = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| match view.as_str() {
                        "panel:diff" => app.open_latest_diff(None, window, cx),
                        "panel:file-tree" => app.open_file_tree(window, cx),
                        "panel:skills" => app.open_skills_library(window, cx),
                        "panel:browser" => app.open_browser_panel(true, window, cx),
                        "panel:browser:full" => {
                            app.open_browser_panel(true, window, cx);
                            app.open_browser_focus(window, cx);
                        }
                        view if view.starts_with("panel:diff:") => {
                            app.open_latest_diff(Some(&view["panel:diff:".len()..]), window, cx)
                        }
                        _ => {
                            app.open_file_view(&view["panel:file:".len()..], None, window, cx);
                        }
                    });
                });
            }
            view if view.starts_with("settings")
                || matches!(view, "palette" | "palette:actions") =>
            {
                let palette = view.starts_with("palette");
                if !palette {
                    let Some(pane) = super::settings::Pane::capture(
                        view.strip_prefix("settings:").unwrap_or("appearance"),
                    ) else {
                        return;
                    };
                    self.panel_ui.settings_pane.set(pane);
                }
                let desktop = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        if palette {
                            app.open_palette(false, window, cx);
                        } else {
                            app.open_settings(window, cx);
                        }
                    });
                });
            }
            _ => {}
        }
        self.capture_overlay_input(window, cx);
    }

    pub(crate) fn offline_replay_requested() -> bool {
        std::env::var("WAYLAND_DISPLAY").as_deref() == Ok("tarcsweb-shot")
            && std::env::var("TARCSWEB_WS_URL").as_deref() == Ok("ws://127.0.0.1:1/ws")
            && std::env::var_os("TARCSWEB_GPUI_CAPTURE_REPLAY").is_some()
    }

    pub(crate) fn capture_has_session(&self) -> bool {
        self.offline_replay && self.is_selected(CAPTURE_SESSION) && self.store.selected().is_some()
    }

    pub(crate) fn capture_replay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !self.offline_replay
            || DONE.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let Ok(path) = std::env::var("TARCSWEB_GPUI_CAPTURE_REPLAY") else { return };
        DONE.store(true, std::sync::atomic::Ordering::Relaxed);
        let Some(manifest) = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else {
            return;
        };
        let dir = std::path::Path::new(&path).parent().map(|dir| dir.display().to_string()).unwrap_or_default();
        let pages = manifest["pages"].as_array().into_iter().flatten().filter_map(|page| {
            Some(crate::protocol::ReplayPage {
                id: page["id"].as_str()?.to_owned(),
                title: page["title"].as_str().unwrap_or_default().to_owned(),
                url: match page["url"].as_str() {
                    Some(url) => url.to_owned(),
                    None => format!("file://{dir}/{}", page["file"].as_str()?),
                },
                width: page["width"].as_f64().unwrap_or(880.),
                height: page["height"].as_f64().unwrap_or(800.),
            })
        }).collect::<Vec<_>>();
        let info = crate::blocks::ReplayInfo {
            title: manifest["title"].as_str().unwrap_or("Replay").to_owned(),
            pages,
            themed: manifest["theme"] == "auto",
            quiz: None,
        };
        let (session, id) = (CAPTURE_SESSION, "capture-replay");
        let key = format!("{session}:{id}");
        crate::blocks::remember_replay(key.clone(), info.clone(), cx);
        self.store.active = Default::default();
        self.list.reset(0);
        self.store.notice = manifest["notice"].as_str().map(Into::into);
        if manifest["lite"] == true {
            self.store.perf = Some(crate::protocol::PerfProfile::Lite);
        }
        if manifest["reduceMotion"] == true {
            cx.set_reduce_motion(true);
        }
        let events = serde_json::json!([
            { "type": "user", "id": "capture-user", "text": "Show the replay" },
            { "type": "tool", "id": id, "name": "mcp__replay__open", "verb": "replay", "summary": info.title,
              "detail": { "kind": "replay", "title": info.title, "page": 1 } },
            { "type": "tool-result", "id": id, "error": null },
        ]);
        let events = manifest["events"].as_array().or_else(|| events.as_array());
        for event in events.into_iter().flatten() {
            if let Ok(event) = serde_json::from_value::<crate::protocol::ServerEvent>(event.clone()) {
                self.store.active.transcript.apply(&event);
            }
        }
        let heads_ups = serde_json::from_value::<Vec<crate::protocol::HeadsUp>>(manifest["headsUps"].clone())
            .unwrap_or_default();
        if let Ok(mut summary) =
            serde_json::from_value::<crate::protocol::SessionSummary>(manifest["session"].clone())
        {
            summary.id = session.into();
            summary.cwd = "/nonexistent/gpui-scratch".into();
            self.store.roster.push(summary);
            self.store.tab_order.push(session.into());
            let notices = self.store.notifications.entry(session.into()).or_default();
            notices.heads_ups.clone_from(&heads_ups);
            if let Some(step) = manifest["workingStep"].as_str() {
                notices.working_step = step.to_owned();
            }
            if let Ok(mut panel) = serde_json::from_value::<crate::protocol::Panel>(manifest["panel"].clone()) {
                let now = super::agent::now_ms();
                for row in &mut panel.procs {
                    if row.started_at <= 0. {
                        row.started_at += now;
                    }
                    if let Some(ended) = row.ended_at.as_mut().filter(|ended| **ended <= 0.) {
                        *ended += now;
                    }
                }
                self.store.panels.insert(session.into(), panel);
            }
            self.store.voice_on = manifest["voiceRecap"] == true;
        }
        self.store.current = Some(session.into());
        if let Ok(view) = serde_json::from_value::<crate::protocol::PracticeView>(manifest["practice"].clone()) {
            let message = crate::protocol::ServerMessage::Practice { session_id: session.into(), view: Some(view) };
            self.apply_practice_message(message, window, cx);
        }
        self.store.active.transcript.set_snapshot_status(if manifest["running"] == true && self.capture_has_session() {
            crate::protocol::Status::Working
        } else {
            crate::protocol::Status::Idle
        });
        if let Some(summary) = self.store.roster.last_mut().filter(|row| row.id == session) {
            summary.state = if manifest["running"] == true {
                crate::protocol::DockState::Working
            } else {
                crate::protocol::DockState::Idle
            };
        }
        self.resize_rows(0, []);
        self.jump_to_latest();
        self.capture_call_fixture(&path, window, cx);
        self.capture_sending(window, cx);
        let steps = std::env::var("TARCSWEB_GPUI_CAPTURE_REPLAY_STEPS").unwrap_or_default();
        cx.spawn_in(window, async move |desktop, cx| {
            for step in steps.split(';').map(str::trim).filter(|step| !step.is_empty()) {
                let (op, arg) = step.split_once('@').unwrap_or((step, ""));
                let wait = if op == "wait" { arg.parse().unwrap_or(400) } else { 400 };
                cx.background_executor().timer(std::time::Duration::from_millis(wait)).await;
                let (key, info) = (key.clone(), info.clone());
                let weak = desktop.clone();
                let heads_ups = &heads_ups;
                let point = |arg: &str| {
                    let (x, y) = arg.split_once(',')?;
                    Some(gpui::point(px(x.parse::<f32>().ok()?), px(y.parse::<f32>().ok()?)))
                };
                // Outside any Desktop update: the dispatched input runs the app's own listeners.
                let applied = cx.update(|window, cx| match op {
                    "open" => {
                        let page = arg.parse::<usize>().unwrap_or(1).clamp(1, info.pages.len().max(1)) - 1;
                        crate::blocks::open_replay(weak, key, session.into(), std::rc::Rc::new(info), Vec::new(), page, window, cx);
                    }
                    "click" | "down" | "move" | "drag" | "up" => {
                        if let Some(position) = point(arg) {
                            let button = gpui::MouseButton::Left;
                            window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                position, pressed_button: matches!(op, "drag" | "up").then_some(button), ..Default::default()
                            }), cx);
                            let event = match op {
                                "click" | "down" => Some(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                                    button, position, modifiers: Default::default(), click_count: 1, first_mouse: false,
                                })),
                                "up" => Some(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                    button, position, modifiers: Default::default(), click_count: 1,
                                })),
                                _ => None,
                            };
                            if let Some(event) = event {
                                window.dispatch_event(event, cx);
                            }
                        }
                    }
                    "wheel" => {
                        if let Some((position, dy)) = arg.rsplit_once(',')
                            && let (Some(position), Ok(dy)) = (point(position), dy.parse::<f32>())
                        {
                            window.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                                position, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-dy))),
                                ..Default::default()
                            }), cx);
                        }
                    }
                    "resize" => {
                        if let Some(dimensions) = point(arg) {
                            window.resize(gpui::size(dimensions.x, dimensions.y));
                        }
                    }
                    "text" => {
                        for ch in arg.chars() {
                            let text = ch.to_string();
                            let key = gpui::Keystroke { key: text.clone(), key_char: Some(text), modifiers: Default::default() };
                            window.dispatch_keystroke(key.clone(), cx);
                            window.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: key }), cx);
                        }
                    }
                    "theme" => {
                        let _ = weak.update(cx, |app, cx| app.toggle_theme(window, cx));
                    }
                    "status" | "heads-up" | "focus" => {
                        let _ = weak.update(cx, |app, cx| {
                            if !app.capture_has_session() {
                                return;
                            }
                            match (op, arg) {
                                ("status", _) => app.capture_session_status(arg),
                                ("heads-up", "off" | "on") => {
                                    let notices = heads_ups.iter()
                                        .filter(|notice| arg == "on" || app.conversation_owns_heads_up(notice))
                                        .cloned()
                                        .collect();
                                    app.store.notifications.entry(session.into()).or_default().heads_ups = notices;
                                }
                                ("focus", "composer") => app.composer.read(cx).focus_handle(cx).focus(window, cx),
                                _ => {}
                            }
                            cx.notify();
                        });
                    }
                    // A server message from a JSON file, through the same observe and apply path as the socket.
                    "message" => {
                        let message = std::fs::read_to_string(arg).ok()
                            .and_then(|text| serde_json::from_str::<crate::protocol::ServerMessage>(&text).ok());
                        if let Some(message) = message {
                            let _ = weak.update(cx, |app, cx| app.apply_practice_message(message, window, cx));
                        }
                    }
                    "key" => {
                        if let Ok(key) = gpui::Keystroke::parse_with_os(arg, cx.platform_info().os) {
                            window.dispatch_keystroke(key.clone(), cx);
                            window.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: key }), cx);
                        }
                    }
                    _ => {}
                });
                if applied.is_err() {
                    break;
                }
                // A real click paints between press and release; a live page listens for the release only then.
                if op == "click"
                    && let Some(position) = point(arg)
                {
                    cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
                    let _ = cx.update(|window, cx| {
                        window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                            button: gpui::MouseButton::Left, position, modifiers: Default::default(), click_count: 1,
                        }), cx);
                    });
                }
            }
        })
        .detach();
    }

    fn capture_session_status(&mut self, status: &str) {
        use crate::protocol::{DockState, ServerEvent, Status};

        let (transcript, dock) = match status {
            "working" => (Status::Working, DockState::Working),
            "idle" => (Status::Idle, DockState::Idle),
            "done" | "error" => (Status::Idle, DockState::Done),
            _ => return,
        };
        let rows = self.store.active.transcript.rows.len();
        let changed = self.store.active.transcript.apply(&ServerEvent::Status { state: transcript });
        let error = (status == "error").then(|| {
            self.store.active.transcript.apply(&ServerEvent::Error {
                message: "The sample turn stopped on an error.".into(),
            })
        }).flatten();
        self.resize_rows(rows, changed.into_iter().chain(error));
        if let Some(summary) = self.store.roster.iter_mut().find(|row| row.id == CAPTURE_SESSION) {
            summary.state = dock;
            summary.failed = (status == "error").then_some(crate::protocol::LiteralBool::<true>);
        }
    }

    pub(crate) fn capture_proto_answer(&self, session: &str, answer: &crate::protocol::ProtoAnswer) -> bool {
        if session != "local-replay" || self.store.connected()
            || std::env::var("WAYLAND_DISPLAY").as_deref() != Ok("tarcsweb-shot")
            || std::env::var("TARCSWEB_WS_URL").as_deref() != Ok("ws://127.0.0.1:1/ws")
            || std::env::var_os("TARCSWEB_GPUI_CAPTURE_REPLAY").is_none()
        {
            return false;
        }
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_PROTO_ANSWER") else { return false };
        serde_json::to_vec_pretty(answer).is_ok_and(|bytes| std::fs::write(path, bytes).is_ok())
    }

    fn offline_settings_capture() -> bool {
        std::env::var("WAYLAND_DISPLAY").as_deref() == Ok("tarcsweb-shot")
            && std::env::var("TARCSWEB_WS_URL").as_deref() == Ok("ws://127.0.0.1:1/ws")
            && std::env::var("TARCSWEB_GPUI_OPEN").as_deref() == Ok("settings:general")
    }

    fn capture_overlay_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::{fmt::Write as _, time::Duration};

        let keys = std::env::var("TARCSWEB_GPUI_CAPTURE_KEYS").unwrap_or_default();
        let clicks = std::env::var("TARCSWEB_GPUI_CAPTURE_CLICK").unwrap_or_default();
        if self.panel_ui.overlay_input_scheduled || keys.is_empty() && clicks.is_empty() {
            return;
        }
        let expected = self.store.selected().filter(|session| {
            session.cwd.ends_with("/gpui-scratch")
                && std::env::var("TARCSWEB_GPUI_SESSION").as_deref() == Ok(session.id.as_str())
        }).map(|session| session.id.clone());
        let offline_settings = Self::offline_settings_capture();
        if expected.is_none() && !offline_settings {
            return;
        }
        self.panel_ui.overlay_input_scheduled = true;
        let log = std::env::var_os("TARCSWEB_GPUI_CAPTURE_LOG")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("desktop/shots/overlay-capture.log"));
        cx.spawn_in(window, async move |desktop, cx| {
            let mut trace = String::new();
            let events = std::iter::once("open")
                .chain(keys.split(',').map(str::trim).filter(|event| !event.is_empty()))
                .chain(clicks.split(';').map(str::trim).filter(|event| !event.is_empty()));
            for event in events {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let active = desktop.update_in(cx, |app, _, _| {
                    expected.as_deref().map_or(offline_settings, |id| app.is_selected(id))
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
                if cx.update(|window, cx| {
                    // `move@x,y` only moves the pointer, for hover captures.
                    let hover_only = event.starts_with("move@");
                    let event = event.trim_start_matches("move@");
                    let (button, coordinates) = event.strip_prefix("right@").map_or(
                        (gpui::MouseButton::Left, event),
                        |position| (gpui::MouseButton::Right, position),
                    );
                    if let Some((x, y)) = coordinates.split_once(',')
                        && let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>())
                        && x.is_finite() && y.is_finite()
                    {
                        let position = gpui::point(px(x), px(y));
                        window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                            position, ..Default::default()
                        }), cx);
                        if hover_only {
                            window.refresh();
                            return;
                        }
                        window.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                            button, position, modifiers: Default::default(),
                            click_count: 1, first_mouse: false,
                        }), cx);
                        window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                            button, position, modifiers: Default::default(), click_count: 1,
                        }), cx);
                    } else if event != "open"
                        && let Ok(key) = gpui::Keystroke::parse_with_os(event, cx.platform_info().os)
                    {
                        window.dispatch_keystroke(key.clone(), cx);
                        window.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {
                            keystroke: key,
                        }), cx);
                    }
                }).is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(35)).await;
                let dialog = cx.update(|window, cx| window.has_active_dialog(cx)).unwrap_or(false);
                let _ = desktop.update_in(cx, |app, window, cx| {
                    let focus = window.focused(cx);
                    let address = app.panel_ui.header_browser_address.as_ref().is_some_and(|input| {
                        focus.as_ref() == Some(&input.focus_handle(cx))
                    });
                    let focused = if address {
                        "address"
                    } else {
                        [
                            ("globe-trigger", app.dock_motion.chrome_trigger(&crate::dock::ChromeMenu::Browser)),
                            ("find-trigger", app.panel_ui.header_search_focus.as_ref()),
                            ("heads-up-trigger", app.heads_up_trigger()),
                        ].into_iter().find_map(|(label, handle)| {
                            handle.filter(|handle| Some(*handle) == focus.as_ref()).map(|_| label)
                        })
                        .or_else(|| focus.as_ref().and_then(|focus| app.composer_triggers.name(focus)))
                        .or_else(|| focus.as_ref().and_then(|focus| app.dock_trigger_name(focus, window)))
                        .unwrap_or("other")
                    };
                    let selected = if dialog { app.panel_ui.capture_switcher_index.get() } else { None };
                    let overlays = [
                        app.chrome_menu_capture_state(),
                        app.composer_capture_state(),
                        app.conversation_find_open().then_some("header:search"),
                        app.panel_ui.runbar.open.then_some("project-commands"),
                        app.heads_up_capture_open().then_some("heads-up"),
                        dialog.then_some("dialog"),
                    ].into_iter().flatten().collect::<Vec<_>>().join(",");
                    let _ = writeln!(trace, "{event}\toverlays={overlays}\tfocus={focus:?}\tfocused={focused}\tswitcher_index={selected:?}");
                });
                if let Err(error) = std::fs::write(&log, &trace) {
                    eprintln!("Could not save overlay capture log: {error}");
                    break;
                }
            }
        }).detach();
    }

    pub(crate) fn bind_panel_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("ctrl-k", ShowPalette, Some("Tarcsweb")),
            KeyBinding::new("ctrl-k", ShowPalette, Some("SessionSwitcher")),
            KeyBinding::new("ctrl-f", FindConversation, Some("Tarcsweb")),
            KeyBinding::new("alt-n", NewSession, Some("Tarcsweb")),
            KeyBinding::new("alt-w", CloseSession, Some("Tarcsweb")),
            KeyBinding::new("ctrl-,", ShowSettings, Some("Tarcsweb")),
        ]);
    }

    pub(crate) fn window_key_context(cx: &Context<Self>) -> Div {
        div()
            .key_context("Tarcsweb")
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|app, event: &gpui::MouseDownEvent, _, cx| {
                    if app.click_ripples_enabled() && !cx.reduce_motion() {
                        let serial = app
                            .panel_ui
                            .click_ripple
                            .map_or(0, |(_, serial)| serial.wrapping_add(1));
                        app.panel_ui.click_ripple = Some((event.position, serial));
                        cx.notify();
                    }
                }),
            )
            .capture_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, window, cx| {
                if !crate::shell::modal_open(window, cx) && !app.permission_shortcut(event, window, cx) {
                    app.prompt_key(&event.keystroke, window, cx);
                }
            }))
            .on_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, window, cx| {
                if crate::shell::modal_open(window, cx) || app.terminal_ask_key(&event.keystroke, window, cx) {
                    return;
                }
                let modifiers = event.keystroke.modifiers;
                if !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && window.focused(cx).is_none()
                    && !app.dock_open
                    && !app.panel_ui.expanded
                    && !app.panel_ui.runbar.open
                    && app.can_write()
                    && let Some(text) = event.keystroke.key_char.as_ref().filter(|text| {
                        let mut chars = text.chars();
                        chars
                            .next()
                            .is_some_and(|ch| !ch.is_control() && !ch.is_whitespace())
                            && chars.next().is_none()
                    })
                {
                    app.composer.update(cx, |editor, cx| {
                        let end = editor.text().len();
                        editor.set_selected_range(end..end, cx);
                        editor.replace(text.clone(), window, cx);
                        editor.focus(window, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if modifiers.alt == modifiers.control
                    || modifiers.platform
                    || app.dock_open
                    || app.panel_ui.runbar.open
                {
                    return;
                }
                let tabs = &app.store.tab_order;
                let key = event.keystroke.key.as_str();
                let delta = match key {
                    "[" if modifiers.alt => Some(-1),
                    "]" if modifiers.alt => Some(1),
                    "tab" if modifiers.control => Some(if modifiers.shift { -1 } else { 1 }),
                    _ => None,
                };
                let target = if let Some(delta) = delta.filter(|_| !tabs.is_empty()) {
                    let index = tabs
                        .iter()
                        .position(|id| app.is_selected(id))
                        .map(|index| index as isize)
                        .unwrap_or(if delta > 0 { -1 } else { 0 });
                    tabs.get((index + delta).rem_euclid(tabs.len() as isize) as usize)
                        .cloned()
                } else if key == "`" && modifiers.alt {
                    app.store
                        .recent
                        .iter()
                        .find(|id| !app.is_selected(id))
                        .cloned()
                } else {
                    key.parse::<usize>()
                        .ok()
                        .filter(|digit| (1..=9).contains(digit))
                        .and_then(|digit| {
                            app.numbered_tabs().get(digit - 1).map(|tab| tab.id.clone())
                        })
                };
                if let Some(id) = target {
                    app.select(id, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|app, _: &crate::shell::Interrupt, window, cx| {
                if window.has_active_dialog(cx) {
                    window.close_dialog(cx);
                } else if crate::shell::modal_open(window, cx) {
                    return;
                } else if app.dock_motion.has_open_menu() {
                    app.close_chrome_menu(window, cx);
                } else if app.panel_ui.runbar.open {
                    app.close_project_commands();
                } else if app.heads_up_capture_open() {
                    if let Some(focus) = app.heads_up_trigger() {
                        focus.focus(window, cx);
                    }
                    app.close_heads_up_stack(cx);
                } else if app.dock_open {
                    app.dock_open = false;
                } else if app.panel_ui.expanded {
                    app.panel_ui.expanded = false;
                    app.set_side_panel_hidden(window.viewport_size().width < px(1024.), window, cx);
                } else if app.panel_ui.work_sheet {
                    app.set_side_panel_hidden(true, window, cx);
                } else {
                    app.interrupt();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|app, _: &ShowPalette, window, cx| {
                if !crate::shell::modal_open(window, cx) {
                    app.open_palette(false, window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &FindConversation, window, cx| {
                if !crate::shell::modal_open(window, cx) {
                    app.open_palette(true, window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &ShowSettings, window, cx| {
                if !crate::shell::modal_open(window, cx) {
                    app.open_settings(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &NewSession, window, cx| {
                if !crate::shell::modal_open(window, cx) {
                    app.open_all_folders(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &CloseSession, window, cx| {
                if !crate::shell::modal_open(window, cx)
                    && let Some(id) = app.store.current.clone()
                {
                    app.close_session(id, window, cx);
                }
            }))
    }

    pub(super) fn click_ripples_enabled(&self) -> bool {
        self.stress.is_none()
            && !self.panel_ui.preferences.disable_click_ripple
            && !self.lite_mode()
    }

    pub(crate) fn render_click_ripple(&self) -> Option<gpui::AnyElement> {
        use gpui::{Animation, AnimationExt as _, IntoElement as _};
        let (position, serial) = self
            .panel_ui
            .click_ripple
            .filter(|_| self.click_ripples_enabled())?;
        Some(
            div()
                .absolute()
                .border_1()
                .border_color(self.palette.ink.opacity(0.25))
                .rounded_full()
                .with_animation(
                    ("click-ripple", serial),
                    Animation::new(std::time::Duration::from_millis(300)),
                    move |ring, progress| {
                        let radius = px(5. + 16. * progress);
                        ring.left(position.x - radius)
                            .top(position.y - radius)
                            .size(radius * 2.)
                            .opacity(1. - progress)
                    },
                )
                .into_any_element(),
        )
    }

    pub(crate) fn render_header_actions(&self, cx: &Context<Self>) -> impl gpui::IntoElement {
        let desktop = cx.weak_entity();
        let selected = self.store.selected().is_some();
        let p = self.palette;
        div()
            .id("session-tools")
            .role(Role::Toolbar)
            .aria_label(tr("Session tools"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .text_color(self.palette.muted)
            .child(
                Button::new("search").cursor_pointer()
                    .when_some(self.panel_ui.header_search_focus.as_ref(), |button, focus| button.track_focus(focus))
                    .small()
                    .ghost()
                    .size(px(30.))
                    .rounded(px(8.))
                    .tooltip(if selected { tr("Find in conversation (Ctrl+F)") } else { tr("Command palette") })
                    .text_color(self.palette.muted)
                    .when(self.conversation_find_open(),
                        |button| button.bg(p.appearance.color("--track").unwrap_or(p.soft)))
                    .icon(crate::dock::path_icon(14, "M6 10.5a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9zM9.4 9.4 12.5 12.5").size(px(14.)))
                    .accessibility_label(if selected {
                        tr("Find in conversation")
                    } else {
                        tr("Command palette")
                    })
                    .on_click(cx.listener(|app, _, window, cx| app.header_search(window, cx))),
            )
            .child(
                Button::new("browse-files").cursor_pointer()
                    .small()
                    .ghost()
                    .size(px(30.))
                    .rounded(px(8.))
                    .tooltip(tr("Browse files"))
                    .text_color(self.palette.muted)
                    .icon(crate::dock::path_icon(14, "M1.8 3.2h3.6l1.3 1.4h5.5v6.6H1.8z").size(px(14.)))
                    .accessibility_label(tr("Browse files"))
                    .disabled(!selected || !self.store.connected())
                    .on_click(cx.listener(|app, _, window, cx| app.open_file_tree(window, cx))),
            )
            .child(
                Button::new("voice-call").cursor_pointer()
                    .small()
                    .ghost()
                    .size(px(30.))
                    .rounded(px(8.))
                    .tooltip(if self.call_active { tr("Show voice call") } else { tr("Start voice call") })
                    .text_color(self.palette.muted)
                    .child(
                        // Sized past the glyph so the dot stays inside the button's clip.
                        div()
                            .relative()
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(crate::dock::path_icon(14, "M4.6 1.8H3.1a1.3 1.3 0 0 0-1.3 1.4c.5 4.8 4.2 8.5 9 9a1.3 1.3 0 0 0 1.4-1.3V9.4l-2.5-1-1.3 1.3a7.2 7.2 0 0 1-3.1-3.1l1.3-1.3z").size(px(14.)))
                            .when(self.call_live(), |icon| {
                                icon.child(
                                    div()
                                        .absolute()
                                        .top(px(0.))
                                        .right(px(0.))
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(p.appearance.color("--green").unwrap_or(p.accent)),
                                )
                            }),
                    )
                    .accessibility_label(if self.call_active { tr("Show voice call") } else { tr("Start voice call") })
                    .disabled(if self.call_active {
                        false
                    } else if self.native_call_available() {
                        !selected || !self.store.connected()
                    } else {
                        !selected || !self.call_capability_known() || self.web_url().is_none()
                    })
                    .on_click(cx.listener(|app, _, window, cx| app.start_call(window, cx))),
            )
            .child(
                self.dock_motion.measure_chrome_trigger(crate::dock::ChromeMenu::Browser, Button::new("browser-panel").cursor_pointer()
                    .when_some(self.dock_motion.chrome_trigger(&crate::dock::ChromeMenu::Browser), |button, focus| button.track_focus(focus))
                    .small()
                    .ghost()
                    .size(px(30.))
                    .rounded(px(8.))
                    .text_color(self.palette.muted)
                    .when(self.dock_motion.menu_open(&crate::dock::ChromeMenu::Browser),
                        |button| button.bg(p.appearance.color("--track").unwrap_or(p.soft)))
                    .child(
                        div()
                            .relative()
                            .child(crate::dock::path_icon(14, "M7 1.8a5.2 5.2 0 1 0 0 10.4A5.2 5.2 0 0 0 7 1.8zM1.8 7h10.4M7 1.8c1.4 1.5 2.1 3.2 2.1 5.2S8.4 10.7 7 12.2M7 1.8C5.6 3.3 4.9 5 4.9 7s.7 3.7 2.1 5.2").size(px(14.)))
                            .when(self.browser_open(), |icon| {
                                icon.child(
                                    div()
                                        .absolute()
                                        .top(px(-2.))
                                        .right(px(-3.))
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(p.accent),
                                )
                            }),
                    )
                    .tooltip(tr("Open in Chrome"))
                    .accessibility_label(tr("Open in Chrome"))
                    .disabled(!self.store.connected())
                    .on_click(cx.listener(|app, _, window, cx| app.header_browser(window, cx)))),
            )
            .child(
                Button::new("apps-menu").cursor_pointer()
                    .small()
                    .ghost()
                    .size(px(30.))
                    .rounded(px(8.))
                    .text_color(self.palette.muted)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children((0..3).map(|row| {
                                div().flex().gap(px(2.)).children((0..3).map(move |column| {
                                    div().size(px(2.5)).rounded_full().bg(p
                                        .muted
                                        .opacity(if (row + column) % 2 == 0 { 1. } else { 0.55 }))
                                }))
                            })),
                    )
                    .accessibility_label(tr("More tools"))
                    .tooltip(tr("More tools"))
                    .dropdown_menu(move |menu, window, cx| {
                        let Some(app) = desktop.upgrade() else {
                            return menu;
                        };
                        let app = app.read(cx);
                        let settings = desktop.clone();
                        let palette = desktop.clone();
                        let arrange = desktop.clone();
                        let panels = desktop.clone();
                        let mut menu = menu
                            .item(
                                PopupMenuItem::new(tr("Settings")).on_click(move |_, window, cx| {
                                    let _ = settings
                                        .update(cx, |app, cx| app.open_settings(window, cx));
                                }),
                            )
                            .item(PopupMenuItem::new(tr("Command palette")).on_click(
                                move |_, window, cx| {
                                    let _ = palette
                                        .update(cx, |app, cx| app.open_palette(false, window, cx));
                                },
                            ))
                            .item(PopupMenuItem::new(tr("Arrange sessions")).on_click(
                                move |event, window, cx| {
                                    let _ = arrange.update(cx, |app, cx| {
                                        app.open_arrange_from_menu(event.position(), window, cx);
                                    });
                                },
                            ))
                            .item(
                                PopupMenuItem::new(tr("Changed files"))
                                    .disabled(!selected)
                                    .on_click(move |_, window, cx| {
                                        let _ = panels.update(cx, |app, cx| {
                                            app.panel = PanelId::Files;
                                            app.panel_ui.preferences.side_tab =
                                                Some(PanelId::Files);
                                            app.set_side_panel_hidden(false, window, cx);
                                            app.panel_ui.expanded = false;
                                            cx.notify();
                                        });
                                    }),
                            );
                        if let Some(session) = app.store.selected().cloned() {
                            let enabled = app.can_write();
                            let mode_session = session.clone();
                            let mode_desktop = desktop.clone();
                            let model_desktop = desktop.clone();
                            let mcp_desktop = desktop.clone();
                            let codex = app.panel_ui.codex_models.clone();
                            menu = menu
                                .separator()
                                .submenu(tr("Permission mode"), window, cx, move |menu, _, _| {
                                    [
                                        ("Ask", Mode::Default),
                                        ("Accept edits", Mode::AcceptEdits),
                                        ("Plan", Mode::Plan),
                                        ("Auto", Mode::Auto),
                                        ("Bypass", Mode::BypassPermissions),
                                    ]
                                    .into_iter()
                                    .fold(
                                        menu,
                                        |menu, (label, mode)| {
                                            let label = if mode == mode_session.mode {
                                                format!("✓ {}", tr(label))
                                            } else {
                                                tr(label).to_owned()
                                            };
                                            menu.item(menu_request(
                                                label,
                                                enabled,
                                                ClientMessage::SetMode {
                                                    session_id: mode_session.id.clone(),
                                                    mode,
                                                    req: None,
                                                },
                                                mode_desktop.clone(),
                                            ))
                                        },
                                    )
                                })
                                .submenu(tr("Model and effort"), window, cx, {
                                    let session = session.clone();
                                    move |mut menu, _, _| {
                                        let models: Vec<(&str, &str)> = match session.provider {
                                            Provider::Claude => vec![
                                                ("claude-opus-5-5", "Opus 5.5"),
                                                ("claude-sonnet-5-5", "Sonnet 5.5"),
                                                ("claude-haiku-5-5", "Haiku 5.5"),
                                                ("claude-fable-5-2", "Fable 5.2"),
                                            ],
                                            Provider::Codex => codex
                                                .iter()
                                                .map(|model| {
                                                    (model.id.as_str(), model.name.as_str())
                                                })
                                                .collect(),
                                            _ => Vec::new(),
                                        };
                                        menu = menu.label(session.model.clone());
                                        if session.provider == Provider::Codex && codex.is_empty() {
                                            menu = menu.item(menu_request(
                                                tr("Load Codex models"),
                                                enabled,
                                                ClientMessage::CodexModels,
                                                model_desktop.clone(),
                                            ));
                                        }
                                        for (model, label) in models {
                                            menu = menu.item(menu_request(
                                                label.to_owned(),
                                                enabled && model != session.model,
                                                ClientMessage::SetModel {
                                                    session_id: session.id.clone(),
                                                    model: model.to_owned(),
                                                    effort: session.effort.clone(),
                                                    speed: None,
                                                    req: None,
                                                },
                                                model_desktop.clone(),
                                            ));
                                        }
                                        if session.provider != Provider::Opencode {
                                            menu = menu.separator().label(tr("Effort"));
                                            for (label, effort) in [
                                                ("Low", Effort::Low),
                                                ("Medium", Effort::Medium),
                                                ("High", Effort::High),
                                                ("Extra high", Effort::Xhigh),
                                                ("Max", Effort::Max),
                                                ("Ultra", Effort::Ultra),
                                            ] {
                                                if effort == Effort::Ultra
                                                    && session.provider != Provider::Codex
                                                {
                                                    continue;
                                                }
                                                menu = menu.item(menu_request(
                                                    label,
                                                    enabled && effort != session.effort,
                                                    ClientMessage::SetModel {
                                                        session_id: session.id.clone(),
                                                        model: session.model.clone(),
                                                        effort,
                                                        speed: None,
                                                        req: None,
                                                    },
                                                    model_desktop.clone(),
                                                ));
                                            }
                                        }
                                        menu
                                    }
                                })
                                .submenu(tr("MCP servers"), window, cx, move |mut menu, _, _| {
                                    if session.mcp.is_empty() {
                                        return menu.label(tr("No servers"));
                                    }
                                    for pack in &session.mcp {
                                        let keys = session
                                            .mcp
                                            .iter()
                                            .filter(|row| {
                                                if row.key == pack.key { !row.on } else { row.on }
                                            })
                                            .map(|row| row.key.clone())
                                            .collect();
                                        menu = menu.item(menu_request(
                                            format!(
                                                "{} {}",
                                                if pack.on { "✓" } else { "○" },
                                                pack.key
                                            ),
                                            enabled,
                                            ClientMessage::SetMcp {
                                                session_id: session.id.clone(),
                                                keys,
                                                servers: None,
                                                keep_default: None,
                                            },
                                            mcp_desktop.clone(),
                                        ));
                                    }
                                    menu
                                });
                        }
                        menu
                    }),
            )
            .child(div().mx(px(6.)).w(px(1.)).h(px(18.)).bg(p.line))
            .child(
                Button::new("header-settings").cursor_pointer()
                    .small().ghost().size(px(30.)).rounded(px(8.))
                    .bg(p.accent.opacity(0.09))
                    .border_1().border_color(p.accent.opacity(0.28))
                    .child(crate::dock::chrome_icon(gpui_kit_assets::IconName::Settings)
                        .size(px(15.)).text_color(p.accent))
                    .tooltip(tr("Settings"))
                    .accessibility_label(tr("Settings"))
                    .on_click(cx.listener(|app, _, window, cx| app.open_settings(window, cx))),
            )
    }
}
