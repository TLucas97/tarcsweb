use crate::i18n::{tr, trf};
use super::settings::{MODES, menu_icon};
use crate::{
    protocol::{
        ClientMessage, LimitKey, MentionEntry, Mode, ServerMessage, SkillCatalog, SlashItem,
        Status,
    },
    shell::Desktop,
    theme::{CODE_FONT, TypeRole},
};
use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, AppContext as _, Context, Entity, EntityInputHandler as _, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, prelude::FluentBuilder as _,
    px, relative,
};
use gpui_component::input::{
    Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, RopeExt as _,
    TextareaState,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::{
    cell::Cell,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Picker {
    Add,
    Attach,
    Model,
    Mode,
    Mention,
    Reference,
    Slash,
    Skills,
    SkillsLibrary,
    Usage,
    Mcp,
    Shortcuts,
}

// Rows of the + menu, in the web `PlusMenu` order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AddRow {
    Attach,
    Voice,
    Commands,
    Skills,
    Mcp,
    Drawing,
    Mode,
    Usage,
    Shortcuts,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct SkillRef {
    pub(super) name: String,
    pub(super) path: String,
}

#[derive(Clone, PartialEq, Eq)]
struct Token {
    kind: Picker,
    range: Range<usize>,
    query: String,
    leading: bool,
    quoted: bool,
}

impl Token {
    fn at(editor: &TextareaState, slash_enabled: bool) -> Option<Self> {
        let selection = editor.selected_range();
        let caret = selection.start;
        if !selection.is_empty() || caret == 0 {
            return None;
        }
        let text = editor.text();
        let point = text.offset_to_point(caret);
        let line_start = caret - point.column;
        let mut start = line_start.max(caret.saturating_sub(4096));
        while start < caret && text.byte(start) & 0xc0 == 0x80 {
            start += 1;
        }
        let before = text.slice(start..caret).to_string();
        let is_boundary = |index| {
            if index == 0 && start != line_start {
                return false;
            }
            before[..index]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
        };
        let quoted = before
            .rfind("@\"")
            .filter(|&index| is_boundary(index) && !before[index + 2..].contains('"'));
        let last_word = before.rfind(char::is_whitespace).map_or(0, |at| {
            at + before[at..].chars().next().map_or(0, char::len_utf8)
        });
        let index = quoted.unwrap_or(last_word);
        if !is_boundary(index) {
            return None;
        }
        let first = before.as_bytes().get(index)?;
        let kind = match first {
            b'@' => Picker::Mention,
            b'/' if slash_enabled => Picker::Slash,
            _ => return None,
        };
        let query = &before[index + if quoted.is_some() { 2 } else { 1 }..];
        if (quoted.is_none() && query.contains('"'))
            || (kind == Picker::Slash && query.contains('/'))
        {
            return None;
        }
        let mut end = caret;
        for ch in text.slice(caret..).chars() {
            if end - caret >= 4096 || ch == '\n' || (quoted.is_none() && ch.is_whitespace()) {
                break;
            }
            end += ch.len_utf8();
            if quoted.is_some() && ch == '"' {
                break;
            }
        }
        if kind == Picker::Slash && text.slice(caret..end).chars().any(|c| c == '/') {
            return None;
        }
        let absolute = start + index;
        let leading =
            kind == Picker::Slash && text.slice(..absolute).chars().all(char::is_whitespace);
        Some(Self {
            kind,
            range: absolute..end,
            query: query.into(),
            leading,
            quoted: quoted.is_some(),
        })
    }
}

#[derive(Clone)]
enum Choice {
    Reference {
        path: String,
        folder: bool,
        drill: bool,
    },
    Command {
        name: String,
        app: bool,
        skill: Option<SkillRef>,
    },
}

struct Row {
    title: String,
    detail: String,
    choice: Choice,
    group: Option<&'static str>,
    hint: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
enum MentionQuery {
    Find(String),
    List(String),
}

impl MentionQuery {
    fn parse(query: &str) -> (Self, &str) {
        if query == "~" {
            (Self::List("~/".into()), "")
        } else if let Some((folder, filter)) = query.rsplit_once('/') {
            (Self::List(format!("{folder}/")), filter)
        } else if query.is_empty() {
            (Self::List(String::new()), "")
        } else {
            (Self::Find(query.into()), "")
        }
    }
}

#[derive(Clone)]
struct MentionResult {
    entries: Vec<MentionEntry>,
    abs: Option<String>,
    base: Option<String>,
    error: Option<String>,
    more: bool,
}

struct MentionLookup {
    query: MentionQuery,
    req: String,
    result: Option<MentionResult>,
}

const VIDEO_EXTS: [&str; 4] = ["mp4", "webm", "mov", "m4v"];

fn is_reference_video(entry: &MentionEntry) -> bool {
    !entry.dir && entry.name.rsplit_once('.').is_some_and(|(_, ext)| {
        VIDEO_EXTS.iter().any(|value| ext.eq_ignore_ascii_case(value))
    })
}

#[derive(Default)]
struct ReferenceVideos {
    requests: Vec<String>,
    entries: Vec<MentionEntry>,
}

#[derive(Default)]
pub(super) struct PickerState {
    open: Option<Picker>,
    opened: Option<Instant>,
    restore_focus: Option<FocusHandle>,
    from_add: bool,
    add_handoff: Option<(Instant, Option<usize>)>,
    token: Option<Token>,
    search: Option<Entity<InputState>>,
    reference_path: Option<Entity<InputState>>,
    references: Vec<String>,
    reference_videos: bool,
    video_search: Option<ReferenceVideos>,
    library: Option<AnyView>,
    // Focus target of the + , mode and model menus; rows move with `selected`.
    menu_focus: Option<FocusHandle>,
    pub(super) nav: bool,
    pub(super) hovered: Option<usize>,
    pub(super) row_highlight: Rc<Cell<Option<super::settings::RowHighlight>>>,
    pub(super) picked: Option<(usize, Instant)>,
    rows: Vec<Row>,
    selected: usize,
    pub(super) scroll: ScrollHandle,
    status: Option<String>,
    commands: Vec<SlashItem>,
    catalog: Option<(String, SkillCatalog)>,
    catalog_request: Option<(String, Instant)>,
    lookup: Option<MentionLookup>,
    folders: VecDeque<(String, MentionResult)>,
    debounce: Option<Task<()>>,
}

impl PickerState {
    pub(super) fn usage_is_open(&self) -> bool {
        self.open == Some(Picker::Usage)
    }

    pub(super) fn peek_usage(&mut self) {
        self.open = Some(Picker::Usage);
        self.opened = Some(Instant::now());
    }

    pub(super) fn is_closed(&self) -> bool {
        self.open.is_none()
    }

    pub(super) fn expands(&self) -> bool {
        self.open == Some(Picker::Add) || self.from_add
    }

    // A trigger shows the web's `[aria-expanded]` soft fill while its own picker is open.
    pub(super) fn opened_by(&self, picker: Picker) -> bool {
        self.open == Some(picker) && !self.from_add
    }

    // One highlighted row, as the web's gliding `.hl`: hover, then keyboard, then the checked row.
    pub(super) fn highlight(&self, checked: Option<usize>) -> Option<usize> {
        self.picked.map(|(index, _)| index)
            .or(self.hovered)
            .or(self.nav.then_some(self.selected))
            .or(checked)
    }

    pub(super) fn close(&mut self) {
        self.open = None;
        self.opened = None;
        self.restore_focus = None;
        self.from_add = false;
        self.add_handoff = None;
        self.token = None;
        self.search = None;
        self.reference_path = None;
        self.references.clear();
        self.reference_videos = false;
        self.video_search = None;
        self.library = None;
        self.menu_focus = None;
        self.nav = false;
        self.hovered = None;
        self.row_highlight.set(None);
        self.picked = None;
        self.rows.clear();
        self.status = None;
        self.selected = 0;
        self.lookup = None;
        self.folders.clear();
        self.debounce = None;
    }

    pub(super) fn disconnected(&mut self) {
        *self = Self::default();
    }

    pub(super) fn observe(&mut self, message: &ServerMessage, session: Option<&str>) -> bool {
        match message {
            ServerMessage::Commands {
                session_id,
                commands,
            } if Some(session_id.as_str()) == session => {
                if !commands.is_empty() || self.commands.is_empty() {
                    self.commands.clone_from(commands);
                }
                true
            }
            ServerMessage::Skills { catalog, .. } => {
                if let Some((id, _)) = self.catalog_request.take() {
                    self.catalog = Some((id, catalog.clone()));
                    true
                } else {
                    false
                }
            }
            ServerMessage::Mentions {
                req,
                entries,
                base,
                error,
                more,
                abs,
            } => {
                if let Some(search) = &mut self.video_search
                    && let Some(index) = search.requests.iter().position(|pending| pending == req)
                {
                    search.requests.remove(index);
                    search.entries.extend(entries.iter().filter(|entry| is_reference_video(entry)).cloned());
                    return true;
                }
                if let Some(lookup) = self.lookup.as_mut().filter(|lookup| lookup.req == *req) {
                    let result = MentionResult {
                        entries: entries.clone(),
                        abs: abs.clone(),
                        base: base.clone(),
                        error: error.clone(),
                        more: *more,
                    };
                    if let MentionQuery::List(path) = &lookup.query
                        && error.is_none()
                    {
                        self.folders.retain(|(folder, _)| folder != path);
                        self.folders.push_front((path.clone(), result.clone()));
                        self.folders.truncate(30);
                    }
                    lookup.result = Some(result);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

struct AppCommand {
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
    takes_name: bool,
}

const APP_COMMANDS: &[AppCommand] = &[
    AppCommand {
        name: "rc",
        aliases: &["remote-control"],
        description: "Toggle Remote Control",
        takes_name: false,
    },
    AppCommand {
        name: "model",
        aliases: &[],
        description: "Change model",
        takes_name: false,
    },
    AppCommand {
        name: "effort",
        aliases: &[],
        description: "Change effort",
        takes_name: false,
    },
    AppCommand {
        name: "mode",
        aliases: &[],
        description: "Change permission mode",
        takes_name: false,
    },
    AppCommand {
        name: "new",
        aliases: &["clear"],
        description: "Start a session in this folder",
        takes_name: false,
    },
    AppCommand {
        name: "rename",
        aliases: &[],
        description: "Rename this session",
        takes_name: true,
    },
    AppCommand {
        name: "handoff-now",
        aliases: &[],
        description: "Write a handoff, then compact",
        takes_name: false,
    },
    AppCommand {
        name: "reload",
        aliases: &["reload-plugins"],
        description: "Reload this session",
        takes_name: false,
    },
    AppCommand {
        name: "resume",
        aliases: &[],
        description: "Open another session",
        takes_name: false,
    },
    AppCommand {
        name: "mcp",
        aliases: &[],
        description: "Show MCP servers in the web client",
        takes_name: false,
    },
    AppCommand {
        name: "skills",
        aliases: &[],
        description: "Browse skills",
        takes_name: false,
    },
    AppCommand {
        name: "settings",
        aliases: &["config"],
        description: "Open settings",
        takes_name: false,
    },
    AppCommand {
        name: "close",
        aliases: &["exit", "quit"],
        description: "Close this session",
        takes_name: true,
    },
];

fn app_command(name: &str) -> Option<&'static AppCommand> {
    APP_COMMANDS
        .iter()
        .find(|c| c.name == name || c.aliases.contains(&name))
}

fn picker_status(status: &str) -> &str {
    const KEYS: &[&str] = &[
        "Could not search files", "No answer from the server", "Loading…", "Searching…",
        "Empty folder", "Nothing here matches", "No file or folder matches",
        "More results: type more to narrow them", "Loading skills…", "No command matches",
        "No matches",
    ];
    KEYS.iter().find(|&&key| key == status).map_or(status, |key| tr(key))
}

fn rank(name: &str, aliases: &[&str], detail: &str, query: &str) -> Option<u8> {
    let name = name.to_lowercase();
    let tail = name.split_once(':').map_or(name.as_str(), |(_, tail)| tail);
    if name == query || aliases.contains(&query) {
        Some(0)
    } else if name.starts_with(query) || tail.starts_with(query) {
        Some(1)
    } else if aliases.iter().any(|a| a.starts_with(query)) {
        Some(2)
    } else if name.contains(query) || aliases.iter().any(|a| a.contains(query)) {
        Some(3)
    } else if detail.to_lowercase().contains(query) {
        Some(4)
    } else {
        None
    }
}

impl Desktop {
    pub(crate) fn capture_composer_overlay(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let kind = match name {
            "composer:model" => Picker::Model,
            "composer:mode" => Picker::Mode,
            "composer:plus" => Picker::Add,
            _ => return,
        };
        self.toggle_composer_trigger(kind, window, cx);
    }

    pub(crate) fn has_open_composer_picker(&self) -> bool {
        self.composer_ui.picker.open.is_some()
    }

    pub(crate) fn composer_capture_state(&self) -> Option<&'static str> {
        Some(match self.composer_ui.picker.open? {
            Picker::Add => "composer:plus",
            Picker::Model => "composer:model",
            Picker::Mode => "composer:mode",
            Picker::Mention => "composer:@",
            Picker::Slash => "composer:/",
            _ => "composer:picker",
        })
    }

    pub(crate) fn dismiss_composer_overlay(&mut self, cx: &mut Context<Self>) {
        self.close_composer_picker(cx);
    }
    fn load_composer_skills(&mut self) {
        let Some(session_id) = self.store.current.clone() else {
            return;
        };
        let picker = &self.composer_ui.picker;
        if picker
            .catalog
            .as_ref()
            .is_some_and(|(id, _)| *id == session_id)
            || picker
                .catalog_request
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        if self.request(ClientMessage::SkillsLoad {
            session_id: Some(session_id.clone()),
        }) {
            self.composer_ui.picker.catalog_request = Some((session_id, Instant::now()));
        }
    }

    pub(super) fn toggle_composer_picker(
        &mut self,
        kind: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.composer_ui.picker.open;
        let toggle = open == Some(kind) && self.composer_ui.picker.token.is_none()
            || kind == Picker::Add && open == Some(Picker::SkillsLibrary) && self.composer_ui.picker.from_add;
        let from_add = self.composer_ui.picker.open == Some(Picker::Add) && kind != Picker::Add;
        let add_highlight = self.composer_ui.picker.highlight(None);
        let restore_focus = if from_add {
            self.composer_ui.picker.restore_focus.clone()
        } else {
            window.focused(cx)
        };
        self.composer_ui.picker.close();
        if open == Some(Picker::Usage) || kind == Picker::Usage {
            self.clear_usage_expansions();
        }
        if !toggle && self.can_write() {
            self.close_chrome_menu(window, cx);
            self.close_project_commands();
            self.close_heads_up_stack(cx);
            self.close_conversation_find(window, cx);
            self.composer_ui.picker.open = Some(kind);
            self.composer_ui.picker.opened = Some(Instant::now());
            self.composer_ui.picker.restore_focus = restore_focus;
            self.composer_ui.picker.from_add = from_add;
            self.composer_ui.picker.add_handoff = from_add.then(|| (Instant::now(), add_highlight));
            if kind == Picker::Model
                && let Some(session) = self.store.selected()
            {
                let session_id = session.id.clone();
                self.load_composer_models(session.provider.clone());
                self.request(ClientMessage::CodexAgentFast {
                    session_id: Some(session_id),
                });
            }
            if kind == Picker::Mcp {
                self.open_composer_mcp();
            }
            if kind == Picker::Reference {
                let path = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Folder path")));
                cx.subscribe_in(&path, window, |app, path, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        app.load_reference_folder(path.read(cx).value().to_string(), window, cx);
                    }
                }).detach();
                let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Filter (start with . for hidden files)")));
                cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) { cx.notify(); }
                }).detach();
                self.composer_ui.picker.reference_path = Some(path);
                self.composer_ui.picker.search = Some(filter);
                self.load_reference_folder(String::new(), window, cx);
            }
            if matches!(kind, Picker::Add | Picker::Attach | Picker::Mode | Picker::Model) {
                // The web focuses the checked (or first) row, so arrows work at once.
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                self.composer_ui.picker.menu_focus = Some(focus);
                self.composer_ui.picker.selected = if kind == Picker::Mode {
                    self.composer_mode_index().unwrap_or(0)
                } else {
                    0
                };
            }
            if matches!(
                kind,
                Picker::Slash | Picker::Skills | Picker::Model | Picker::Mcp
            ) {
                let search = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(match kind {
                        Picker::Slash => tr("Search commands and skills"),
                        Picker::Skills => tr("Search skills"),
                        Picker::Model => tr("Search models"),
                        _ => tr("Search by name or source"),
                    })
                });
                cx.subscribe_in(&search, window, |app, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        if app.composer_ui.picker.open == Some(Picker::Model) {
                            app.reset_composer_model_cursor();
                        }
                        app.refresh_typed_picker(window, cx);
                        cx.notify();
                    }
                })
                .detach();
                if kind != Picker::Model {
                    search.update(cx, |search, cx| search.focus(window, cx));
                }
                self.composer_ui.picker.search = Some(search);
                self.refresh_typed_picker(window, cx);
            }
        } else if toggle && let Some(focus) = restore_focus {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn close_composer_picker(&mut self, cx: &mut Context<Self>) -> bool {
        if self.composer_ui.picker.is_closed() {
            return false;
        }
        if self.composer_ui.picker.open == Some(Picker::Usage) {
            self.clear_usage_expansions();
        }
        self.composer_ui.picker.close();
        cx.notify();
        true
    }

    // Closes a menu and puts focus back on the button that opened it, as the web popovers do.
    pub(crate) fn dismiss_composer_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = self
            .composer_ui
            .restore_trigger
            .take()
            .or_else(|| self.composer_ui.picker.restore_focus.clone());
        self.close_composer_picker(cx);
        match restore {
            Some(focus) => focus.focus(window, cx),
            None => self.focus_composer(window, cx),
        }
    }

    pub(crate) fn show_composer_skills_library(
        &mut self,
        library: AnyView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.toggle_composer_picker(Picker::SkillsLibrary, window, cx);
        if self.composer_ui.picker.open != Some(Picker::SkillsLibrary) {
            return false;
        }
        self.composer_ui.picker.library = Some(library);
        self.composer_ui.restore_trigger = Some(self.composer_triggers.add.clone());
        true
    }

    fn add_rows(&self) -> Vec<AddRow> {
        let session = self.store.selected();
        let caps = |test: fn(&crate::protocol::SessionSummary) -> bool| session.is_some_and(test);
        let mut rows = vec![AddRow::Attach];
        if self.show_mic() {
            rows.push(AddRow::Voice);
        }
        if caps(|s| s.caps.slash) {
            rows.push(AddRow::Commands);
        }
        rows.push(AddRow::Skills);
        if caps(|s| s.caps.mcp_menu && (s.mcp_count.is_some() || !s.mcp.is_empty())) {
            rows.push(AddRow::Mcp);
        }
        if session.is_some() {
            rows.push(AddRow::Drawing);
        }
        rows.extend([AddRow::Mode, AddRow::Usage, AddRow::Shortcuts]);
        rows
    }

    fn run_add_row(&mut self, row: AddRow, window: &mut Window, cx: &mut Context<Self>) {
        let child = match row {
            AddRow::Attach => Picker::Attach,
            AddRow::Voice => {
                if self.mic_enabled() {
                    self.close_composer_picker(cx);
                    self.toggle_dictation(window, cx);
                }
                return;
            }
            AddRow::Commands => Picker::Slash,
            AddRow::Skills => return self.open_skills_library(window, cx),
            AddRow::Mcp => Picker::Mcp,
            AddRow::Drawing => {
                self.dismiss_composer_menu(window, cx);
                self.open_drawing_board(window, cx);
                return;
            }
            AddRow::Mode => Picker::Mode,
            AddRow::Usage => return self.click_composer_usage(window, cx),
            AddRow::Shortcuts => Picker::Shortcuts,
        };
        self.toggle_composer_picker(child, window, cx);
    }

    fn add_row_view(&self, row: AddRow) -> (gpui_component::Icon, &'static str, Option<AnyElement>) {
        let p = self.palette;
        let session = self.store.selected();
        let side = |color: gpui::Hsla, children: Vec<AnyElement>| {
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(color)
                    .children(children)
                    .into_any_element(),
            )
        };
        let pill = |count: usize| {
            div()
                .min_w(px(20.))
                .h(px(18.))
                .px(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(p.line2)
                .line_height(px(16.))
                .child(count.to_string())
                .into_any_element()
        };
        match row {
            AddRow::Attach => (
                menu_icon(14, "M11.2 6.4 6.6 11a2.6 2.6 0 0 1-3.7-3.7l4.9-4.9a1.7 1.7 0 0 1 2.4 2.4L5.4 9.6a.8.8 0 0 1-1.1-1.1L8.6 4.2", 1.3),
                tr("Attach file"),
                None,
            ),
            AddRow::Voice => (
                Self::mic_icon(),
                if self.pointer_dictation() { tr("Stop voice") } else { tr("Voice") },
                side(p.muted, vec![div().child(tr("hold")).into_any_element(), self.composer_kbd("Space").into_any_element()]),
            ),
            AddRow::Commands => (
                menu_icon(14, "M3.4 1.9h7.2a1.5 1.5 0 0 1 1.5 1.5v7.2a1.5 1.5 0 0 1-1.5 1.5H3.4a1.5 1.5 0 0 1-1.5-1.5V3.4a1.5 1.5 0 0 1 1.5-1.5zM8.3 4.6 5.7 9.4", 1.3),
                tr("Commands"),
                side(p.muted, vec![self.composer_kbd("/").mr(px(5.)).into_any_element()]),
            ),
            AddRow::Skills => {
                let chips = self.composer_ui.draft.skills.len();
                let active = self.composer_ui.active_skills.iter().filter(|s| s.lost.is_none()).count();
                (
                    menu_icon(16, "M3 3.25a1.5 1.5 0 0 1 1.5-1.5h7.75v10H4.5A1.5 1.5 0 0 0 3 13.25zM3 13.25a1.5 1.5 0 0 0 1.5 1.5h7.75v-3M7.6 4.6l.5 1.2 1.2.5-1.2.5-.5 1.2-.5-1.2-1.2-.5 1.2-.5z", 1.5),
                    tr("Skills"),
                    (chips > 0 || active > 0).then(|| {
                        side(p.muted, [
                            (chips > 0).then(|| div().child(trf("{n} attached", &[("n", &chips)])).into_any_element()),
                            (active > 0).then(|| pill(active)),
                        ].into_iter().flatten().collect())
                    }).flatten(),
                )
            }
            AddRow::Mcp => {
                let count = session.and_then(|s| s.mcp_count.as_ref());
                let on = count.map_or(0, |c| c.on as usize);
                let bad = count.is_some_and(|c| c.bad);
                (
                    menu_icon(14, "M5 1.8v2.6M9 1.8v2.6M3.4 4.4h7.2v2.1a3.6 3.6 0 0 1-7.2 0zM7 10.1v2.1", 1.3),
                    tr("MCP servers"),
                    (on > 0).then(|| side(if bad { p.accent_text } else { p.muted }, vec![pill(on)])).flatten(),
                )
            }
            AddRow::Mode => {
                let (mode, pending) = self.displayed_composer_mode().map_or((None, false), |(mode, pending)| (Some(mode), pending));
                let name = MODES.iter().find(|(m, _, _)| Some(m) == mode).map_or("", |(_, name, _)| tr(name));
                let risk = mode == Some(&Mode::BypassPermissions);
                (
                    menu_icon(14, "M7 1.6 2.6 3.2v3.3c0 2.7 1.9 4.9 4.4 5.9 2.5-1 4.4-3.2 4.4-5.9V3.2z", 1.3),
                    tr("Permission mode"),
                    side(if risk { p.accent_text } else { p.muted }, vec![div().when(pending, |label| label.opacity(0.55)).child(name).into_any_element()]),
                )
            }
            AddRow::Usage => {
                let pct = |value: Option<f64>| value.map_or("—".to_owned(), |v| format!("{:.0}%", v.round()));
                let ctx = self
                    .panel_ui
                    .usage
                    .as_ref()
                    .filter(|(id, _)| self.is_selected(id))
                    .and_then(|(_, usage)| usage.ctx.as_ref())
                    .map(|ctx| ctx.pct as f64);
                let windows = self.current_limits().map(|limits| &limits.windows);
                let five = windows.and_then(|w| w.get(&LimitKey::FiveHour));
                let (label, window) = if windows.is_some_and(|w| five.is_none() && !w.is_empty()) {
                    ("week", windows.and_then(|w| w.get(&LimitKey::SevenDay)))
                } else {
                    ("5h", five)
                };
                (
                    menu_icon(14, "M2.3 10.2a4.9 4.9 0 1 1 9.4 0M7 8.6l2.3-2.6", 1.3),
                    tr("Usage"),
                    side(p.muted, vec![
                        div()
                            .child(trf("ctx {context} · {window} {usage}", &[
                                ("context", &pct(ctx)), ("window", &tr(label)),
                                ("usage", &pct(window.and_then(|w| w.pct).map(|v| v as f64))),
                            ]))
                            .into_any_element(),
                    ]),
                )
            }
            AddRow::Drawing => (
                menu_icon(16, "M10.6 2.6l2.8 2.8-7.9 7.9H2.7v-2.8zM9 4.2l2.8 2.8", 1.5),
                tr("Drawing board"),
                None,
            ),
            AddRow::Shortcuts => (
                menu_icon(14, "M2.2 3.6h9.6a1 1 0 0 1 1 1v4.8a1 1 0 0 1-1 1H2.2a1 1 0 0 1-1-1V4.6a1 1 0 0 1 1-1zM3.8 5.9h0M5.9 5.9h0M8.1 5.9h0M10.2 5.9h0M4.8 8.1h4.4", 1.3),
                tr("Typing shortcuts"),
                None,
            ),
        }
    }

    fn run_attach_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == 0 {
            self.close_composer_picker(cx);
            self.pick_composer_files(window, cx);
        } else if index == 1 {
            self.toggle_composer_picker(Picker::Reference, window, cx);
        }
    }

    fn load_reference_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(filter) = &self.composer_ui.picker.search {
            filter.update(cx, |field, cx| field.set_value("", window, cx));
        }
        let picker = &mut self.composer_ui.picker;
        picker.status = None;
        picker.lookup = None;
        picker.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.load_mention(MentionQuery::List(path), window, cx);
        self.sync_reference_path(window, cx);
        cx.notify();
    }

    fn toggle_reference_videos(&mut self, cx: &mut Context<Self>) {
        let picker = &mut self.composer_ui.picker;
        picker.reference_videos = !picker.reference_videos;
        picker.scroll.set_offset(gpui::point(px(0.), px(0.)));
        if picker.reference_videos && picker.video_search.is_none()
            && let Some(session_id) = self.store.current.clone()
        {
            let mut search = ReferenceVideos::default();
            for extension in VIDEO_EXTS {
                let req = format!("composer-video-{}", rand::random::<u64>());
                if self.request(ClientMessage::MentionFind {
                    session_id: session_id.clone(),
                    query: format!(".{extension}"),
                    req: req.clone(),
                }) {
                    search.requests.push(req);
                }
            }
            self.composer_ui.picker.video_search = Some(search);
        }
        cx.notify();
    }

    pub(super) fn sync_reference_path(&self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &self.composer_ui.picker;
        if let Some(field) = &picker.reference_path
            && let Some(abs) = picker.lookup.as_ref().and_then(|lookup| lookup.result.as_ref())
                .and_then(|result| result.abs.as_ref())
        {
            field.update(cx, |path, cx| path.set_value(abs.clone(), window, cx));
        }
    }

    fn insert_composer_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = std::mem::take(&mut self.composer_ui.picker.references);
        if paths.is_empty() {
            return;
        }
        let selection = self.composer.read(cx).selected_range();
        let text = self.composer.read(cx).text();
        let before = text.slice(..selection.start).chars().reversed().next()
            .is_some_and(|ch| !ch.is_whitespace());
        let after = text.slice(selection.end..).chars().next().is_some_and(char::is_whitespace);
        let mentions = paths.iter().map(|path| {
            if path.contains(char::is_whitespace) || path.contains('"') {
                format!("@\"{}\"", path.replace('"', ""))
            } else {
                format!("@{path}")
            }
        }).collect::<Vec<_>>().join(" ");
        self.close_composer_picker(cx);
        self.replace_composer_text(selection, format!("{}{mentions}{}", if before { " " } else { "" }, if after { "" } else { " " }), window, cx);
        self.focus_composer(window, cx);
        self.save_composer_draft(window, cx);
    }

    fn render_reference_picker(&self, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let picker = &self.composer_ui.picker;
        let p = self.palette;
        let blue = gpui::Hsla::from(gpui::rgb(0x3b78d6));
        let result = picker.lookup.as_ref().and_then(|lookup| lookup.result.as_ref());
        let abs = result.and_then(|result| result.abs.as_deref());
        let filter = picker.search.as_ref().map(|field| field.read(cx).value())
            .unwrap_or_default().trim().to_lowercase();
        let picked = &picker.references;
        let videos = picker.reference_videos;
        let video_results = picker.video_search.as_ref();
        let loading_videos = videos && video_results.is_some_and(|search| !search.requests.is_empty());
        let button = |id| Button::new(id).ghost().small().h(px(30.)).rounded(px(8.)).cursor_pointer();
        let go = |id, label, folder: String| button(id).label(label)
            .on_click(cx.listener(move |app, _, window, cx| app.load_reference_folder(folder.clone(), window, cx)));
        let mut list = div().id("reference-list")
            .role(gpui::Role::ListBox).aria_label(tr("Files and folders"))
            .max_h((window.viewport_size().height * 0.46).min(px(340.)))
            .flex().flex_col().overflow_y_scroll().track_scroll(&picker.scroll);
        let error = result.and_then(|result| result.error.as_deref()).or(picker.status.as_deref().map(picker_status));
        if let Some(error) = error.filter(|_| !videos) {
            list = list.child(div().p(px(8.)).text_color(p.muted).child(error.to_owned()));
        } else if result.is_some() || videos {
            let mut count = 0;
            let mut seen = HashSet::new();
            let folder = result.into_iter().flat_map(|result| &result.entries);
            let searched = video_results.filter(|_| videos).into_iter().flat_map(|search| &search.entries);
            let mut entries: Vec<_> = folder.chain(searched)
                .filter(|entry| !videos || (is_reference_video(entry) && seen.insert(&entry.path)))
                .collect();
            if videos {
                entries.sort_by(|a, b| {
                    b.mtime.unwrap_or(f64::NEG_INFINITY).total_cmp(&a.mtime.unwrap_or(f64::NEG_INFINITY))
                        .then_with(|| a.path.cmp(&b.path))
                });
            }
            for entry in entries {
                if (!filter.starts_with('.') && entry.name.starts_with('.'))
                    || (!filter.is_empty() && !entry.name.to_lowercase().contains(&filter))
                {
                    continue;
                }
                count += 1;
                let checked = picked.contains(&entry.path);
                let path = entry.path.clone();
                let name = if videos { entry.path.clone() } else if entry.dir { format!("{}/", entry.name) } else { entry.name.clone() };
                list = list.child(div()
                    .id((gpui::ElementId::from("reference-row"), gpui::SharedString::from(path.clone())))
                    .rounded(px(8.)).flex().items_center()
                    .when(checked, |row| row.bg(blue.opacity(0.10)))
                    .when(!checked, |row| row.hover(|style| style.bg(p.soft)))
                    .child(div().id("reference-toggle").role(gpui::Role::CheckBox).aria_label(name.clone())
                        .aria_toggled(if checked { gpui::accesskit::Toggled::True } else { gpui::accesskit::Toggled::False })
                        .tab_stop(true).cursor_pointer().flex_1().min_w_0().flex().items_center().gap(px(8.))
                        .px(px(8.)).py(px(5.))
                        .child(div().size(px(13.)).flex_none().rounded(px(3.)).border_1()
                            .border_color(if checked { blue } else { p.line2 })
                            .when(checked, |box_| box_.bg(blue).text_color(gpui::white())
                                .child(crate::dock::path_icon(12, "M2.5 6 5 8.5l4.5-5").size(px(11.)))))
                        .child(crate::dock::chrome_icon(if entry.dir { IconName::Folder } else { IconName::File }).size(px(14.)).text_color(p.muted))
                        .child(div().min_w_0().truncate().font_family(CODE_FONT).child(name))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let picked = &mut app.composer_ui.picker.references;
                            if let Some(index) = picked.iter().position(|value| value == &path) {
                                picked.remove(index);
                            } else {
                                picked.push(path.clone());
                            }
                            cx.notify();
                        })))
                    .children(abs.filter(|_| entry.dir).map(|parent| {
                        let folder = format!("{}/{}", parent.trim_end_matches('/'), entry.name);
                        go("reference-open", "›", folder).accessibility_label(trf("Open {name}", &[("name", &entry.name)]))
                    })));
            }
            if loading_videos {
                list = list.child(div().p(px(8.)).text_color(p.muted).child(tr("Loading…")));
            } else if count == 0 {
                list = list.child(div().p(px(8.)).text_color(p.muted)
                    .child(if videos { tr("No videos found") } else if filter.is_empty() { tr("Empty folder") } else { tr("Nothing here matches") }));
            }
            if !videos && result.is_some_and(|result| result.more) {
                list = list.child(div().p(px(8.)).text_color(p.muted).child(tr("Long folder: only the first entries show.")));
            }
        } else {
            list = list.child(div().p(px(8.)).text_color(p.muted).child(tr("Loading…")));
        }
        let parent = abs.filter(|path| *path != "/").map(|path| format!("{path}/.."));
        div().flex().flex_col().gap(px(6.))
            .text_size(self.text_scale.size(TypeRole::Ui))
            .child(div().flex().items_center().gap(px(4.))
                .child(button("reference-up").accessibility_label(tr("Up one folder"))
                    .child(menu_icon(16, "M8 13V3M4 7l4-4 4 4", 1.5).size(px(14.)))
                    .disabled(parent.is_none())
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if let Some(path) = &parent { app.load_reference_folder(path.clone(), window, cx); }
                    })))
                .children(picker.reference_path.as_ref().map(|path| {
                    div().flex_1().min_w_0().font_family(CODE_FONT).child(Input::new(path).aria_label(tr("Folder path")))
                }))
                .child(go("reference-session", tr("Session"), String::new()))
                .child(go("reference-home", tr("Home"), "~".into())))
            .child(div().flex().items_center().gap(px(4.))
                .children(picker.search.as_ref().map(|filter| {
                    div().flex_1().min_w_0().child(Input::new(filter).aria_label(tr("Filter")))
                }))
                .child(button("reference-videos").label(tr("Videos")).selected(videos)
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_reference_videos(cx)))))
            .child(list)
            .child(div().flex().items_center().gap(px(4.)).border_t_1().border_color(p.line).pt(px(6.))
                .child(div().flex_1().text_color(p.muted).text_size(self.text_scale.size(TypeRole::Meta))
                    .child(trf("{n} selected", &[("n", &picked.len())])))
                .children((!picked.is_empty()).then(|| {
                    button("reference-clear").label(tr("Clear"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.composer_ui.picker.references.clear();
                            cx.notify();
                        }))
                }))
                .child(button("reference-cancel").label(tr("Cancel"))
                    .on_click(cx.listener(|app, _, window, cx| app.dismiss_composer_menu(window, cx))))
                .child(Button::new("reference-submit").primary().h(px(34.)).px(px(14.)).rounded(px(8.))
                    .label(tr("Reference")).disabled(picked.is_empty())
                    .on_click(cx.listener(|app, _, window, cx| app.insert_composer_references(window, cx)))))
    }

    pub(super) fn hover_composer_row(&mut self, index: usize, on: bool, cx: &mut Context<Self>) {
        let picker = &mut self.composer_ui.picker;
        if on {
            picker.hovered = Some(index);
        } else if picker.hovered == Some(index) {
            picker.hovered = None;
        } else {
            return;
        }
        cx.notify();
    }

    fn composer_menu_len(&self, cx: &Context<Self>) -> (usize, Option<usize>) {
        match self.composer_ui.picker.open {
            Some(Picker::Add) => (self.add_rows().len(), None),
            Some(Picker::Attach) => (2, None),
            Some(Picker::Mode) => (MODES.len(), self.composer_mode_index()),
            Some(Picker::Model) => {
                let (models, checked) = self.composer_model_rows(&self.composer_model_query(cx));
                (models.len(), checked)
            }
            _ => (0, None),
        }
    }

    fn composer_model_query(&self, cx: &Context<Self>) -> String {
        self.composer_ui
            .picker
            .search
            .as_ref()
            .map(|search| search.read(cx).value().to_string())
            .unwrap_or_default()
    }

    pub(super) fn activate_composer_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.composer_ui.picker.open;
        let selection_feedback = matches!(kind, Some(Picker::Model | Picker::Mode))
            && self.window_visible && !self.lite_mode() && !cx.reduce_motion();
        if selection_feedback {
            let picker = &mut self.composer_ui.picker;
            if picker.picked.is_some() {
                return;
            }
            let started = Instant::now();
            picker.picked = Some((index, started));
            cx.spawn_in(window, async move |app, cx| {
                cx.background_executor().timer(Duration::from_millis(190)).await;
                let _ = app.update_in(cx, |app, window, cx| {
                    if app.composer_ui.picker.picked == Some((index, started)) {
                        app.composer_ui.picker.picked = None;
                        if kind == Some(Picker::Mode) {
                            app.dismiss_composer_menu(window, cx);
                        }
                        cx.notify();
                    }
                });
            }).detach();
        }
        match kind {
            Some(Picker::Add) => {
                if let Some(row) = self.add_rows().get(index).copied() {
                    self.run_add_row(row, window, cx);
                }
            }
            Some(Picker::Attach) => self.run_attach_row(index, window, cx),
            Some(Picker::Mode) => {
                if let Some((mode, _, _)) = MODES.get(index) {
                    self.set_composer_mode(mode.clone());
                    if !selection_feedback {
                        self.dismiss_composer_menu(window, cx);
                    }
                }
            }
            Some(Picker::Model) => {
                // The menu stays open after a model pick so effort can be set next.
                let query = self.composer_model_query(cx);
                self.composer_ui.picker.selected = index;
                self.pick_composer_model_row(index, &query, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn composer_menu_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.modified() {
            return;
        }
        let key = keystroke.key.as_str();
        let picker = &self.composer_ui.picker;
        let in_search = picker
            .search
            .as_ref()
            .is_some_and(|search| search.read(cx).focus_handle(cx).is_focused(window));
        if in_search {
            if key == "down" {
                if let Some(focus) = picker.menu_focus.clone() {
                    window.focus(&focus, cx);
                }
                let picker = &mut self.composer_ui.picker;
                picker.selected = 0;
                picker.nav = true;
                picker.hovered = None;
                self.scroll_composer_model(0);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if key == "escape" {
            self.dismiss_composer_menu(window, cx);
            cx.stop_propagation();
            return;
        }
        if picker.open == Some(Picker::Model) && self.composer_triggers.effort.is_focused(window) {
            return;
        }
        let (len, checked) = self.composer_menu_len(cx);
        if len == 0 {
            return;
        }
        let picker = &self.composer_ui.picker;
        let at = if picker.nav { picker.selected } else { checked.unwrap_or(picker.selected) }.min(len - 1);
        let next = match key {
            "down" => (at + 1) % len,
            "up" => (at + len - 1) % len,
            "home" => 0,
            "end" => len - 1,
            "enter" | "space" => {
                cx.stop_propagation();
                self.activate_composer_row(at, window, cx);
                return;
            }
            digit if matches!(picker.open, Some(Picker::Mode | Picker::Model)) => {
                if let Some(index) = digit.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|&i| i < len.min(9)) {
                    cx.stop_propagation();
                    self.activate_composer_row(index, window, cx);
                }
                return;
            }
            _ => return,
        };
        let picker = &mut self.composer_ui.picker;
        picker.selected = next;
        picker.nav = true;
        picker.hovered = None;
        if picker.open == Some(Picker::Model) {
            self.scroll_composer_model(next);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn close_manual_composer_picker(&mut self, cx: &mut Context<Self>) {
        if self.composer_ui.picker.token.is_none() {
            self.close_composer_picker(cx);
        }
    }

    pub(crate) fn add_composer_skill(
        &mut self,
        name: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let skills = &mut self.composer_ui.draft.skills;
        if !skills.iter().any(|s| s.path == path) {
            skills.push(SkillRef { name, path });
            self.save_composer_draft(window, cx);
            cx.notify();
        }
    }

    pub(super) fn refresh_typed_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &self.composer_ui.picker;
        if let Some(search) = &picker.search {
            let query = search.read(cx).value();
            if matches!(picker.open, Some(Picker::Slash | Picker::Skills)) {
                self.load_composer_skills();
                self.refresh_slash_rows(query.trim_start_matches('/'), true);
            }
            return;
        }
        if picker.open.is_some() && picker.token.is_none() {
            return;
        }
        let slash = self
            .store
            .selected()
            .is_some_and(|session| session.caps.slash);
        let token = Token::at(self.composer.read(cx), slash);
        let Some(token) = token else {
            self.composer_ui.picker.close();
            return;
        };
        let picker = &mut self.composer_ui.picker;
        let changed = picker.token.as_ref() != Some(&token);
        if picker.open != Some(token.kind) {
            picker.opened = Some(Instant::now());
        }
        picker.open = Some(token.kind);
        picker.token = Some(token.clone());
        if token.kind == Picker::Mention {
            let (query, filter) = MentionQuery::parse(&token.query);
            self.load_mention(query.clone(), window, cx);
            self.refresh_mention_rows(&query, filter);
        } else {
            self.load_composer_skills();
            self.refresh_slash_rows(&token.query, token.leading);
        }
        let picker = &mut self.composer_ui.picker;
        if changed {
            picker.selected = 0;
            picker.scroll.scroll_to_item(0);
        }
    }

    fn load_mention(&mut self, query: MentionQuery, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &mut self.composer_ui.picker;
        if picker
            .lookup
            .as_ref()
            .is_some_and(|lookup| lookup.query == query)
        {
            return;
        }
        let Some(session_id) = self.store.current.clone() else {
            return;
        };
        let req = format!("composer-{}", rand::random::<u64>());
        let cached = if let MentionQuery::List(path) = &query {
            picker
                .folders
                .iter()
                .find(|(folder, _)| folder == path)
                .map(|(_, rows)| rows.clone())
        } else {
            None
        };
        let has_cache = cached.is_some();
        picker.lookup = Some(MentionLookup {
            query: query.clone(),
            req: req.clone(),
            result: cached,
        });
        if has_cache {
            return;
        }
        let expected = req.clone();
        let request = match query {
            MentionQuery::List(path) => ClientMessage::MentionList {
                session_id,
                path,
                req,
            },
            MentionQuery::Find(query) => ClientMessage::MentionFind {
                session_id,
                query,
                req,
            },
        };
        let delay = if matches!(&request, ClientMessage::MentionFind { .. }) {
            80
        } else {
            0
        };
        let timer = cx.background_executor().timer(Duration::from_millis(delay));
        self.composer_ui.picker.debounce = Some(cx.spawn_in(window, async move |weak, cx| {
            timer.await;
            let _ = weak.update_in(cx, |app, _, cx| {
                if !app.request(request) {
                    app.composer_ui.picker.status = Some("Could not search files".into());
                    cx.notify();
                }
            });
            cx.background_executor()
                .timer(Duration::from_secs(10))
                .await;
            let _ = weak.update_in(cx, |app, _, cx| {
                let picker = &mut app.composer_ui.picker;
                if picker
                    .lookup
                    .as_ref()
                    .is_some_and(|lookup| lookup.req == expected && lookup.result.is_none())
                {
                    picker.status = Some("No answer from the server".into());
                    cx.notify();
                }
            });
        }));
    }

    fn refresh_mention_rows(&mut self, query: &MentionQuery, filter: &str) {
        let picker = &mut self.composer_ui.picker;
        picker.rows.clear();
        let filter = filter.to_lowercase();
        let agent_query = match query {
            MentionQuery::Find(query) => Some(query.to_lowercase()),
            MentionQuery::List(path) if path.is_empty() => Some(String::new()),
            MentionQuery::List(_) => None,
        };
        if let Some(query) = agent_query
            && let Some(panel) = self
                .store
                .current
                .as_ref()
                .and_then(|id| self.store.panels.get(id))
        {
            picker.rows.extend(
                panel
                    .agents
                    .iter()
                    .filter(|agent| !agent.main && agent.name.to_lowercase().contains(&query))
                    .take(12)
                    .map(|agent| Row {
                        title: agent.name.clone(),
                        detail: "Agent".into(),
                        group: None,
                        hint: None,
                        choice: Choice::Reference {
                            path: agent.name.clone(),
                            folder: false,
                            drill: false,
                        },
                    }),
            );
        }
        let list = matches!(query, MentionQuery::List(_));
        let Some(result) = picker
            .lookup
            .as_ref()
            .and_then(|lookup| lookup.result.as_ref())
        else {
            picker.status = Some(if list { "Loading…" } else { "Searching…" }.into());
            return;
        };
        if let Some(error) = &result.error {
            picker.status = Some(error.clone());
            return;
        }
        if let Some(base) = result
            .base
            .as_ref()
            .filter(|base| !base.is_empty() && filter.is_empty())
        {
            picker.rows.push(Row {
                title: "Use this folder".into(),
                detail: base.clone(),
                group: None,
                hint: None,
                choice: Choice::Reference {
                    path: base.clone(),
                    folder: true,
                    drill: false,
                },
            });
        }
        let mut entries = result
            .entries
            .iter()
            .filter(|entry| {
                (!list || filter.starts_with('.') || !entry.name.starts_with('.'))
                    && entry.name.to_lowercase().contains(&filter)
            })
            .collect::<Vec<_>>();
        if list && !filter.is_empty() {
            entries.sort_by_key(|entry| !entry.name.to_lowercase().starts_with(&filter));
        }
        let more = result.more || entries.len() > 100;
        let empty = entries.is_empty();
        picker
            .rows
            .extend(entries.into_iter().take(100).map(|entry| Row {
                title: if entry.dir {
                    format!("{}/", entry.name.trim_end_matches('/'))
                } else {
                    entry.name.clone()
                },
                detail: if list {
                    String::new()
                } else {
                    entry
                        .path
                        .trim_end_matches('/')
                        .rsplit_once('/')
                        .map_or("./", |(parent, _)| parent)
                        .to_owned()
                },
                group: None,
                hint: None,
                choice: Choice::Reference {
                    path: entry.path.clone(),
                    folder: entry.dir,
                    drill: entry.dir && list,
                },
            }));
        picker.selected = picker.selected.min(picker.rows.len().saturating_sub(1));
        picker.status = if list && empty {
            Some(if filter.is_empty() { tr("Empty folder") } else { tr("Nothing here matches") }.into())
        } else if !list && picker.rows.is_empty() {
            Some("No file or folder matches".into())
        } else if more {
            Some("More results: type more to narrow them".into())
        } else {
            None
        };
        picker.selected = picker.selected.min(picker.rows.len().saturating_sub(1));
    }

    fn refresh_slash_rows(&mut self, query: &str, leading: bool) {
        let picker = &mut self.composer_ui.picker;
        let current = self.store.current.as_ref();
        let catalog = picker
            .catalog
            .as_ref()
            .filter(|(id, _)| Some(id) == current)
            .map(|(_, catalog)| catalog);
        let query = query.to_lowercase();
        let mut rows = Vec::new();
        if picker.open != Some(Picker::Skills) {
            if leading {
                rows.extend(APP_COMMANDS.iter().filter_map(|c| {
                    let score = rank(c.name, c.aliases, c.description, &query)?;
                    Some((
                        score,
                        1,
                        Row {
                            title: format!("/{}", c.name),
                            detail: c.description.into(),
                            group: Some("App"),
                            hint: c.takes_name.then(|| "<name>".into()),
                            choice: Choice::Command {
                                name: c.name.into(),
                                app: true,
                                skill: None,
                            },
                        },
                    ))
                }));
            }
            rows.extend(picker.commands.iter().filter_map(|c| {
                let is_skill = c.skill.unwrap_or(false);
                if app_command(&c.name).is_some() || (!leading && !is_skill) {
                    return None;
                }
                let aliases = c
                    .aliases
                    .iter()
                    .flatten()
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                let score = rank(&c.name, &aliases, &c.description, &query)?;
                let skill = is_skill
                    .then(|| {
                        catalog.and_then(|catalog| {
                            catalog
                                .skills
                                .iter()
                                .find(|s| s.cmd.as_deref() == Some(&c.name))
                        })
                    })
                    .flatten()
                    .map(|s| SkillRef {
                        name: s.name.clone(),
                        path: s.path.clone(),
                    });
                if !leading && skill.is_none() {
                    return None;
                }
                Some((
                    score,
                    if is_skill { 2 } else { 0 },
                    Row {
                        title: format!("/{}", c.name),
                        detail: c.description.clone(),
                        group: Some(if is_skill { "Skills" } else { "Built-in" }),
                        hint: (!c.hint.is_empty()).then(|| c.hint.clone()),
                        choice: Choice::Command {
                            name: c.name.clone(),
                            app: false,
                            skill,
                        },
                    },
                ))
            }));
        } else if let Some(catalog) = catalog {
            rows.extend(catalog.skills.iter().filter_map(|s| {
                let score = rank(&s.name, &[], &s.desc, &query)?;
                Some((
                    score,
                    2,
                    Row {
                        title: s.name.clone(),
                        detail: s.desc.clone(),
                        group: Some("Skills"),
                        hint: None,
                        choice: Choice::Command {
                            name: s.name.clone(),
                            app: false,
                            skill: Some(SkillRef {
                                name: s.name.clone(),
                                path: s.path.clone(),
                            }),
                        },
                    },
                ))
            }));
        }
        rows.sort_by(|a, b| (a.0, a.1, &a.2.title).cmp(&(b.0, b.1, &b.2.title)));
        let mut last_group = None;
        picker.rows = rows
            .into_iter()
            .take(100)
            .map(|(_, _, mut row)| {
                let group = row.group;
                if !query.is_empty() || group == last_group || picker.open == Some(Picker::Skills) {
                    row.group = None;
                }
                last_group = group;
                row
            })
            .collect();
        picker.selected = picker.selected.min(picker.rows.len().saturating_sub(1));
        picker.status = if !picker.rows.is_empty() {
            None
        } else if picker.open == Some(Picker::Skills) && catalog.is_none() {
            Some("Loading skills…".into())
        } else if picker.open == Some(Picker::Slash) {
            Some("No command matches".into())
        } else {
            Some("No matches".into())
        };
    }

    pub(super) fn move_composer_picker(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composing(window, cx) {
            return;
        }
        let picker = &mut self.composer_ui.picker;
        if !picker.rows.is_empty() {
            picker.selected =
                (picker.selected as isize + delta).rem_euclid(picker.rows.len() as isize) as usize;
            picker.scroll.scroll_to_item(picker.selected);
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn accept_typed_picker(
        &mut self,
        tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let picker = &self.composer_ui.picker;
        let Some(token) = &picker.token else {
            return false;
        };
        let Some(row) = picker.rows.get(picker.selected) else {
            return false;
        };
        if !tab
            && token.leading
            && matches!(&row.choice, Choice::Command { name, .. } if *name == token.query)
        {
            return false;
        }
        self.choose_composer_row(picker.selected, tab, window, cx)
    }

    fn choose_composer_row(
        &mut self,
        index: usize,
        tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let picker = &self.composer_ui.picker;
        let Some(row) = picker.rows.get(index) else {
            return false;
        };
        let choice = row.choice.clone();
        let token = picker.token.clone();
        if let Some(token) = token.as_ref() {
            if Token::at(self.composer.read(cx), true).as_ref() != Some(token) {
                self.close_composer_picker(cx);
                return false;
            }
        }
        let keep_folders = matches!(&choice, Choice::Reference { folder: true, drill, path }
            if *drill || tab && token.as_ref().is_some_and(|token| path != &token.query));
        let folders = keep_folders.then(|| std::mem::take(&mut self.composer_ui.picker.folders));
        self.close_composer_picker(cx);
        if let Some(folders) = folders {
            self.composer_ui.picker.folders = folders;
        }
        match choice {
            Choice::Reference {
                path,
                folder,
                drill,
            } => {
                let Some(token) = token else { return false };
                let descend = folder && (drill || tab && path != token.query);
                let quote = path.contains(char::is_whitespace)
                    || path.contains('"')
                    || descend && token.quoted;
                let path = if quote { path.replace('"', "") } else { path };
                let value = match (descend, quote) {
                    (true, true) => format!("@\"{path}"),
                    (true, false) => format!("@{path}"),
                    (false, true) => format!("@\"{path}\" "),
                    (false, false) => format!("@{path} "),
                };
                self.replace_composer_text(token.range, value, window, cx);
            }
            Choice::Command { name, app, skill } => {
                if let Some(skill) = skill {
                    if let Some(token) = token {
                        self.replace_composer_text(token.range, String::new(), window, cx);
                    }
                    self.add_composer_skill(skill.name, skill.path, window, cx);
                    self.focus_composer(window, cx);
                } else if app && !tab && app_command(&name).is_some_and(|c| !c.takes_name) {
                    if let Some(token) = token {
                        self.replace_composer_text(token.range, String::new(), window, cx);
                    }
                    self.run_composer_command(&format!("/{name}"), window, cx);
                } else {
                    let value = self.composer.read(cx).value();
                    let end = match token {
                        Some(token) => token.range.end,
                        None if value.starts_with('/') => {
                            value.find(char::is_whitespace).unwrap_or(value.len())
                        }
                        None => 0,
                    };
                    let end = value.len() - value[end..].trim_start_matches([' ', '\t']).len();
                    self.replace_composer_text(0..end, format!("/{name} "), window, cx);
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn run_composer_command(
        &mut self,
        body: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(body) = body.strip_prefix('/') else {
            return false;
        };
        let (name, args) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let Some(command) = app_command(name) else {
            return false;
        };
        let Some(session) = self.store.selected().filter(|s| s.caps.slash) else {
            return false;
        };
        let session_id = session.id.clone();
        let args = args.trim();
        let low = args.to_lowercase();
        let working = self.store.active.transcript.status == Status::Working;
        match command.name {
            "model" | "effort" if args.is_empty() => {
                self.toggle_composer_picker(Picker::Model, window, cx)
            }
            "mode" if args.is_empty() => self.toggle_composer_picker(Picker::Mode, window, cx),
            "model" => self.composer_model_command(&low),
            "effort" => self.composer_effort_command(&low),
            "mode" => {
                if let Some((mode, _, _)) = MODES.iter().find(|(mode, label, _)| {
                    label.to_lowercase().starts_with(&low)
                        || matches!(mode, Mode::Default) && low == "default"
                        || matches!(mode, Mode::AcceptEdits) && low == "acceptedits"
                        || matches!(mode, Mode::BypassPermissions) && low == "bypasspermissions"
                }) {
                    self.set_composer_mode(mode.clone());
                } else {
                    self.store.notice = Some(tr("Use /mode ask, accept, plan, auto or bypass").into());
                }
            }
            "new" => self.open_folder(session.cwd.clone(), window, cx),
            "rename" if args.is_empty() => {
                self.store.notice = Some(tr("Type the new name after /rename").into())
            }
            "rename" => {
                let title = args
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(80)
                    .collect();
                self.request(ClientMessage::Rename {
                    id: session_id,
                    title,
                });
            }
            "handoff-now" if session.caps.handoff => {
                self.request(ClientMessage::Handoff { session_id });
            }
            "handoff-now" => {
                self.store.notice = Some(tr("This provider does not support handoff").into())
            }
            "reload" | "close" if working => {
                self.store.notice = Some(tr("Wait for the current turn to finish").into())
            }
            "reload" => {
                self.request(ClientMessage::Reload {
                    session_id,
                    style: None,
                });
            }
            "close" => self.send_close(session_id, window, cx),
            "rc" if session.caps.remote => {
                let on = match low.as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    "" => Some(session.remote.as_ref().is_none_or(|r| {
                        matches!(r.state, crate::protocol::RemoteStateState::Error)
                    })),
                    _ => None,
                };
                if let Some(on) = on {
                    self.request(ClientMessage::RemoteControl { session_id, on });
                } else {
                    self.store.notice = Some(tr("Use /rc, /rc on or /rc off").into());
                }
            }
            "rc" => {
                self.store.notice = Some(tr("This provider does not support Remote Control").into())
            }
            "resume" => self.open_palette(false, window, cx),
            "settings" => self.open_settings(window, cx),
            "skills" => self.open_skills_library(window, cx),
            "mcp" => self.toggle_composer_picker(Picker::Mcp, window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn composer_argument_hint(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let editor = self.composer.read(cx);
        if editor.text().len() == 0 || editor.text().len() > 128 || editor.text().byte(0) != b'/' {
            return None;
        }
        let value = editor.value();
        let (command, rest) = value.strip_prefix('/')?.split_once(char::is_whitespace)?;
        if !rest.trim().is_empty() {
            return None;
        }
        let hint = match app_command(command).map(|c| c.name) {
            Some("rc") => "[on|off]",
            Some("model") => "[opus|sonnet|haiku|fable]",
            Some("effort") => "[low|medium|high|xhigh|max]",
            Some("mode") => "[ask|accept|plan|auto|bypass]",
            Some("rename") => "<name>",
            _ => self
                .composer_ui
                .picker
                .commands
                .iter()
                .find(|c| c.name == command)?
                .hint
                .as_str(),
        };
        (!hint.is_empty()).then(|| {
            div()
                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                .text_color(self.palette.muted)
                .child(hint.to_owned())
                .into_any_element()
        })
    }

    fn add_menu_rows(&self, highlight: Option<usize>, cx: Option<&Context<Self>>) -> gpui::Div {
        let mut menu = div().flex().flex_col();
        for (index, row) in self.add_rows().into_iter().enumerate() {
            if matches!(row, AddRow::Skills | AddRow::Usage) {
                menu = menu.child(self.composer_menu_separator());
            }
            let (icon, title, side) = self.add_row_view(row);
            menu = menu.child(
                self.composer_menu_row(
                    ("add-option", index), Some(icon), title, None, side,
                    highlight == Some(index), (13.5, 12.),
                )
                .when(row == AddRow::Voice && !self.mic_enabled(), |el| el.opacity(0.35))
                .when(cx.is_none(), |mut row| {
                    row.style().mouse_cursor = None;
                    row
                })
                .when_some(cx, |row, cx| {
                    row.role(gpui::Role::MenuItem)
                        .aria_label(title)
                        .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                            app.hover_composer_row(index, *on, cx);
                        }))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.activate_composer_row(index, window, cx);
                        }))
                }),
            );
        }
        menu
    }

    fn add_handoff_progress(&self, window: &Window, cx: &Context<Self>) -> Option<(f32, f32, Option<usize>)> {
        let (started, highlight) = self.composer_ui.picker.add_handoff?;
        let elapsed = started.elapsed().as_secs_f32() * 1000.;
        (elapsed < 180. && window.is_visible() && !cx.reduce_motion() && !self.lite_mode()).then(|| {
            window.request_animation_frame();
            (crate::dock::css_ease((elapsed / 150.).min(1.)), crate::dock::css_out(elapsed / 180.), highlight)
        })
    }

    pub(super) fn render_composer_add_handoff(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let (opacity, travel, highlight) = self.add_handoff_progress(window, cx)?;
        let anchors = &self.composer_triggers.anchors;
        let (composer, trigger) = anchors.composer.get().zip(anchors.add.get())?;
        let p = self.palette;
        let width = px(274.).min(composer.size.width);
        let left = trigger.left().min(window.viewport_size().width - width - px(12.)).max(px(12.));
        let panel = div()
            .id("composer-add-handoff")
            .absolute()
            .bottom(composer.bottom() - trigger.top() + px(9. - 4. * travel))
            .left(left - composer.left())
            .w(width)
            .p(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(18.), gpui::black().opacity(0.25))
                .blur_radius(px(40.)).spread_radius(px(-18.))])
            .opacity(1. - opacity)
            .child(self.add_menu_rows(highlight, None));
        let layer = if self.composer_focus_layered() { super::focus::PANEL_LAYER + 1 } else { 1 };
        Some(gpui::deferred(panel).with_priority(layer).into_any_element())
    }

    pub(super) fn render_composer_popup(
        &self,
        room: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = &self.composer_ui.picker;
        let kind = picker.open?;
        if let Some(input) = &picker.reference_path {
            crate::conversation::refresh_placeholder(input, tr("Folder path"), window, cx);
        }
        if let Some(input) = &picker.search {
            let placeholder = tr(match kind {
                Picker::Reference => "Filter (start with . for hidden files)",
                Picker::Slash => "Search commands and skills",
                Picker::Skills => "Search skills",
                Picker::Model => "Search models",
                _ => "Search by name or source",
            });
            crate::conversation::refresh_placeholder(input, placeholder, window, cx);
        }
        let handoff = self.add_handoff_progress(window, cx);
        if kind == Picker::SkillsLibrary {
            let library = picker.library.clone()?;
            let anchors = &self.composer_triggers.anchors;
            let (composer, trigger) = anchors.composer.get().zip(anchors.add.get())?;
            let viewport = window.viewport_size();
            let width = px(620.).min(composer.size.width).min(viewport.width - px(24.));
            let left = trigger.left().clamp(px(12.), viewport.width - width - px(12.));
            let height = px(540.).min((composer.top() - px(28.)).max(px(0.)));
            let opened = picker.opened;
            let pop = div()
                .id("composer-skills-library")
                .absolute()
                .bottom(gpui::relative(1.))
                .mb(px(8.))
                .left(left - composer.left())
                .w(width)
                .h(height)
                .rounded(px(12.))
                .bg(self.palette.surface)
                .text_color(self.palette.ink)
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(0.), self.palette.line).spread_radius(px(1.)),
                    gpui::BoxShadow::new(px(0.), px(18.), gpui::black().opacity(0.18))
                        .blur_radius(px(20.))
                        .spread_radius(px(-18.)),
                ])
                .overflow_hidden()
                .when_some(handoff, |pop, (opacity, _, _)| pop.opacity(opacity))
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(move |_, _, window, cx| {
                    let desktop = cx.weak_entity();
                    window.defer(cx, move |_, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            if app.composer_ui.picker.opened == opened {
                                app.close_composer_picker(cx);
                            }
                        });
                    });
                }))
                .child(library);
            let layer = if self.composer_focus_layered() { super::focus::PANEL_LAYER + 1 } else { 1 };
            return Some(gpui::deferred(pop).with_priority(layer).into_any_element());
        }
        let p = self.palette;
        let title = match kind {
            Picker::Add => tr("Attach and more"),
            Picker::Attach => tr("Attach"),
            Picker::Model => tr("Model and effort"),
            Picker::Mode => tr("Permission mode"),
            Picker::Mention => tr("Session folder"),
            Picker::Reference => tr("Reference files or folders"),
            Picker::Slash => tr("Commands and skills"),
            Picker::Skills => tr("Skills"),
            Picker::SkillsLibrary => unreachable!(),
            Picker::Usage => tr("Usage"),
            Picker::Mcp => tr("MCP servers · This session"),
            Picker::Shortcuts => tr("Typing shortcuts"),
        };
        let menu = matches!(kind, Picker::Add | Picker::Attach | Picker::Model | Picker::Mode);
        // Outer widths: the web's CSS width plus its 1px ring.
        let width = match kind {
            Picker::Mention | Picker::Slash | Picker::Reference => 560.,
            Picker::Add | Picker::Attach => 274.,
            Picker::Model | Picker::Mode => 290.,
            Picker::Skills => 620.,
            Picker::Usage => 300.,
            Picker::Mcp => 360.,
            Picker::Shortcuts => 390.,
            Picker::SkillsLibrary => unreachable!(),
        };
        // Web popovers sit 10px above their trigger.
        let anchors = &self.composer_triggers.anchors;
        let from_plus = matches!(kind, Picker::Add | Picker::Attach | Picker::Reference | Picker::Shortcuts)
            || picker.from_add && matches!(kind, Picker::Mode | Picker::Mcp);
        let trigger = if from_plus {
            anchors.add.get()
        } else {
            match kind {
                Picker::Model => anchors.model.get(),
                Picker::Mode => anchors.mode.get(),
                Picker::Usage => anchors.usage.get(),
                _ => None,
            }
        };
        let viewport = window.viewport_size().width;
        let placed = anchors.composer.get().zip(trigger).map(|(composer, trigger)| {
            let left = if from_plus {
                trigger.left().min(viewport - px(width + 12.)).max(px(12.))
            } else {
                match kind {
                    Picker::Model => (trigger.right() + px(1. - width))
                        .clamp(px(0.), (viewport - px(width)).max(px(0.))),
                    Picker::Mode => (trigger.left() - px(225.)).max(px(12.)),
                    _ => (trigger.right() - px(width)).max(px(12.)),
                }
            };
            (
                if kind == Picker::Reference { composer.size.height + px(8.) }
                else { composer.bottom() - trigger.top() + px(if kind == Picker::Usage { 10. } else { 9. }) },
                left - composer.left(),
                trigger.top() - px(22.),
            )
        });
        let right = match kind {
            Picker::Model => Some(px(170.)),
            Picker::Mode => Some(px(103.)),
            Picker::Usage => Some(px(68.)),
            _ => None,
        }
        .map(|margin| margin.min((room - px(width)).max(px(0.))));
        let typed = matches!(kind, Picker::Mention | Picker::Slash);
        // Align the menu to the same offset from the prompt as the web's form.
        let typed_left = px(24.).min((room - px(width)).max(px(0.)));
        let (shadow_color, shadow_blur) = if matches!(kind, Picker::Model | Picker::Usage) {
            // GPUI uses Gaussian sigma, half the CSS blur radius.
            let color = match p.appearance {
                crate::theme::Appearance::Light | crate::theme::Appearance::Mist => gpui::Hsla::from(gpui::rgb(0x3c321e)).opacity(0.35),
                crate::theme::Appearance::Dark | crate::theme::Appearance::Forest | crate::theme::Appearance::Kanagawa | crate::theme::Appearance::Flexoki | crate::theme::Appearance::Gruvbox | crate::theme::Appearance::Nord => gpui::black().opacity(0.56),
                crate::theme::Appearance::Carbon => gpui::black().opacity(0.70),
            };
            (color, px(20.))
        } else {
            (gpui::black().opacity(0.25), px(40.))
        };
        let shadow = gpui::BoxShadow::new(px(0.), px(18.), shadow_color)
            .blur_radius(shadow_blur)
            .spread_radius(px(-18.));
        let opened = picker.opened;
        let mut pop = div()
            .id("composer-picker")
            .role(if menu { gpui::Role::Menu } else if kind == Picker::Reference { gpui::Role::Dialog } else { gpui::Role::Group })
            .aria_label(title)
            .absolute()
            .when_some(placed, |pop, (bottom, left, _)| pop.bottom(bottom).left(left))
            .when(placed.is_none(), |pop| {
                pop.bottom(relative(1.))
                    .mb(px(8.))
                    .when_some(right, |pop, margin| pop.right(margin))
                    .when(right.is_none(), |pop| pop.left_0())
            })
            .w(px(width))
            .max_w_full()
            .when(typed, |pop| {
                pop.left(typed_left).mb(px(17.))
            })
            .when(kind == Picker::Model, |pop| {
                // CSS caps the box inside its ring; the native border is inside, hence +2.
                pop.max_h(placed.map_or(px(560.), |(_, _, room)| room.min(px(560.))) + px(2.))
                    .overflow_hidden()
            })
            .flex()
            .flex_col()
            .when(!menu, |pop| pop.gap(px(4.)))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .p(px(6.))
            .when(kind == Picker::Reference, |pop| {
                pop.w(px(560.).min(viewport - px(24.))).max_w(px(560.)).p(px(8.)).gap(px(6.))
                    .capture_action(cx.listener(|app, _: &Escape, window, cx| {
                        app.dismiss_composer_menu(window, cx);
                        cx.stop_propagation();
                    }))
            })
            .when(kind == Picker::Usage, |pop| {
                pop.border_0().px(px(14.)).py(px(12.))
                    .max_h(placed.map_or(px(400.), |(_, _, room)| room.max(px(120.))))
                    .overflow_y_scroll()
                    .on_hover(cx.listener(|app, inside, window, cx| {
                        app.hover_composer_usage(*inside, window, cx);
                    }))
            })
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .shadow(if kind == Picker::Usage {
                vec![gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)), shadow]
            } else {
                vec![shadow]
            })
            .when_some(picker.menu_focus.as_ref(), |pop, focus| {
                pop.track_focus(focus).capture_key_down(cx.listener(
                    |app, event: &gpui::KeyDownEvent, window, cx| {
                        app.composer_menu_key(event, window, cx)
                    },
                ))
            })
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(move |app, event: &gpui::MouseUpEvent, window, cx| {
                if kind == Picker::Usage && app.composer_triggers.anchors.usage.get()
                    .is_some_and(|bounds| bounds.contains(&event.position))
                {
                    return;
                }
                let desktop = cx.weak_entity();
                window.defer(cx, move |_, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        if app.composer_ui.picker.opened == opened {
                            app.close_composer_picker(cx);
                        }
                    });
                });
            }))
            .when(!menu && !matches!(kind, Picker::Usage | Picker::Reference | Picker::Shortcuts), |pop| pop.child(
                div()
                    .text_size(px(12.))
                    .text_color(self.palette.muted)
                    .px(px(4.))
                    // Web `.sl-head` centres its text 3px lower in the same 28px band.
                    .when(matches!(kind, Picker::Mention | Picker::Slash), |header| {
                        header.px(px(9.)).pt(px(3.)).mb(px(-3.))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().when(kind == Picker::Mention, |title| title.font_family(CODE_FONT)).child(title))
                    .when(matches!(kind, Picker::Mention | Picker::Slash), |header| {
                        let keys = if kind == Picker::Mention {
                            [("↵", "pick"), ("⇥", tr("open folder")), ("esc", "close")]
                        } else {
                            [("↑↓", "move"), ("⇥", "insert"), ("esc", "close")]
                        };
                        header.child(div().flex().items_center().gap(px(8.)).children(
                            keys.into_iter().enumerate().flat_map(|(index, (key, label))| {
                                let separator = (index > 0)
                                    .then(|| div().text_color(self.palette.muted).child("·"));
                                separator.into_iter().chain(std::iter::once(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .font_family(CODE_FONT)
                                            .rounded(px(5.))
                                            .border_1()
                                            .border_b_2()
                                            .border_color(self.palette.line)
                                            .px(px(5.))
                                            .text_color(self.palette.ink)
                                            .child(key),
                                    )
                                    .child(tr(label))
                                ))
                            }),
                        ))
                    }),
            ))
            .capture_action(cx.listener(|app, _: &Escape, window, cx| {
                app.dismiss_composer_menu(window, cx);
                cx.stop_propagation();
            }));
        let search = picker.search.as_ref();
        let query = search
            .map(|state| state.read(cx).value())
            .unwrap_or_default();
        match kind {
            Picker::SkillsLibrary => unreachable!(),
            Picker::Add => pop = pop.child(self.add_menu_rows(picker.highlight(None), Some(cx))),
            Picker::Mode => pop = pop.child(self.render_composer_modes(cx)),
            Picker::Model => pop = pop.children(self.render_composer_models(&query, search, window, cx)),
            Picker::Attach => {
                let highlight = picker.highlight(None);
                let rows = [
                    (
                        menu_icon(16, "M8 10.5V2.5M4.8 5.6 8 2.5l3.2 3.1M2.5 10.5v2a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-2", 1.4),
                        tr("Upload file"),
                        tr("Images, PDFs and text files go to the model"),
                    ),
                    (
                        menu_icon(16, "M1.8 4.2a1.2 1.2 0 0 1 1.2-1.2h3.2l1.4 1.6H13a1.2 1.2 0 0 1 1.2 1.2v6.2a1.2 1.2 0 0 1-1.2 1.2H3a1.2 1.2 0 0 1-1.2-1.2z", 1.4),
                        tr("Reference file or folder"),
                        tr("Any file or folder; the agent gets its path"),
                    ),
                ];
                pop = pop.children(rows.into_iter().enumerate().map(|(index, (icon, title, detail))| {
                    self.composer_menu_row(
                        ("attach-option", index),
                        Some(icon),
                        title,
                        Some(detail.into()),
                        None,
                        highlight == Some(index),
                        (15., 13.),
                    )
                    .role(gpui::Role::MenuItem)
                    .aria_label(title)
                    .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                        app.hover_composer_row(index, *on, cx)
                    }))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.activate_composer_row(index, window, cx)
                    }))
                }));
            }
            Picker::Usage => pop = pop.child(self.render_composer_usage(cx)),
            Picker::Reference => pop = pop.child(self.render_reference_picker(window, cx)),
            Picker::Mcp => {
                pop = pop
                    .children(search.map(|s| Input::new(s).aria_label(tr("Search MCP servers"))))
                    .child(self.render_composer_mcp(&query, window, cx))
            }
            Picker::Shortcuts => {
                let group = |key| div().flex().flex_none().items_center().gap(px(4.)).child(self.composer_kbd(key));
                pop = pop.w_auto().px(px(12.)).py(px(8.)).max_w(px(390.).min(viewport - px(24.)).max(px(0.))).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(5.))
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .text_color(p.muted)
                        .child(group("⇧↵").child(tr("new line")))
                        .child("·")
                        .child(group("-").child(tr("or")).child(self.composer_kbd("1.")).child(tr("list")))
                        .child("·")
                        .child(group("ctrl ↵").child(tr("always sends"))),
                )
            }
            Picker::Mention | Picker::Slash | Picker::Skills => {
                let list_height = if typed {
                    let room_above = anchors.composer.get().map_or(px(360.), |bounds| {
                        (bounds.top() - px(if search.is_some() { 72. } else { 62. })).max(px(0.))
                    });
                    px(360.).min(window.viewport_size().height * 0.5).min(room_above)
                } else {
                    px(360.)
                };
                let options = div()
                    .id("composer-picker-options")
                    .track_scroll(&picker.scroll)
                    .overflow_y_scroll()
                    .max_h(list_height)
                    .flex()
                    .flex_col()
                    .gap(px(0.))
                    .children(picker.rows.iter().enumerate().map(|(index, row)| {
                        let row_title = if row.title == "Use this folder" {
                            tr("Use this folder")
                        } else {
                            &row.title
                        };
                        let row_detail = match &row.choice {
                            Choice::Command { name, app: true, .. } => app_command(name)
                                .map_or(row.detail.as_str(), |command| tr(command.description)),
                            _ if row.detail == "Agent" => tr("Agent"),
                            _ => &row.detail,
                        };
                        let title = row.hint.as_ref().map_or_else(
                            || row_title.to_owned(),
                            |hint| format!("{row_title} {hint}"),
                        );
                        let search_folder = matches!(&row.choice, Choice::Reference {
                            folder: true, drill: false, path
                        } if picker.token.as_ref().is_some_and(|token| path != &token.query));
                        let selected = index == picker.selected;
                        let choice = if typed {
                            let folder =
                                matches!(&row.choice, Choice::Reference { folder: true, .. });
                            let reference = matches!(&row.choice, Choice::Reference { .. });
                            Button::new(("pick-option", index)).cursor_pointer()
                                .custom(gpui_component::button::ButtonCustomVariant::new(cx)
                                    .foreground(p.ink))
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .h(px(if folder { 34. } else if reference { 28. } else { 46. }))
                                .px(px(8.))
                                .py(px(if reference { 2. } else { 6. }))
                                .rounded(px(8.))
                                .accessibility_label(title.clone())
                                .child(
                                    div()
                                        .min_w_0()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .items_start()
                                        .child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .font_family(CODE_FONT)
                                                .text_size(self.text_scale.reading_size(TypeRole::Ui))
                                                .children(reference.then(|| {
                                                    gpui_component::Icon::new(if folder {
                                                        IconName::Folder
                                                    } else {
                                                        IconName::File
                                                    })
                                                    .size(px(14.))
                                                    .text_color(self.palette.muted)
                                                }))
                                                // The web keeps the whole command name and cuts the arguments.
                                                .child(
                                                    div()
                                                        .when(reference, |title| title.min_w_0().truncate())
                                                        .when(!reference, |title| title.flex_none())
                                                        .child(row_title.to_owned()),
                                                )
                                                .children(row.hint.clone().map(|hint| {
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_color(self.palette.muted)
                                                        .child(hint)
                                                }))
                                                .children((folder && !search_folder && row.title != "Use this folder").then(|| {
                                                    gpui_component::Icon::new(
                                                        IconName::ChevronRight,
                                                    )
                                                    .size(px(12.))
                                                    .ml_auto()
                                                    .text_color(self.palette.muted)
                                                })),
                                        )
                                        .children((!reference && !row.detail.is_empty()).then(
                                            || {
                                                div()
                                                    .w_full()
                                                    .max_w_full()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(self.text_scale.reading_size(TypeRole::Meta))
                                                    .text_color(self.palette.muted)
                                                    .child(row_detail.to_owned())
                                            },
                                        )),
                                )
                        } else {
                            self.composer_option(
                                ("pick-option", index),
                                title,
                                row_detail.to_owned(),
                                index == picker.selected,
                            )
                        }
                        .w_full()
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.choose_composer_row(index, false, window, cx);
                            },
                        ));
                        div()
                            .flex()
                            .flex_col()
                            .children(row.group.map(|group| {
                                // Web `.sl-gh`: 12px, padding 8px 10px 3px.
                                div()
                                    .px(px(9.))
                                    .pt(px(8.))
                                    .pb(px(3.))
                                    .text_size(px(12.))
                                    .text_color(self.palette.muted)
                                    .child(tr(group))
                            }))
                            .child(
                                div()
                                    .id(("composer-row", index))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .when(typed, |option| {
                                        option.role(gpui::Role::ListBoxOption)
                                            .aria_selected(selected)
                                            .when(selected, |option| option.bg(p.soft).rounded(px(8.)))
                                            .on_mouse_move(cx.listener(move |app, _, _, cx| {
                                                let picker = &mut app.composer_ui.picker;
                                                if picker.open == Some(kind) && index < picker.rows.len() && picker.selected != index {
                                                    picker.selected = index;
                                                    cx.notify();
                                                }
                                            }))
                                    })
                                    .child(div().flex_1().min_w_0().child(choice))
                                    .children(search_folder.then(|| {
                                        Button::new(("open-mention-folder", index)).cursor_pointer()
                                            .small()
                                            .ghost()
                                            .w(px(24.))
                                            .h(px(22.))
                                            .rounded(px(6.))
                                            .icon(IconName::ChevronRight)
                                            .tooltip(tr("Open folder"))
                                            .accessibility_label(trf(
                                                "Open folder {name}",
                                                &[("name", &row.title)],
                                            ))
                                            .on_click(cx.listener(move |app, _, window, cx| {
                                                app.choose_composer_row(index, true, window, cx);
                                            }))
                                    })),
                            )
                    }))
                    .children(picker.status.as_ref().map(|status| {
                        div()
                            .p(px(10.))
                            .text_size(self.text_scale.reading_size(TypeRole::Meta))
                            .text_color(self.palette.faint)
                            .child(picker_status(status).to_owned())
                    }));
                pop = pop
                    .children(search.map(|search| Input::new(search).aria_label(title)))
                    .capture_action(cx.listener(|app, _: &IndentInline, window, cx| {
                        if let Some(search) = &app.composer_ui.picker.search
                            && search.update(cx, |search, cx| {
                                search.marked_text_range(window, cx).is_none()
                            })
                            && app.choose_composer_row(
                                app.composer_ui.picker.selected,
                                true,
                                window,
                                cx,
                            )
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|app, _: &MoveUp, window, cx| {
                        if app.composer_ui.picker.search.is_some() {
                            app.move_composer_picker(-1, window, cx);
                        }
                    }))
                    .capture_action(cx.listener(|app, _: &MoveDown, window, cx| {
                        if app.composer_ui.picker.search.is_some() {
                            app.move_composer_picker(1, window, cx);
                        }
                    }))
                    .capture_action(cx.listener(|app, _: &Enter, window, cx| {
                        let picker = &app.composer_ui.picker;
                        if let Some(search) = &picker.search
                            && search.update(cx, |search, cx| {
                                search.marked_text_range(window, cx).is_none()
                            })
                            && app.choose_composer_row(picker.selected, false, window, cx)
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .child(options);
            }
        }
        let pop = if picker.add_handoff.is_some() {
            pop.when_some(handoff, |pop, (opacity, _, _)| pop.opacity(opacity)).into_any_element()
        } else if cx.reduce_motion() || self.lite_mode() || !window.is_visible() || matches!(kind, Picker::Mention | Picker::Slash) {
            pop.into_any_element()
        } else {
            // translateY(4px) scale(.98), from the corner nearest the trigger.
            pop.with_animation(
                ("composer-picker-enter", kind as usize),
                Animation::new(Duration::from_millis(180)),
                move |pop, progress| {
                    let shift = 1. - crate::dock::css_out(progress);
                    let pop = match placed {
                        Some((bottom, left, _)) => pop.bottom(bottom - px(4. * shift)).left(
                            left + if from_plus { px(0.) } else { px(width * 0.02 * shift) },
                        ),
                        None => pop.mb(px(8. - 4. * shift)),
                    };
                    pop.when(kind != Picker::Shortcuts, |pop| pop.w(px(width * (1. - 0.02 * shift))))
                        .opacity(crate::dock::css_ease((progress * 1.2).min(1.)))
                },
            ).into_any_element()
        };
        let layer = if self.composer_focus_layered() { super::focus::PANEL_LAYER + 1 } else { 1 };
        Some(gpui::deferred(pop).with_priority(layer).into_any_element())
    }
}
