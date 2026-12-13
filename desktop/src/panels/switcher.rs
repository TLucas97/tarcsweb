use super::settings::panes::Field;
use crate::i18n::{tr, trf};
use super::menus::AiSearch;
use crate::{
    conversation::local_time,
    dock::{basename, chrome_icon, chrome_led, folder_path},
    protocol::{ClientMessage, DockState, Provider},
    shell::Desktop,
    theme::{CODE_FONT, TypeRole, dialog as kit, dialog::KitDisabled as _},
};
use gpui::{
    AppContext, Context, Entity, Focusable, HighlightStyle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Role, ScrollHandle, StatefulInteractiveElement, Styled,
    StyledText, Task, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{Enter, Input, InputEvent, InputState, TextareaState},
    menu::ContextMenuExt as _,
};
use gpui_kit_assets::IconName;
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::{
    CodePointMapData,
    props::{GeneralCategory, GeneralCategoryGroup},
};
use std::{
    cell::Cell,
    collections::HashSet,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const GROUP_MAX: usize = 3;
// Web `.pal:has(>.pal-top)`: 720 wide and min(680px, 100vh - 96px) tall, centred.
const SWITCHER_WIDTH: f32 = 720.;

fn switcher_list_height(viewport: gpui::Pixels, transfer: bool) -> gpui::Pixels {
    // The search bar and footer take 103px; the transfer form another 154px.
    let chrome = px(if transfer { 257. } else { 103. });
    (px(680.).min(viewport - px(96.)) - chrome).max(px(120.))
}

#[derive(Clone)]
struct SessionRow {
    id: String,
    name: String,
    folder: String,
    branch: Option<String>,
    closed: bool,
    archived: bool,
    codex: bool,
    state: DockState,
    background: bool,
    updated_at: i64,
    snippet: Option<String>,
}

#[derive(Clone)]
enum Row {
    Folder {
        path: String,
        count: usize,
        opened: bool,
    },
    Session {
        entry: SessionRow,
        nested: bool,
    },
    Start(String),
    // A folder the handoff can go to (web transfer mode rows).
    Pick {
        path: String,
        name: String,
        branch: Option<String>,
        count: usize,
        section: Option<&'static str>,
    },
    BackToStart,
    New,
    Setting(Field),
    Ai(String),
    AiHeading,
}

#[derive(Clone, Copy)]
enum RowAction {
    Open,
    Close,
    Rename,
    Archive,
    Delete,
}

struct SessionSwitcher {
    desktop: Entity<Desktop>,
    input: Entity<InputState>,
    grouped: bool,
    folder_picker: bool,
    archived: bool,
    page: Option<String>,
    collapsed: HashSet<String>,
    query: String,
    index: usize,
    keyboard_navigation: bool,
    scroll: ScrollHandle,
    search: Option<Task<()>>,
    waiting_for_ai: bool,
    // The session being renamed in its row, as the web palette does.
    editing: Option<(String, String, Entity<InputState>)>,
    transfer: Option<Transfer>,
}

// Web "Take to a new session": the folder picker plus a focus field for the handoff.
struct Transfer {
    from: String,
    folder: Option<String>,
    focus: Entity<TextareaState>,
}

impl Desktop {
    pub(crate) fn open_handoff_palette(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.store.roster.iter().any(|session| session.id == session_id) {
            self.launch_session_switcher(String::new(), None, true, Some(session_id), window, cx);
        }
    }

    pub(super) fn open_session_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_session_switcher(String::new(), window, cx);
    }

    pub(super) fn show_session_switcher(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_session_switcher(query, None, false, None, window, cx);
    }

    pub(crate) fn open_folder_switcher(
        &mut self,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_session_switcher(String::new(), Some(folder), false, None, window, cx);
    }

    pub(crate) fn open_all_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.launch_session_switcher(String::new(), None, true, None, window, cx);
    }

    fn launch_session_switcher(
        &mut self,
        query: String,
        folder: Option<String>,
        folder_picker: bool,
        transfer: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_chrome_menu(window, cx);
        self.close_project_commands();
        self.dismiss_composer_overlay(cx);
        self.close_heads_up_stack(cx);
        self.close_conversation_find(window, cx);
        let ring = self.palette.line;
        self.request(ClientMessage::ListPast { fresh: Some(true) });
        if self
            .panel_ui
            .ai_search
            .take()
            .is_some_and(|ai| ai.result.is_none())
        {
            self.request(ClientMessage::SearchAiStop);
        }
        let desktop = cx.entity();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if let Some(folder) = &folder {
                    trf("Search sessions in {folder}…", &[("folder", &basename(folder))])
                } else if transfer.is_some() {
                    tr("Pick a folder, or type a path…").to_owned()
                } else if folder_picker {
                    tr("Choose a folder…").to_owned()
                } else {
                    tr("Switch session…").to_owned()
                })
                .default_value(query.clone())
        });
        let grouped = self.panel_ui.preferences.palette_grouped.unwrap_or(true);
        let collapsed = self
            .panel_ui
            .preferences
            .palette_collapsed
            .iter()
            .cloned()
            .collect();
        let transfer = transfer.map(|from| Transfer {
            from,
            folder: None,
            focus: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 6)
                    .placeholder(tr("For example, take the deploy work there"))
            }),
        });
        let view = cx.new(|cx: &mut Context<SessionSwitcher>| {
            if let Some(transfer) = &transfer {
                cx.observe(&transfer.focus, |_, _, cx| cx.notify()).detach();
            }
            cx.observe(&desktop, |view, desktop, cx| {
                let app = desktop.read(cx);
                if view.waiting_for_ai
                    && app
                        .panel_ui
                        .ai_search
                        .as_ref()
                        .is_some_and(|ai| ai.owner == cx.entity_id() && ai.result.is_some())
                {
                    view.waiting_for_ai = false;
                    view.index = 0;
                    view.scroll.scroll_to_item(0);
                }
                if view.search.is_none()
                    && view.transfer.is_none()
                    && app.panel_ui.search.as_ref().is_some_and(|search| {
                        search.query == view.query && search.cwd == view.page && search.indexing
                    })
                {
                    view.schedule_search(Duration::from_secs(2), cx);
                }
                cx.notify();
            })
            .detach();
            let owner = cx.entity_id();
            cx.on_release(move |view, cx| {
                view.desktop.update(cx, |app, _| {
                    if app
                        .panel_ui
                        .ai_search
                        .as_ref()
                        .is_some_and(|ai| ai.owner == owner)
                        && app
                            .panel_ui
                            .ai_search
                            .take()
                            .is_some_and(|ai| ai.result.is_none())
                    {
                        app.request(ClientMessage::SearchAiStop);
                    }
                })
            })
            .detach();
            cx.observe(&input, |view, input, cx| {
                let query = input.read(cx).value().trim().to_owned();
                if view.query == query {
                    return;
                }
                view.query = query.clone();
                view.index = 0;
                view.scroll.scroll_to_item(0);
                view.cancel_ai(cx);
                view.schedule_search(Duration::from_millis(180), cx);
                cx.notify();
            })
            .detach();
            let mut view = SessionSwitcher {
                desktop,
                input: input.clone(),
                grouped,
                folder_picker,
                archived: false,
                page: folder,
                collapsed,
                query,
                index: usize::from(
                    std::env::var("TARCSWEB_GPUI_OPEN").as_deref() == Ok("palette:actions"),
                ),
                keyboard_navigation: false,
                scroll: ScrollHandle::new(),
                search: None,
                waiting_for_ai: false,
                editing: None,
                transfer,
            };
            view.schedule_search(Duration::from_millis(180), cx);
            view
        });
        let initial = Cell::new(true);
        self.begin_dialog_scrim(0.10, cx);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let cancel_view = view.clone();
            kit::present(dialog, window, cx)
                .close_button(false)
                .on_cancel(move |_, window, cx| {
                    cancel_view.update(cx, |view, cx| {
                        if view.editing.is_none() {
                            return true;
                        }
                        view.finish_rename(false, window, cx);
                        false
                    })
                })
                .bg(gpui::black().opacity(0.))
                .border_color(ring)
                .p(px(0.))
                .rounded(px(14.))
                .width(px(SWITCHER_WIDTH).min(window.viewport_size().width - px(32.)))
                .child(view.clone())
        });
    }
}

impl SessionSwitcher {
    fn offers_ai(&self) -> bool {
        !self.folder_picker && !self.archived && self.query.chars().count() >= 2
    }

    fn cancel_ai(&mut self, cx: &mut Context<Self>) {
        self.waiting_for_ai = false;
        self.desktop.update(cx, |app, _| {
            if app
                .panel_ui
                .ai_search
                .take()
                .is_some_and(|ai| ai.result.is_none())
            {
                app.request(ClientMessage::SearchAiStop);
            }
        });
    }

    fn ask_ai(&mut self, cx: &mut Context<Self>) {
        if !self.offers_ai() || self.waiting_for_ai {
            return;
        }
        let owner = cx.entity_id();
        self.waiting_for_ai = self.desktop.update(cx, |app, _| {
            if app.stress.is_some()
                || !app.store.connected()
                || !app.request(ClientMessage::SearchAi {
                    query: self.query.clone(),
                    cwd: self.page.clone(),
                })
            {
                return false;
            }
            app.panel_ui.ai_search = Some(AiSearch {
                owner,
                query: self.query.clone(),
                cwd: self.page.clone(),
                result: None,
            });
            true
        });
        cx.notify();
    }

    fn schedule_search(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let request = if self.transfer.is_some() {
            // Web folder mode searches folders under home once typing pauses.
            (self.query.chars().count() >= 2 && !self.query.contains('/'))
                .then(|| ClientMessage::FindDirs { query: self.query.clone() })
        } else {
            self.offers_ai().then(|| ClientMessage::Search {
                query: self.query.clone(),
                cwd: self.page.clone(),
            })
        };
        self.search = request.map(|request| {
            let timer = cx.background_executor().timer(delay);
            cx.spawn(async move |view, cx| {
                timer.await;
                let _ = view.update(cx, |view, cx| {
                    view.search = None;
                    view.desktop.update(cx, |app, _| app.request(request));
                });
            })
        });
    }

    fn transfer_ready(&self, cx: &gpui::App) -> bool {
        self.transfer.as_ref().is_some_and(|transfer| {
            let instruction = transfer.focus.read(cx).text().to_string();
            let instruction = instruction.trim();
            transfer.folder.as_ref().is_some_and(|path| {
                Path::new(path).is_absolute() && path.encode_utf16().count() <= 4_096
            }) && !instruction.is_empty()
                && instruction.encode_utf16().count() <= 16_000
        })
    }

    fn send_transfer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.transfer_ready(cx) {
            return;
        }
        let Some(transfer) = &self.transfer else { return };
        let id = transfer.from.clone();
        let folder = transfer.folder.clone().unwrap_or_default();
        let instruction = transfer.focus.read(cx).text().to_string().trim().to_owned();
        let sent = self.desktop.update(cx, |app, cx| {
            let sent = app.request(ClientMessage::RequestSession {
                session_id: id.clone(),
                folder,
                instruction,
            });
            if sent {
                app.select(id, window, cx);
            }
            cx.notify();
            sent
        });
        if sent {
            window.close_dialog(cx);
        }
    }

    // Web `useRows` folder mode at its root, with `picking` set.
    fn transfer_rows(&self, app: &Desktop, tier: &dyn Fn(&str) -> usize) -> Vec<Row> {
        let home = app.store.home.as_str();
        let query = fold(&self.query);
        let tokens: Vec<_> = query.split_whitespace().collect();
        let has = |text: &str| {
            let text = fold(text);
            tokens.iter().all(|word| text.contains(word))
        };
        let open: HashSet<&str> = app.store.roster.iter().map(|s| s.id.as_str()).collect();
        let live = || {
            app.store
                .past_for_active_account()
                .filter(|s| !s.archived && !open.contains(s.id.as_str()))
        };
        let count = |path: &str| {
            app.store.roster.iter().filter(|s| s.cwd == path).count()
                + live().filter(|s| s.cwd == path).count()
        };
        let pick = |path: &str, name: &str, branch: Option<String>, section| Row::Pick {
            path: path.to_owned(),
            name: name.to_owned(),
            branch,
            count: count(path),
            section,
        };
        let query_path = Path::new(&self.query);
        if query_path.is_absolute() {
            return vec![pick(&self.query, basename(&self.query), None, None)];
        }
        if Path::new(home).is_absolute() && query_path.strip_prefix("~").is_ok() {
            let path = format!("{home}{}", &self.query[1..]);
            return vec![pick(&path, basename(&path), None, None)];
        }
        let mut recent: Vec<_> = app
            .store
            .folders
            .iter()
            .filter(|folder| has(&path_label(&folder.path, home)))
            .collect();
        recent.sort_by_key(|folder| tier(basename(&folder.path)));
        let mut rows: Vec<Row> = recent
            .into_iter()
            .enumerate()
            .map(|(i, folder)| {
                let name = basename(&folder.path);
                pick(&folder.path, name, folder.branch.clone(), (i == 0).then_some(tr("Recent folders")))
            })
            .collect();
        if !tokens.is_empty() {
            let mut seen: HashSet<String> = app.store.folders.iter().map(|f| f.path.clone()).collect();
            let mut with_sessions: Vec<&str> = app
                .store
                .roster
                .iter()
                .map(|s| s.cwd.as_str())
                .chain(live().map(|s| s.cwd.as_str()))
                .filter(|cwd| !cwd.is_empty() && has(&path_label(cwd, home)) && seen.insert((*cwd).to_owned()))
                .collect();
            with_sessions.sort_by_key(|cwd| tier(basename(cwd)));
            rows.extend(with_sessions.into_iter().enumerate().map(|(i, cwd)| {
                pick(cwd, basename(cwd), None, (i == 0).then_some(tr("Folders with sessions")))
            }));
            let hits: Vec<_> = app
                .panel_ui
                .found_folders
                .iter()
                .filter(|(found, _)| *found == self.query)
                .flat_map(|(_, dirs)| dirs)
                .filter(|dir| !seen.contains(&dir.path))
                .collect();
            // A folder named exactly what was typed is the likely target, so it goes first.
            let (exact, rest): (Vec<_>, Vec<_>) = hits.into_iter().partition(|dir| fold(&dir.name) == query);
            let best = exact.into_iter().enumerate().map(|(i, dir)| {
                pick(&dir.path, &dir.name, dir.branch.clone(), (i == 0).then_some(tr("Best match")))
            });
            rows.splice(0..0, best.collect::<Vec<_>>());
            rows.extend(rest.into_iter().enumerate().map(|(i, dir)| {
                pick(&dir.path, &dir.name, dir.branch.clone(), (i == 0).then_some(tr("Found in home")))
            }));
        }
        let computer = Path::new(home)
            .ancestors()
            .last()
            .filter(|path| path.is_absolute())
            .and_then(Path::to_str)
            .unwrap_or("/");
        let roots = [(home, "Home"), (computer, "Computer")];
        let roots: Vec<_> = roots
            .into_iter()
            .filter(|(path, name)| Path::new(path).is_absolute() &&
                (has(&format!("{name} {path}")) || has(&format!("{} {path}", tr(name)))))
            .collect();
        rows.extend(roots.into_iter().enumerate().map(|(i, (path, name))| Row::Pick {
            path: path.to_owned(),
            name: tr(name).to_owned(),
            branch: None,
            count: 0,
            section: (i == 0).then_some(tr("Browse")),
        }));
        rows
    }

    fn rows(&self, app: &Desktop) -> Vec<Row> {
        let mut seen = HashSet::new();
        let query = fold(&self.query);
        let tokens: Vec<_> = query.split_whitespace().collect();
        let matches = |name: &str, branch: Option<&str>, folder: &str| {
            if tokens.is_empty() {
                return true;
            }
            let text = fold(&format!("{name} {} {folder}", branch.unwrap_or("")));
            tokens.iter().all(|word| text.contains(word))
        };
        let tier = |name: &str| {
            if tokens.is_empty() {
                return 0;
            }
            let name = fold(name);
            if tokens.iter().all(|token| {
                name.match_indices(token).any(|(offset, _)| {
                    !name[..offset]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_alphanumeric)
                })
            }) {
                0
            } else if tokens.iter().all(|token| name.contains(token)) {
                1
            } else {
                2
            }
        };
        if self.transfer.is_some() {
            return self.transfer_rows(app, &tier);
        }
        if self.folder_picker {
            return app.store.roster.iter().map(|session| session.cwd.as_str())
                .chain(app.store.folders.iter().map(|folder| folder.path.as_str()))
                .chain(app.store.past_for_active_account().filter(|session| !session.archived).map(|session| session.cwd.as_str()))
                .filter(|path| seen.insert(*path) && matches(basename(path), None, path))
                .take(120).map(|path| Row::Start(path.to_owned())).collect();
        }
        let ai = app
            .panel_ui
            .ai_search
            .as_ref()
            .filter(|ai| self.offers_ai() && ai.query == self.query && ai.cwd == self.page);
        let picks: Vec<_> = ai
            .and_then(|ai| ai.result.as_ref()?.as_ref().ok())
            .into_iter()
            .flatten()
            .filter(|hit| hit.account_id.as_deref().unwrap_or("main") == app.store.active_account_id())
            .filter(|hit| seen.insert(hit.id.as_str()))
            .map(|hit| {
                let live = app.store.roster.iter().find(|session| session.id == hit.id);
                Row::Session {
                    entry: SessionRow {
                        id: hit.id.clone(),
                        name: hit.name.clone(),
                        folder: hit.cwd.clone(),
                        branch: hit.branch.clone(),
                        closed: live.is_none(),
                        archived: hit.archived,
                        codex: hit.provider == Provider::Codex,
                        state: live.map_or(DockState::Idle, |session| session.state.clone()),
                        background: live.is_some_and(|session| session.background),
                        updated_at: hit.last_modified as i64,
                        snippet: Some(hit.why.clone()),
                    },
                    nested: false,
                }
            })
            .collect();
        let mut entries = Vec::new();
        if !self.archived {
            for session in &app.store.roster {
                let folder = folder_path(session);
                if matches(&session.name, session.branch.as_deref(), folder)
                    && seen.insert(session.id.as_str())
                {
                    entries.push(SessionRow {
                        id: session.id.clone(),
                        name: session.name.clone(),
                        folder: folder.to_owned(),
                        branch: session.branch.clone(),
                        closed: false,
                        archived: false,
                        codex: session.provider == Provider::Codex,
                        state: session.state.clone(),
                        background: session.background,
                        updated_at: session.last_active,
                        snippet: None,
                    });
                }
            }
            entries.sort_by_cached_key(|s| {
                (
                    tier(&s.name),
                    if app.is_selected(&s.id) {
                        1
                    } else {
                        match s.state {
                            DockState::Waiting => 0,
                            DockState::Working => 2,
                            _ => 3,
                        }
                    },
                )
            });
        }
        let past_start = entries.len();
        for session in app
            .store
            .past_for_active_account()
            .filter(|s| s.archived == self.archived)
            .filter(|s| matches(&s.name, s.branch.as_deref(), &s.cwd))
            .filter(|s| seen.insert(s.id.as_str()))
        {
            entries.push(SessionRow {
                id: session.id.clone(),
                name: session.name.clone(),
                folder: session.cwd.clone(),
                branch: session.branch.clone(),
                closed: true,
                archived: session.archived,
                codex: session.provider == Provider::Codex,
                state: DockState::Idle,
                background: false,
                updated_at: session.last_modified as i64,
                snippet: None,
            });
        }
        if !tokens.is_empty() {
            entries[past_start..].sort_by_cached_key(|entry| tier(&entry.name));
        }
        let mut hits = Vec::new();
        if self.offers_ai()
            && let Some(search) = &app.panel_ui.search
            && search.query == self.query
            && search.cwd == self.page
        {
            hits.extend(
                search
                    .hits
                    .iter()
                    .filter(|hit| hit.account_id.as_deref().unwrap_or("main") == app.store.active_account_id())
                    .filter(|s| !s.archived && seen.insert(s.id.as_str()))
                    .take(20)
                    .map(|s| SessionRow {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        folder: s.cwd.clone(),
                        branch: s.branch.clone(),
                        closed: !app.store.roster.iter().any(|session| session.id == s.id),
                        archived: false,
                        codex: s.provider == Provider::Codex,
                        state: DockState::Idle,
                        background: false,
                        updated_at: s.last_modified as i64,
                        snippet: Some(s.snippet.clone()),
                    }),
            );
        }
        let mut rows = Vec::new();
        if !picks.is_empty() {
            rows.push(Row::AiHeading);
            rows.extend(picks);
        }
        let add_ai = |rows: &mut Vec<Row>| {
            if self.offers_ai() {
                rows.push(Row::Ai(if self.waiting_for_ai {
                    tr("Asking AI…").to_owned()
                } else {
                    trf("Ask AI: “{query}”", &[("query", &self.query)])
                }));
            }
        };
        if let Some(page) = &self.page {
            rows.insert(0, Row::Start(page.clone()));
            rows.extend(
                entries
                    .into_iter()
                    .filter(|s| &s.folder == page)
                    .map(|entry| Row::Session {
                        entry,
                        nested: false,
                    }),
            );
            rows.extend(hits.into_iter().map(|entry| Row::Session {
                entry,
                nested: false,
            }));
            add_ai(&mut rows);
            return rows;
        }
        if !self.archived && !tokens.is_empty() {
            let mut settings = Field::ALL.iter().copied().filter(|field| {
                let words = format!("{} {} {}", field.words(), field.pane.tab_title(),
                    if matches!(*field, Field::FONT | Field::MESSAGES) { "font" } else { "" });
                matches(field.label, Some(&words), tr(field.label)) && field.available(app)
            }).collect::<Vec<_>>();
            settings.sort_by_key(|field| {
                let exact = fold(field.label) == query || fold(tr(field.label)) == query;
                (!exact, tier(field.label).min(tier(tr(field.label))))
            });
            rows.extend(settings.into_iter().map(Row::Setting));
        }
        if !self.grouped || self.archived {
            rows.extend(entries.into_iter().take(120).map(|entry| Row::Session {
                entry,
                nested: false,
            }));
            rows.extend(hits.into_iter().map(|entry| Row::Session {
                entry,
                nested: false,
            }));
            add_ai(&mut rows);
            if !self.archived && app.store.current.is_some() && (matches("Back to Start", None, "") || matches(tr("Back to Start"), None, "")) {
                rows.push(Row::BackToStart);
            }
            if !self.archived {
                rows.push(Row::New);
            }
            return rows;
        }
        let mut folders: Vec<(String, Vec<SessionRow>)> = Vec::new();
        for entry in entries {
            if let Some((_, list)) = folders.iter_mut().find(|(path, _)| path == &entry.folder) {
                list.push(entry);
            } else {
                folders.push((entry.folder.clone(), vec![entry]));
            }
        }
        if tokens.is_empty() {
            let current_folder = app.store.selected().map(folder_path);
            folders.sort_by_key(|(path, _)| Some(path.as_str()) != current_folder);
        } else {
            folders.sort_by_cached_key(|(path, list)| {
                let folder = basename(path);
                let folder_score = if matches(folder, None, "") {
                    tier(folder)
                } else {
                    4
                };
                let name_score = list
                    .iter()
                    .map(|entry| tier(&entry.name) + 2)
                    .min()
                    .unwrap_or(4);
                let at = list
                    .iter()
                    .map(|entry| entry.updated_at)
                    .max()
                    .unwrap_or_default();
                (folder_score.min(name_score), std::cmp::Reverse(at))
            });
        }
        for (path, entries) in folders {
            let opened = !self.query.is_empty() || !self.collapsed.contains(&path);
            rows.push(Row::Folder {
                path,
                count: entries.len(),
                opened,
            });
            if opened {
                let open_count = entries.iter().take_while(|entry| !entry.closed).count();
                rows.extend(
                    entries
                        .into_iter()
                        .take(open_count.max(GROUP_MAX))
                        .map(|entry| Row::Session {
                            entry,
                            nested: true,
                        }),
                );
            }
        }
        rows.extend(hits.into_iter().map(|entry| Row::Session {
            entry,
            nested: false,
        }));
        add_ai(&mut rows);
        if app.store.current.is_some() && (matches("Back to Start", None, "") || matches(tr("Back to Start"), None, "")) {
            rows.push(Row::BackToStart);
        }
        rows.push(Row::New);
        rows
    }

    // Opens the folder picker with what was typed, like the web's "New session" row.
    fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.desktop.read(cx);
        if app.stress.is_some() || !app.store.connected() {
            return;
        }
        let query = self.query.clone();
        window.close_dialog(cx);
        self.desktop.update(cx, |app, cx| {
            app.launch_session_switcher(query, None, true, None, window, cx);
        });
    }

    fn start_rename(&mut self, entry: &SessionRow, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            InputState::new(window, cx).default_value(entry.name.clone())
        });
        input.focus_handle(cx).focus(window, cx);
        input.update(cx, |state, cx| state.select_all(window, cx));
        cx.subscribe_in(&input, window, |view, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                view.finish_rename(true, window, cx);
            }
        })
        .detach();
        self.editing = Some((entry.id.clone(), entry.name.clone(), input));
        cx.notify();
    }

    fn finish_rename(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name, input)) = self.editing.take() else {
            return;
        };
        let title: String = input
            .read(cx)
            .value()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(80)
            .collect();
        if save && !title.is_empty() && title != name {
            self.desktop.update(cx, |app, cx| {
                if app.stress.is_none() && app.store.connected() {
                    app.request(ClientMessage::Rename { id, title });
                }
                cx.notify();
            });
        }
        self.input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn open_folder(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Some(folder);
        self.reset(window, cx);
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.index = 0;
        self.keyboard_navigation = false;
        self.cancel_ai(cx);
        self.search = None;
        let placeholder = self
            .page
            .as_ref()
            .map(|page| trf("Search sessions in {folder}…", &[("folder", &basename(page))]))
            .unwrap_or_else(|| {
                if self.archived {
                    tr("Search archived…").to_owned()
                } else {
                    tr("Switch session…").to_owned()
                }
            });
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_placeholder(placeholder, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn run(
        &mut self,
        row: Row,
        action: RowAction,
        click: Option<&gpui::ClickEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            Row::Ai(_) => self.ask_ai(cx),
            Row::New => self.new_session(window, cx),
            Row::AiHeading => {}
            Row::Pick { path, .. } => {
                if let Some(transfer) = &mut self.transfer {
                    transfer.folder = Some(path);
                    cx.notify();
                }
            }
            Row::Folder { path, .. } => self.open_folder(path, window, cx),
            Row::Setting(field) => {
                window.close_dialog(cx);
                self.desktop.update(cx, |app, cx| app.open_settings_at(Some(field), window, cx));
            }
            Row::BackToStart => {
                window.close_dialog(cx);
                self.desktop
                    .update(cx, |app, cx| app.show_start(window, cx));
            }
            Row::Start(path) => {
                let app = self.desktop.read(cx);
                if app.stress.is_some() || !app.store.connected() {
                    return;
                }
                window.close_dialog(cx);
                self.desktop.update(cx, |app, cx| {
                    app.open_folder(path, window, cx);
                    cx.notify();
                });
            }
            Row::Session { entry, .. } => {
                if !matches!(action, RowAction::Open)
                    && (self.desktop.read(cx).stress.is_some()
                        || !self.desktop.read(cx).store.connected())
                {
                    return;
                }
                if matches!(action, RowAction::Rename) {
                    self.start_rename(&entry, window, cx);
                    return;
                }
                window.close_dialog(cx);
                self.desktop.update(cx, |app, cx| {
                    let id = entry.id;
                    match action {
                        RowAction::Open => {
                            if let Some(event) = click
                                && !entry.closed
                            {
                                app.select_clicked(id, event, window, cx);
                                app.dock_open = false;
                            } else {
                                app.open_session(id, window, cx);
                            }
                        }
                        RowAction::Close if !entry.closed => app.close_session(id, window, cx),
                        RowAction::Close => {}
                        RowAction::Rename => {}
                        RowAction::Archive if entry.archived => {
                            app.request(ClientMessage::Archive {
                                id,
                                archived: false,
                            });
                        }
                        RowAction::Archive => app.confirm_session_change(
                            tr("Archive session?"),
                            tr("The session closes and its history moves to Archived."),
                            ClientMessage::Archive { id, archived: true },
                            window,
                            cx,
                        ),
                        RowAction::Delete => app.confirm_session_change(
                            tr("Delete session forever?"),
                            tr("Its history is removed from the session list and resume."),
                            ClientMessage::Delete { id, worktree: None },
                            window,
                            cx,
                        ),
                    }
                    cx.notify();
                });
            }
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some()
            || self
                .transfer
                .as_ref()
                .is_some_and(|transfer| transfer.focus.focus_handle(cx).is_focused(window))
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.alt && key == "n" && !self.folder_picker && !self.archived {
            cx.stop_propagation();
            self.new_session(window, cx);
            return;
        }
        if key == "enter" && (modifiers.control || modifiers.platform) {
            self.ask_ai(cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.page.is_some()
            && (key == "escape"
                || (!event.keystroke.modifiers.alt
                    && matches!(key, "left" | "backspace")
                    && self.query.is_empty()))
        {
            self.page = None;
            self.reset(window, cx);
            cx.stop_propagation();
            return;
        }
        if !modifiers.alt && !matches!(key, "up" | "down" | "home" | "end" | "enter" | "right") {
            return;
        }
        let rows = self.rows(self.desktop.read(cx));
        if rows.is_empty() {
            return;
        }
        let first = usize::from(matches!(rows.first(), Some(Row::AiHeading)));
        let index = self.index.clamp(first, rows.len() - 1);
        let action = if event.keystroke.modifiers.alt {
            match key {
                "w" => RowAction::Close,
                "r" => RowAction::Rename,
                "a" => RowAction::Archive,
                "backspace" => RowAction::Delete,
                _ => return,
            }
        } else {
            match key {
                "up" | "down" | "home" | "end" => {
                    self.keyboard_navigation = true;
                    self.index = match key {
                        "up" if index == first => rows.len() - 1,
                        "up" => index - 1,
                        "home" => first,
                        "end" => rows.len() - 1,
                        _ if index + 1 == rows.len() => first,
                        _ => index + 1,
                    };
                    self.scroll.scroll_to_item(self.index);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "enter" => RowAction::Open,
                "right" if self.query.is_empty() && matches!(rows[index], Row::Folder { .. }) => {
                    RowAction::Open
                }
                _ => return,
            }
        };
        if matches!(action, RowAction::Open) || matches!(rows[index], Row::Session { .. }) {
            cx.stop_propagation();
            self.run(rows[index].clone(), action, None, window, cx);
        }
    }
}

impl Render for SessionSwitcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl SessionSwitcher {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let transfer_ready = self.transfer_ready(cx);
        let app = self.desktop.read(cx);
        let p = app.palette;
        let rows = self.rows(app);
        let earlier = self.page.as_ref().and_then(|_| rows.iter().position(|row| {
            matches!(row, Row::Session { entry, .. } if entry.closed && entry.snippet.is_none())
        }));
        let first = usize::from(matches!(rows.first(), Some(Row::AiHeading)));
        let index = self.index.clamp(first, rows.len().saturating_sub(1));
        if app.panel_ui.overlay_input_scheduled {
            app.panel_ui.capture_switcher_index.set(Some(index));
        }
        let ai_note = app
            .panel_ui
            .ai_search
            .as_ref()
            .and_then(|ai| match ai.result.as_ref()? {
                Err(error) => Some(error.clone()),
                Ok(hits) if hits.is_empty() => Some(tr("No session fits").to_owned()),
                _ => None,
            });
        let indexing = app.panel_ui.search.as_ref().is_some_and(|search| {
            self.offers_ai()
                && search.query == self.query
                && search.cwd == self.page
                && search.indexing
                && search.hits.is_empty()
        });
        let archived_count = app.store.past_for_active_account().filter(|s| s.archived).count();
        let writable = app.stress.is_none() && app.store.connected();
        let font = app.panel_ui.preferences.app_font();
        let home = app.store.home.clone();
        let ui_size = app.text_scale.size(TypeRole::Ui) / 0.9;
        let meta_size = app.text_scale.size(TypeRole::Meta);
        let caption_size = app.text_scale.size(TypeRole::Caption);
        let muted = p.appearance.color("--faint").unwrap_or(p.muted);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let pressed = || {
            ButtonCustomVariant::new(cx)
                .color(p.fill)
                .foreground(p.on_fill)
                .hover(p.fill)
                .active(p.fill)
        };
        let kbd = move |text: &'static str| {
            div()
                .flex_none()
                .px(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(p.line)
                .text_size(caption_size)
                .font_family(if text.contains('⌫') { "DejaVu Sans" } else { CODE_FONT })
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .bg(p.surface)
                .text_color(p.ink)
                .child(text)
        };
        div()
            .id("session-switcher")
            .key_context("SessionSwitcher")
            .role(Role::Group)
            .aria_label(tr("Sessions"))
            .bg(p.surface)
            .rounded(px(14.))
            .overflow_hidden()
            .font_family(font)
            .on_action(|_: &super::menus::ShowPalette, window, cx| {
                window.close_dialog(cx);
                cx.stop_propagation();
            })
            .on_action(cx.listener(|view, action: &Enter, window, cx| {
                if action.shift {
                    return;
                }
                cx.stop_propagation();
                if view.editing.is_some() {
                    return;
                }
                if action.secondary {
                    view.ask_ai(cx);
                    return;
                }
                let rows = view.rows(view.desktop.read(cx));
                let first = usize::from(matches!(rows.first(), Some(Row::AiHeading)));
                if !rows.is_empty() {
                    let index = view.index.clamp(first, rows.len() - 1);
                    view.run(rows[index].clone(), RowAction::Open, None, window, cx);
                }
            }))
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(16.))
                    .pr(px(10.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(p.soft)
                    .when(self.transfer.is_some(), |bar| {
                        // Web `.crumb`: meta text, muted on soft, 6px corners, 2px 8px.
                        bar.child(
                            div()
                                .flex_none()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(6.))
                                .bg(p.soft)
                                .text_size(meta_size)
                                .text_color(p.muted)
                                .child(tr("Take to a new session")),
                        )
                    })
                    .child(
                        Styled::h(Input::new(&self.input).appearance(false), px(36.))
                            .p_0()
                            .text_size(px(16.))
                            .flex_1()
                            .min_w_0()
                            .aria_label(if self.folder_picker { tr("Search folders") } else { tr("Search sessions") }),
                    )
                    .when(self.folder_picker && self.transfer.is_none(), |bar| bar.child(
                        Button::new("browse-folders").cursor_pointer().ghost().small().label(tr("Browse…"))
                            .disabled(!writable)
                            .on_click(cx.listener(|view, _, window, cx| {
                                window.close_dialog(cx);
                                view.desktop.update(cx, |app, cx| app.new_session(window, cx));
                            }))))
                    .when(!self.folder_picker && self.page.is_none() && !self.archived, |bar| {
                        bar.child(
                            Button::new("switcher-folders").cursor_pointer()
                                .small()
                                .ghost()
                                .text_size(caption_size)
                                .font_weight(gpui::FontWeight::NORMAL)
                                .rounded(px(8.))
                                .when(self.grouped, |b| b.custom(pressed()).bg(p.fill))
                                .icon(IconName::Folder)
                                .label(tr("Folders"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.grouped = !view.grouped;
                                    view.desktop.update(cx, |app, _| {
                                        app.panel_ui.preferences.palette_grouped =
                                            Some(view.grouped);
                                        app.save_native_preferences();
                                    });
                                    view.index = 0;
                                    view.input.focus_handle(cx).focus(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("switcher-new").cursor_pointer()
                                .small()
                                .ghost()
                                .h(px(26.))
                                .rounded_full()
                                .border_1()
                                .border_color(p.line)
                                .text_size(caption_size)
                                .font_weight(gpui::FontWeight::NORMAL)
                                .text_color(p.muted)
                                .icon(IconName::Plus)
                                .label(tr("New"))
                                .disabled(!writable)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    window.close_dialog(cx);
                                    view.desktop
                                        .update(cx, |app, cx| app.new_session(window, cx));
                                })),
                        )
                    })
                    .when(
                        !self.folder_picker && self.page.is_none() && (archived_count > 0 || self.archived),
                        |bar| {
                            bar.child(
                                Button::new("switcher-archive").cursor_pointer()
                                    .small()
                                    .ghost()
                                    .h(px(26.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(p.line)
                                    .text_size(caption_size)
                                    .font_weight(gpui::FontWeight::NORMAL)
                                    .text_color(if self.archived { p.on_fill } else { p.muted })
                                    .icon(chrome_icon(IconName::Archive))
                                    .accessibility_label(trf(
                                        "Archived sessions, {count}", &[("count", &archived_count)],
                                    ))
                                    .when(self.archived, |b| {
                                        b.custom(pressed()).bg(p.fill).border_color(p.fill)
                                    })
                                    .child(tr("Archived"))
                                    .child(
                                        div()
                                            .text_color(if self.archived {
                                                p.on_fill.opacity(0.6)
                                            } else {
                                                muted
                                            })
                                            .child(archived_count.to_string()),
                                    )
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.archived = !view.archived;
                                        view.reset(window, cx);
                                    })),
                            )
                        },
                    )
                    .child(
                        Button::new("switcher-escape").cursor_pointer()
                            .small()
                            .ghost()
                            .child(kbd("esc"))
                            .accessibility_label(tr("Close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
            .children(self.transfer.as_ref().map(|transfer| {
                // Web `.pal-transfer`: 10px gaps, 12px 16px padding, soft bottom edge.
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.soft)
                    .child(kit::labeled(
                        tr("Focus for the new session"),
                        kit::text_area(&transfer.focus, tr("Focus for the new session"), false, p, window, cx)
                            .min_h(px(64.))
                            .max_h(px(160.)),
                        p,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .min_w_0()
                            .text_size(meta_size)
                            .text_color(p.muted)
                            .child(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .children(transfer.folder.as_ref().map(|_| tr("Folder")))
                                    .children(transfer.folder.as_ref().map(|folder| {
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(CODE_FONT)
                                            .text_color(p.ink)
                                            .child(path_label(folder, &home))
                                    })),
                            )
                            .child(
                                kit::primary_button("handoff-open", tr("Write handoff and open session"), p, cx)
                                    .flex_none()
                                    .h(px(34.))
                                    .px(px(14.))
                                    .kit_disabled(!transfer_ready)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.send_transfer(window, cx)
                                    })),
                            ),
                    )
            }))
            .children(self.page.as_ref().map(|page| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(6.))
                    .child(
                        Button::new("switcher-back").cursor_pointer()
                            .small()
                            .ghost()
                            .icon(IconName::ChevronLeft)
                            .accessibility_label(tr("Back"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.page = None;
                                view.reset(window, cx);
                            })),
                    )
                    .child(basename(page).to_owned())
                    .child(
                        div()
                            .font_family(CODE_FONT)
                            .text_color(p.muted)
                            .text_size(meta_size)
                            .child(path_label(page, &home)),
                    )
            }))
            .child({
                let list = div()
                    .id("switcher-rows")
                    .role(Role::ListBox)
                    .aria_label(self.page.as_ref().map_or_else(
                        || tr("Sessions").to_owned(),
                        |folder| trf("Sessions in {folder}", &[("folder", &basename(folder))]),
                    ))
                    // A fixed height keeps the centred dialog still while results filter; the transfer form takes its room.
                    .h(switcher_list_height(window.viewport_size().height, self.transfer.is_some()))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(8.))
                    .py(px(7.))
                    .when(rows.is_empty(), |list| {
                        list.child(
                            div()
                                .p(px(10.))
                                .text_color(p.muted)
                                .child(if self.archived {
                                    tr("No archived sessions")
                                } else {
                                    tr("Nothing matches")
                                }),
                        )
                    });
                div().relative().child({
                    let render = move |view: &Self, i: usize, row: Row, cx: &Context<Self>| {
                        let app = view.desktop.read(cx);
                        let home = &app.store.home;
                        if matches!(row, Row::AiHeading) {
                            return div()
                                .id(("switcher-heading", i))
                                .role(Role::Heading)
                                .aria_label(tr("AI picks"))
                                .px(px(12.))
                                .py(px(4.))
                                .text_size(meta_size)
                                .text_color(p.muted)
                                .child(tr("AI picks"))
                                .into_any_element();
                        }
                        let selected = i == index;
                        let pick = row.clone();
                        let name = match &row {
                            Row::Folder { path, count, .. } => {
                                trf("{folder}, {count} sessions", &[("folder", &basename(path)), ("count", &count)])
                            }
                            Row::Session { entry, .. } => {
                                let status = if entry.closed {
                                    tr("Closed")
                                } else {
                                    crate::state::dock_status(&entry.state)
                                };
                                format!("{}, {status}", entry.name)
                            }
                            Row::Start(path) => trf("New session in {folder}", &[("folder", &basename(path))]),
                            Row::Pick { path, name, count, .. } => {
                                trf("{name}, {path}, {count} sessions", &[("name", &name), ("path", &path_label(path, &home)), ("count", &count)])
                            }
                            Row::BackToStart => tr("Back to Start").to_owned(),
                            Row::Setting(field) => format!("{} · {} › {}", tr(field.label), field.pane.title(), field.pane.tab_title()),
                            Row::New => tr("New session").to_owned(),
                            Row::Ai(label) => label.clone(),
                            Row::AiHeading => unreachable!(),
                        };
                        let line = div()
                            .id(("switcher-row", i))
                            .role(Role::ListBoxOption)
                            .aria_label(name)
                            .aria_selected(selected)
                            .focusable()
                            .tab_stop(false)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(12.))
                            .w_full()
                            .min_h(px(40.))
                            .border_1()
                            .border_color(p.line.opacity(0.))
                            .rounded(px(9.))
                            .text_size(ui_size)
                            .cursor_pointer()
                            .when(selected, |line| line.bg(p.soft))
                            .when(selected && view.keyboard_navigation, |line| {
                                line.border_color(p.accent)
                            })
                            .on_mouse_move(cx.listener(move |view, _, _, cx| {
                                if view.index != i || view.keyboard_navigation {
                                    view.index = i;
                                    view.keyboard_navigation = false;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |view, event, window, cx| {
                                view.run(pick.clone(), RowAction::Open, Some(event), window, cx)
                            }));
                        let color_path = match &row {
                            Row::Folder { path, .. } => Some(path.clone()),
                            _ => None,
                        };
                        let section = match &row {
                            Row::Pick { section, .. } => *section,
                            _ => None,
                        };
                        let line = match row {
                            Row::Folder {
                                path,
                                count,
                                opened,
                            } => {
                                let tint = app.folder_color(&path).unwrap_or(muted);
                                let create = path.clone();
                                let enter = path.clone();
                                line.child(
                                    Button::new(("fold", i)).cursor_pointer()
                                        .xsmall()
                                        .ghost()
                                        .icon(chrome_icon(IconName::Folder).text_color(tint))
                                        .accessibility_label(if opened {
                                            tr("Collapse folder")
                                        } else {
                                            tr("Expand folder")
                                        })
                                        .disabled(!view.query.is_empty())
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            cx.stop_propagation();
                                            if !view.collapsed.remove(&path) {
                                                view.collapsed.insert(path.clone());
                                            }
                                            view.desktop.update(cx, |app, _| {
                                                app.panel_ui.preferences.palette_collapsed =
                                                    view.collapsed.iter().cloned().collect();
                                                app.save_native_preferences();
                                            });
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(app.text_scale.size(TypeRole::Body) / 0.9)
                                        .child(basename(&create).to_owned()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(CODE_FONT)
                                        .text_size(meta_size)
                                        .text_color(p.muted)
                                        .child(path_label(&create, &home)),
                                )
                                .child(div().text_size(meta_size).text_color(muted).child(trf(
                                    if count == 1 { "{n} session" } else { "{n} sessions" }, &[("n", &count)],
                                )))
                                .when(selected, |line| {
                                    line.child(
                                        Button::new(("new-here", i)).cursor_pointer()
                                            .xsmall()
                                            .ghost()
                                            .h(px(26.))
                                            .px(px(9.))
                                            .rounded(px(7.))
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.line)
                                            .text_size(meta_size)
                                            .icon(IconName::Plus)
                                            .label(tr("New"))
                                            .disabled(!writable)
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                cx.stop_propagation();
                                                view.run(
                                                    Row::Start(create.clone()),
                                                    RowAction::Open,
                                                    None,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(kbd("↵"))
                                })
                                .child(
                                    Button::new(("enter-folder", i)).cursor_pointer()
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::ChevronRight)
                                        .accessibility_label(tr("Show sessions in folder"))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            cx.stop_propagation();
                                            view.open_folder(enter.clone(), window, cx);
                                        })),
                                )
                            }
                            Row::Session { entry, nested } => {
                                let current = app.is_selected(&entry.id);
                                let icon = if entry.closed {
                                    div().flex_none().text_color(muted).child(
                                        chrome_icon(IconName::Clock)
                                            .with_size(gpui_component::Size::Size(px(12.))),
                                    )
                                } else if current
                                    || entry.background
                                    || matches!(
                                        entry.state,
                                        DockState::Working | DockState::Waiting
                                    )
                                {
                                    chrome_led(16.)
                                } else {
                                    div()
                                        .mx(px(2.5))
                                        .flex_none()
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(p.line2)
                                };
                                let side = if current {
                                    "current".to_owned()
                                } else if entry.state == DockState::Waiting {
                                    tr("needs approval").to_owned()
                                } else if entry.state == DockState::Working {
                                    String::new()
                                } else {
                                    relative_session_time(entry.updated_at, now)
                                };
                                let meta = entry.branch.clone().unwrap_or_else(|| {
                                    if nested || view.page.is_some() {
                                        String::new()
                                    } else {
                                        path_label(&entry.folder, &home)
                                    }
                                });
                                let actions = [
                                    (tr("Close (alt W)"), IconName::Close, RowAction::Close),
                                    (tr("Rename (alt R)"), IconName::Pencil, RowAction::Rename),
                                    (
                                        if entry.archived {
                                            tr("Unarchive (alt A)")
                                        } else {
                                            tr("Archive (alt A)")
                                        },
                                        IconName::Archive,
                                        RowAction::Archive,
                                    ),
                                    (tr("Delete (alt Backspace)"), IconName::Trash, RowAction::Delete),
                                ];
                                let renaming = view.editing.as_ref().filter(|(id, _, _)| *id == entry.id);
                                let spacer = renaming.is_none();
                                line.when(nested, |line| line.pl(px(40.)).min_h(px(36.)))
                                    .when((view.grouped || view.page.is_some()) && !view.archived, |line| {
                                        // Keep the same 20px arrow slot and 8px gap as the folder row.
                                        line.pr(px(40.))
                                    })
                                    .when(entry.snippet.is_some(), |line| {
                                        line.flex_wrap().py(px(5.))
                                    })
                                    .child(icon)
                                    .child(match renaming {
                                        Some((_, _, input)) => div()
                                            .id("rename-session")
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(input).small().aria_label(tr("Session name")))
                                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .into_any_element(),
                                        None => div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(ui_size)
                                            .font_weight(gpui::FontWeight::NORMAL)
                                            .child(entry.name.clone())
                                            .into_any_element(),
                                    })
                                    .when(entry.codex, |line| {
                                        line.child(
                                            div()
                                                .flex_none()
                                                .px(px(4.))
                                                .rounded(px(4.))
                                                .bg(p.hover)
                                                .text_size(caption_size)
                                                .text_color(p.muted)
                                                .child("Codex"),
                                        )
                                    })
                                    .when(!meta.is_empty(), |line| {
                                        line.child(
                                            div()
                                                .min_w_0()
                                                .max_w(px(128.))
                                                .truncate()
                                                .font_family(CODE_FONT)
                                                .text_size(meta_size)
                                                .text_color(p.muted)
                                                .child(meta),
                                        )
                                    })
                                    .when(spacer, |line| line.child(div().flex_1()))
                                    .when(!selected && !side.is_empty(), |line| {
                                        line.child(
                                            div()
                                                .flex_none()
                                                .min_w(px(48.))
                                                .text_right()
                                                .when(current, |badge| {
                                                    badge
                                                        .px(px(8.))
                                                        .rounded_full()
                                                        .bg(p.surface)
                                                        .border_1()
                                                        .border_color(p.line)
                                                })
                                                .text_size(if current {
                                                    caption_size
                                                } else {
                                                    meta_size
                                                })
                                                .text_color(if entry.state == DockState::Waiting {
                                                    p.accent
                                                } else {
                                                    muted
                                                })
                                                .child(side),
                                        )
                                    })
                                    .children(selected.then(|| {
                                        div().flex_none().flex().gap(px(1.)).children(
                                            actions
                                                .into_iter()
                                                .filter(|(_, _, action)| {
                                                    !matches!(action, RowAction::Close)
                                                        || !entry.closed
                                                })
                                                .map(|(label, icon, action)| {
                                                    let entry = entry.clone();
                                                    Button::new(label).cursor_pointer()
                                                        .xsmall()
                                                        .ghost()
                                                        .size(px(28.))
                                                        .text_color(p.muted)
                                                        .icon(chrome_icon(icon))
                                                        .tooltip(label)
                                                        .accessibility_label(label)
                                                        .disabled(!writable)
                                                        .on_click(cx.listener(
                                                            move |view, _, window, cx| {
                                                                cx.stop_propagation();
                                                                view.run(
                                                                    Row::Session {
                                                                        entry: entry.clone(),
                                                                        nested,
                                                                    },
                                                                    action,
                                                                    None,
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                }),
                                        )
                                    }))
                                    .when(selected, |line| line.child(kbd("↵")))
                                    .children(entry.snippet.as_deref().map(|text| {
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .ml(px(20.))
                                            .truncate()
                                            .text_size(meta_size)
                                            .text_color(p.muted)
                                            .child(snippet(text, p))
                                    }))
                            }
                            Row::Start(path) if view.folder_picker => line
                                .child(chrome_icon(IconName::Folder))
                                .child(div().flex_none().child(basename(&path).to_owned()))
                                .child(div().flex_1().truncate().font_family(CODE_FONT).text_size(meta_size)
                                    .text_color(p.muted).child(path_label(&path, &home))),
                            Row::Start(path) => line
                                .child(chrome_icon(IconName::Plus))
                                .child(trf("New session in {folder}", &[("folder", &basename(&path))])),
                            Row::Pick { path, name, branch, count, section } => {
                                let tint = app.folder_color(&path).unwrap_or(p.muted);
                                let again = Row::Pick { path: path.clone(), name: name.clone(), branch: branch.clone(), count, section };
                                line.child(chrome_icon(IconName::Folder).text_color(tint))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(app.text_scale.size(TypeRole::Body) / 0.9)
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(CODE_FONT)
                                            .text_size(meta_size)
                                            .text_color(p.muted)
                                            .child(path_label(&path, &home)),
                                    )
                                    .children(branch.map(|branch| {
                                        div()
                                            .flex_none()
                                            .max_w(px(160.))
                                            .truncate()
                                            .font_family(CODE_FONT)
                                            .text_size(meta_size)
                                            .text_color(muted)
                                            .child(branch)
                                    }))
                                    .when(count > 0, |line| {
                                        line.child(div().flex_none().text_size(meta_size).text_color(muted).child(
                                            trf(if count == 1 { "{n} session" } else { "{n} sessions" }, &[("n", &count)]),
                                        ))
                                    })
                                    .when(selected && count > 0, |line| {
                                        line.child(
                                            Button::new(("pick-new", i)).cursor_pointer()
                                                .xsmall()
                                                .ghost()
                                                .h(px(26.))
                                                .px(px(9.))
                                                .rounded(px(7.))
                                                .bg(p.surface)
                                                .border_1()
                                                .border_color(p.line)
                                                .text_size(meta_size)
                                                .text_color(p.muted)
                                                .icon(IconName::Plus)
                                                .label(tr("New"))
                                                .on_click(cx.listener(move |view, _, window, cx| {
                                                    cx.stop_propagation();
                                                    view.run(again.clone(), RowAction::Open, None, window, cx);
                                                })),
                                        )
                                    })
                                    .when(selected, |line| line.child(kbd("↵")))
                            }
                            Row::BackToStart => line
                                .child(chrome_icon(IconName::ChevronLeft))
                                .child(tr("Back to Start")),
                            Row::Setting(field) => line
                                .child(chrome_icon(IconName::Settings).text_color(p.muted))
                                .child(div().flex_1().min_w_0().truncate()
                                    .child(format!("{} · {} › {}", tr(field.label), field.pane.title(), field.pane.tab_title())))
                                .when(selected, |line| line.child(kbd("↵"))),
                            Row::New => line
                                .child(chrome_icon(IconName::Plus).text_color(p.muted))
                                .child(
                                    div().flex_1().min_w_0().truncate().text_color(p.muted).child(
                                        if view.query.is_empty() {
                                            tr("New session").to_owned()
                                        } else {
                                            trf("New session “{query}”", &[("query", &view.query)])
                                        },
                                    ),
                                )
                                .child(kbd("alt"))
                                .child(kbd("N")),
                            Row::Ai(label) => line
                                .child(chrome_icon(IconName::Sparkles))
                                .child(div().flex_1().min_w_0().truncate().child(label))
                                .child(kbd("ctrl").mr(px(3.)))
                                .child(kbd("↵")),
                            Row::AiHeading => unreachable!(),
                        };
                        let line = if let Some(path) = color_path {
                            line.context_menu(Desktop::folder_color_menu(
                                path,
                                view.desktop.downgrade(),
                            ))
                            .into_any_element()
                        } else {
                            line.into_any_element()
                        };
                        if let Some(section) = section {
                            // Web `.pg3`: caption, faint, 10px 12px 4px.
                            div().child(div().id(("pick-heading", i)).role(Role::Heading)
                                .px(px(12.)).pt(px(10.)).pb(px(4.))
                                .text_size(caption_size).text_color(muted).child(section))
                                .child(line).into_any_element()
                        } else if earlier == Some(i) {
                            div().child(div().id("earlier-heading").role(Role::Heading)
                                .px(px(12.)).pt(px(8.)).pb(px(4.))
                                .text_size(caption_size).text_color(muted).child(tr("Earlier")))
                                .child(line).into_any_element()
                        } else {
                            line
                        }
                    };
                    // Keep one scroll target per row, but only build visible controls. Headings,
                    // wrapped results and the accessibility tree need the original layout.
                    let lazy = rows.len() > 14 && !window.is_a11y_active();
                    list.children(
                        rows.into_iter().enumerate().map(|(i, row)| {
                            let height = match &row {
                                Row::Session { entry, nested } if lazy && earlier != Some(i)
                                    && entry.snippet.is_none() && self.editing.is_none() => {
                                    if *nested { 36. } else { 40. }
                                }
                                Row::Folder { path, .. } if lazy && basename(path).len() <= 20
                                    && !basename(path).contains(['\n', '\r'])
                                    && window.viewport_size().width >= px(632.) => 40.,
                                _ => return render(self, i, row, cx),
                            };
                            let view = cx.entity();
                            gpui::canvas(
                                move |bounds, window, cx| {
                                    if !bounds.intersects(&window.content_mask().bounds) {
                                        return None;
                                    }
                                    let mut line = view.update(cx, |view, cx| {
                                        crate::display_time::render(window, cx, |_, cx| render(view, i, row, cx))
                                    });
                                    line.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                                    Some(line)
                                },
                                |_, line, window, cx| {
                                    if let Some(mut line) = line {
                                        line.paint(window, cx);
                                    }
                                },
                            ).w_full().h(px(height)).into_any_element()
                        }),
                    )
                }).child(Desktop::overlay_list_fade(self.scroll.clone(), p.surface, 28.))
            })
            .children(ai_note.map(|note| {
                div()
                    .id("ai-search-note")
                    .role(Role::Status)
                    .aria_label(note.clone())
                    .px(px(12.))
                    .py(px(4.))
                    .text_size(meta_size)
                    .text_color(p.muted)
                    .child(note)
            }))
            .when(indexing, |view| {
                view.child(
                    div()
                        .px(px(12.))
                        .pb(px(5.))
                        .text_size(meta_size)
                        .text_color(p.muted)
                        .child(tr("Indexing past conversations…")),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .w_full()
                    .gap(px(8.))
                    .px(px(13.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .text_color(p.muted)
                    .text_size(meta_size)
                    .children(
                        if self.transfer.is_some() {
                            vec![("↑↓", "pick"), ("↵", "start"), ("esc", "close")]
                        } else {
                            [
                                ("↵", "open"),
                                ("alt W", "close"),
                                ("alt R", "rename"),
                                (
                                    "alt A",
                                    if self.archived {
                                        "unarchive"
                                    } else {
                                        "archive"
                                    },
                                ),
                                ("alt ⌫", "delete"),
                            ]
                            .into_iter()
                            .filter(|(_, label)| !self.folder_picker || *label == "open")
                            .collect()
                        }
                        .into_iter()
                        .map(|(key, label)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .mr(px(2.))
                                .child(kbd(key))
                                .child(tr(label))
                        }),
                    ),
            )
    }
}

pub(super) fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let categories = CodePointMapData::<GeneralCategory>::new();
    DecomposingNormalizerBorrowed::new_nfd()
        .normalize(text)
        .chars()
        .filter(|&ch| !GeneralCategoryGroup::Mark.contains(categories.get(ch)))
        .flat_map(char::to_lowercase)
        .collect()
}

fn snippet(text: &str, palette: crate::theme::Palette) -> StyledText {
    let mut content = String::with_capacity(text.len());
    let mut highlights = Vec::new();
    for (index, part) in text.split('\u{2}').enumerate() {
        if index > 0
            && let Some((matched, rest)) = part.split_once('\u{3}')
        {
            let start = content.len();
            content.push_str(matched);
            highlights.push((
                start..content.len(),
                HighlightStyle {
                    color: Some(palette.ink),
                    background_color: Some(palette.amber.opacity(0.32)),
                    ..HighlightStyle::default()
                },
            ));
            content.push_str(rest);
        } else {
            content.extend(part.chars().filter(|&ch| ch != '\u{3}'));
        }
    }
    StyledText::new(content).with_highlights(highlights)
}

pub(super) fn clock(milliseconds: f64) -> Option<String> {
    local_time::clock(milliseconds)
}

pub(crate) fn relative_session_time(at: i64, now: i64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    let label = session_time_label(at, now);
    if minutes < 60 {
        crate::display_time::elapsed(at as f64, now as f64, 60_000.);
    } else if minutes <= 50 * 60 {
        let mut cursor = now;
        let end = at.saturating_add(3001 * 60_000);
        while cursor < end {
            let mut next = local_time::next_midnight(cursor).unwrap_or(end).min(end);
            if local_time::same_day(at as f64, cursor as f64) {
                let hours = (cursor - at) / 3_600_000;
                next = next.min(at.saturating_add((hours + 1) * 3_600_000));
            }
            if session_time_label(at, next) != label {
                crate::display_time::change_at(next as f64);
                break;
            }
            cursor = next;
        }
    }
    label
}

fn session_time_label(at: i64, now: i64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    match minutes {
        ..=0 => tr("now").to_owned(),
        1..=59 => format!("{minutes}m"),
        _ => {
            let at = local_time::month_day(at as f64);
            if minutes <= 25 * 60 && at == local_time::month_day(now as f64) {
                return format!("{}h", minutes / 60);
            }
            let local_hour = local_time::clock(now as f64)
                .and_then(|clock| clock.split_once(':')?.0.parse::<i64>().ok());
            if minutes <= 50 * 60
                && local_hour.is_some_and(|hour| {
                    at == local_time::month_day((now - (hour + 12) * 3_600_000) as f64)
                })
            {
                return tr("yesterday").to_owned();
            }
            at.unwrap_or_else(|| format!("{}d", minutes / 1440))
        }
    }
}

fn path_label(path: &str, home: &str) -> String {
    std::path::Path::new(path)
        .strip_prefix(home)
        .ok()
        .filter(|_| !home.is_empty())
        .map_or_else(
            || path.to_owned(),
            |tail| {
                if tail.as_os_str().is_empty() {
                    "~".to_owned()
                } else {
                    format!("~/{}", tail.display())
                }
            },
        )
}
