use crate::i18n::{tr, trf};
use crate::{
    conversation::local_time,
    protocol::{ClientMessage, LogSource, LogSourceInfo, ProcRow, ProcRowOwnerKind, ProcState, ServerMessage},
    shell::Desktop,
    theme::{
        CODE_FONT, TypeRole,
        focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
    },
};
use gpui::{
    AnyElement, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment,
    ListState, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, list,
    prelude::FluentBuilder, px,
};
use gpui_base::{SelectableText, TextSelection, TextSelectionHandle};
use std::{
    borrow::Cow, cell::OnceCell, collections::{HashMap, HashSet}, ops::Range, rc::Rc,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    tooltip::Tooltip,
};
use gpui_kit_assets::IconName;

pub(super) struct ProcessLog {
    session: String,
    task: String,
    text: String,
    sources: Vec<LogSourceInfo>,
    shown: String,
    source: Option<LogSource>,
    path: Option<String>,
    truncated: bool,
    quiet: Option<(f64, bool)>,
    // The source the user picked; replies for the previous one are dropped until it lands.
    wanted: Option<String>,
    mode: LogMode,
    raw: bool,
    filter: Level,
    folds: HashMap<SharedString, bool>,
    nodes: Vec<LogNode>,
    counts: [usize; 3],
    lines: Rc<Vec<LogRow>>,
    excerpt: Option<String>,
    list: ListState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogMode { Focus, Agent, Work }

struct FocusLog {
    desktop: gpui::WeakEntity<Desktop>,
    session: String,
    task: String,
}

impl FocusLog {
    fn matches(&self, log: &ProcessLog) -> bool {
        log.mode == LogMode::Focus && log.session == self.session && log.task == self.task
    }
}

impl Render for FocusLog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl FocusLog {
    fn render_content(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let Some(desktop) = self.desktop.upgrade() else { return div().into_any_element() };
        let app = desktop.read(cx);
        app.panel_ui.process_log.as_ref().filter(|log| self.matches(log))
            .map_or_else(|| div().into_any_element(), |log| {
                app.render_log(log, super::agent::now_ms(), self.desktop.clone())
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level { All, Warning, Error }

struct LogNode {
    key: SharedString,
    text: SharedString,
    level: Level,
    repeats: usize,
    children: Option<Vec<LogNode>>,
    source: Range<usize>,
}

struct LogRow {
    text: SharedString,
    level: Level,
    repeats: usize,
    depth: usize,
    group: Option<(SharedString, bool)>,
    source: Range<usize>,
    selection: OnceCell<TextSelectionHandle>,
}

impl LogNode {
    fn terminal_text(raw: &str) -> Cow<'_, str> {
        let raw = raw.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default();
        if !raw.contains('\x1b') {
            return Cow::Borrowed(raw);
        }
        let mut text = String::with_capacity(raw.len());
        let mut chars = raw.chars();
        while let Some(ch) = chars.next() {
            if ch != '\x1b' {
                text.push(ch);
                continue;
            }
            match chars.next() {
                Some('[') => {
                    for ch in chars.by_ref() {
                        if ('@'..='~').contains(&ch) { break; }
                    }
                }
                Some(']') => {
                    let mut escape = false;
                    for ch in chars.by_ref() {
                        if ch == '\x07' || (escape && ch == '\\') { break; }
                        escape = ch == '\x1b';
                    }
                }
                _ => {}
            }
        }
        Cow::Owned(text)
    }

    fn level(value: &str) -> Level {
        match value.trim_matches(['[', ']', ':', '!']).to_ascii_uppercase().as_str() {
            "WARN" | "WARNING" => Level::Warning,
            "ERROR" | "ERR" | "FATAL" | "PANIC" => Level::Error,
            _ => Level::All,
        }
    }

    fn line(raw: &str) -> Self {
        let mut message = raw;
        let mut level = Level::All;
        if raw.starts_with('{')
            && let Ok(json) = serde_json::from_str::<serde_json::Value>(raw)
            && let Some(text) = json.get("msg").or_else(|| json.get("message"))
                .or_else(|| json.pointer("/fields/message")).and_then(serde_json::Value::as_str)
        {
            let severity = json.get("level").or_else(|| json.get("lvl")).or_else(|| json.get("severity"));
            let level = severity.map_or(Level::All, |severity| {
                match severity.as_u64() {
                    Some(50..) => Level::Error,
                    Some(40..) => Level::Warning,
                    _ => Self::level(severity.as_str().unwrap_or("")),
                }
            });
            return Self::event(text, level);
        }
        let mut prefix = raw;
        for (index, word) in raw.split_whitespace().take(3).enumerate() {
            prefix = prefix.trim_start();
            prefix = &prefix[word.len()..];
            let severity = Self::level(word);
            let tag = word.trim_matches(['[', ']', ':', '!']);
            let leading_label = index == 0 && word.ends_with(':');
            if (severity != Level::All && (leading_label || tag.bytes().all(|ch| ch.is_ascii_uppercase())))
                || matches!(tag, "INFO" | "DEBUG" | "TRACE")
            {
                level = severity;
                message = prefix.trim_start();
                break;
            }
            if !word.starts_with(|ch: char| ch.is_ascii_digit() || ch == '[')
                && !word.chars().all(char::is_alphabetic) {
                break;
            }
        }
        if message == raw && (raw.contains("panicked at") || raw.starts_with("Traceback")
            || raw.starts_with("Uncaught ") || raw.starts_with("TypeError:")
            || raw.starts_with("ReferenceError:") || raw.starts_with("SyntaxError:"))
        {
            level = Level::Error;
        }
        if let Some((target, rest)) = message.split_once(' ')
            && target.contains("::") && target.ends_with(':')
        {
            message = rest.trim_start();
        }
        Self::event(message, level)
    }

    fn event(message: &str, level: Level) -> Self {
        let mut key = String::with_capacity(message.len());
        let mut digits = false;
        for ch in message.chars() {
            if ch.is_ascii_digit() {
                if !digits { key.push('#'); }
                digits = true;
            } else {
                key.push(ch);
                digits = false;
            }
        }
        Self {
            key: key.into(), text: message.to_owned().into(), level, repeats: 1,
            children: None, source: 0..0,
        }
    }

    fn push(nodes: &mut Vec<Self>, mut node: Self) {
        let start = nodes.len().saturating_sub(12);
        if let Some(at) = nodes[start..].iter().rposition(|prev| {
            prev.key == node.key && prev.level == node.level
                && prev.children.is_some() == node.children.is_some()
        }) {
            let prev = nodes.remove(start + at);
            node.repeats += prev.repeats;
        }
        nodes.push(node);
    }

    fn parse(text: &str, truncated: bool) -> Vec<Self> {
        let mut root = Vec::new();
        let mut stack: Vec<Self> = Vec::new();
        let close = |root: &mut Vec<Self>, stack: &mut Vec<Self>, end| {
            if let Some(mut group) = stack.pop() {
                group.source.end = end;
                let children = group.children.as_ref().expect("span children");
                group.level = children.iter().map(|node| node.level).max().unwrap_or(Level::All);
                // Hash the structure once per group so nested repeats stay linear.
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut shape = DefaultHasher::new();
                group.key.hash(&mut shape);
                for child in children {
                    child.key.hash(&mut shape);
                    (child.level as u8).hash(&mut shape);
                }
                group.key = format!("{:x}", shape.finish()).into();
                Self::push(stack.last_mut().and_then(|parent| parent.children.as_mut()).unwrap_or(root), group);
            }
        };
        let mut offset = 0;
        for segment in text.split_inclusive('\n') {
            let start = offset;
            offset += segment.len();
            if start == 0 && truncated { continue; }
            let raw = segment.trim_end_matches('\n');
            let clean = Self::terminal_text(raw);
            let raw = clean.trim();
            if raw.is_empty() { continue; }
            if let Some(head) = raw.strip_prefix("└─┐").or_else(|| raw.strip_prefix('┐'))
                && stack.len() < 32
            {
                let path = head.split_once('{').map_or(head, |(path, _)| path).trim();
                let title = head.split_once("otel.name=").and_then(|(_, tail)| tail.strip_prefix('"'))
                    .and_then(|tail| tail.split_once('"').map(|(name, _)| name.replace('.', " · ")))
                    .unwrap_or_else(|| path.rsplit("::").next().unwrap_or(path).replace(['_', '.'], " "));
                stack.push(Self {
                    key: title.clone().into(), text: title.into(), level: Level::All,
                    repeats: 1, children: Some(Vec::new()), source: start..offset,
                });
            } else if matches!(raw, "┘" | "┌─┘") {
                close(&mut root, &mut stack, offset);
            } else {
                let line = raw.trim_start_matches(['├', '└', '│', '─']).trim_start();
                let nodes = stack.last_mut().and_then(|group| group.children.as_mut()).unwrap_or(&mut root);
                let mut node = Self::line(line);
                node.source = start..offset;
                Self::push(nodes, node);
            }
        }
        while !stack.is_empty() {
            close(&mut root, &mut stack, offset);
        }
        root
    }

    fn rows(nodes: &[Self], folds: &HashMap<SharedString, bool>, filter: Level, trail: &str, depth: usize, rows: &mut Vec<LogRow>) {
        for (index, node) in nodes.iter().enumerate() {
            if let Some(children) = &node.children {
                let path: SharedString = if trail.is_empty() { node.text.clone() }
                    else { format!("{trail} › {}", node.text).into() };
                let open = folds.get(&path).copied().unwrap_or(node.level != Level::All || (depth == 0 && index + 1 == nodes.len()));
                if filter == Level::All {
                    rows.push(LogRow { text: node.text.clone(), level: node.level, repeats: node.repeats, depth,
                        group: (!children.is_empty()).then(|| (path.clone(), open)),
                        source: node.source.clone(),
                        selection: OnceCell::new(),
                    });
                }
                if open || filter != Level::All {
                    Self::rows(children, folds, filter, &path, depth + 1, rows);
                }
            } else if node.level >= filter {
                rows.push(LogRow {
                    text: if filter != Level::All && !trail.is_empty() {
                        format!("{} · {trail}", node.text).into()
                    } else { node.text.clone() },
                    level: node.level, repeats: node.repeats,
                    depth: if filter == Level::All { depth } else { 0 }, group: None,
                    source: node.source.clone(), selection: OnceCell::new(),
                });
            }
        }
    }

    fn count(nodes: &[Self], counts: &mut [usize; 3]) {
        for node in nodes {
            if let Some(children) = &node.children {
                Self::count(children, counts);
            } else {
                counts[0] += 1;
                if node.level != Level::All { counts[node.level as usize] += 1; }
            }
        }
    }
}

impl ProcessLog {
    fn new(session: String, task: String, mode: LogMode) -> Self {
        Self {
            session,
            task,
            text: String::new(),
            sources: Vec::new(),
            shown: String::new(),
            source: None,
            path: None,
            truncated: false,
            quiet: None,
            wanted: None,
            mode,
            raw: false,
            filter: Level::All,
            folds: HashMap::new(),
            nodes: Vec::new(),
            counts: [0; 3],
            lines: Rc::default(),
            excerpt: None,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
        }
    }

    fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.nodes = LogNode::parse(text, self.truncated);
        self.counts = [0; 3];
        LogNode::count(&self.nodes, &mut self.counts);
        self.refresh_rows(true);
    }

    fn refresh_rows(&mut self, follow_updates: bool) {
        if !follow_updates {
            self.excerpt = None;
        }
        let top = self.list.logical_scroll_top();
        let end = self.lines.len();
        let follow = follow_updates && (top.item_ix >= end || self.list.bounds_for_item(end.saturating_sub(1))
            .is_some_and(|last| last.bottom() <= self.list.viewport_bounds().bottom() + px(8.)));
        let mut rows = Vec::new();
        if self.raw {
            rows.extend(self.text.lines().map(|line| LogRow {
                text: {
                    let line = LogNode::terminal_text(line);
                    if line.is_empty() { " ".into() } else { line.into_owned().into() }
                },
                level: Level::All, repeats: 1, depth: 0, group: None,
                source: 0..0, selection: OnceCell::new(),
            }));
        } else {
            LogNode::rows(&self.nodes, &self.folds, self.filter, "", 0, &mut rows);
        }
        for (previous, row) in self.lines.iter().zip(&rows) {
            if previous.text == row.text && previous.source == row.source
                && let Some(selection) = previous.selection.get()
            {
                let _ = row.selection.set(selection.clone());
            }
        }
        self.list.splice(0..end, rows.len());
        self.lines = Rc::new(rows);
        if follow {
            self.list.scroll_to_end();
        } else {
            self.list.scroll_to(top);
        }
    }

    pub(super) fn observe(&mut self, message: &ServerMessage) {
        let ServerMessage::ProcLog {
            session_id,
            task_id,
            sources,
            shown,
            source,
            path,
            text,
            truncated,
            quiet,
            ..
        } = message
        else {
            return;
        };
        if self.session != *session_id
            || self.task != *task_id
            || self.wanted.as_ref().is_some_and(|wanted| {
                wanted != shown && sources.iter().any(|source| &source.key == wanted)
            })
        {
            return;
        }
        self.wanted = None;
        if self.shown != *shown {
            self.list.scroll_to_end();
            self.folds.clear();
            self.filter = Level::All;
            self.excerpt = None;
        }
        self.sources.clone_from(sources);
        self.shown.clone_from(shown);
        self.source = Some(source.clone());
        self.path.clone_from(path);
        self.quiet = quiet.as_ref().map(|quiet| (super::agent::now_ms() - quiet.ms, quiet.exact));
        if let Some(truncated) = truncated {
            self.truncated = *truncated;
        }
        if let Some(text) = text {
            self.set_text(text);
        }
    }

    fn watch(&self, source: Option<String>) -> ClientMessage {
        ClientMessage::WatchLog {
            session_id: self.session.clone(),
            task_id: Some(self.task.clone()),
            source,
        }
    }

    fn selected_excerpt(&self, window: &mut Window, cx: &mut gpui::App) -> Option<String> {
        let visible = TextSelection::selected_text(window, cx);
        if visible.trim().is_empty() {
            return None;
        }
        let selections = self.lines.iter().filter_map(|row| {
            let handle = row.selection.get()?;
            Some((row, handle, handle.snapshot(cx)?))
        });
        let inside = |id| selections.clone().any(|(_, handle, _)| Some(handle.entity_id()) == id);
        let (_, _, snapshot) = selections.clone().next()?;
        if !inside(snapshot.anchor().entity_id()) || !inside(snapshot.cursor().entity_id()) {
            return None;
        }
        if self.raw {
            return Some(visible);
        }
        let mut excerpt = String::new();
        for (row, _, _) in selections {
            let text = &self.text[row.source.clone()];
            if row.group.as_ref().is_some_and(|(_, open)| *open) {
                if let Some(header) = text.lines().next() {
                    excerpt.push_str(header);
                    excerpt.push('\n');
                }
            } else {
                excerpt.push_str(text);
            }
        }
        Some(excerpt)
    }
}

impl Desktop {
    pub(super) fn processes(&self) -> impl Iterator<Item = &ProcRow> {
        self.store.current.as_ref()
            .and_then(|session| self.store.panels.get(session))
            .into_iter()
            .flat_map(|panel| &panel.procs)
    }

    pub(super) fn render_process_panel(&self, cx: &Context<Self>) -> AnyElement {
        let query = self.work_query(cx);
        let now = super::agent::now_ms();
        if self.panel_ui.expanded {
            return self.render_work_processes(&query, now, cx);
        }
        let p = self.palette;
        let scroll = self.panel_ui.process_rows_scroll.clone();
        div().relative().flex_1().min_h_0()
            .child(div().id("compact-process-scroll").track_scroll(&scroll)
                .size_full().overflow_y_scroll().px(px(9.)).pb(px(8.))
                .child(self.render_processes(None, &query, now, cx).unwrap_or_else(|| div()
                .p(px(6.))
                .text_color(p.muted)
                .child(tr("No processes yet"))
                .into_any_element())))
            .child(super::task_header::scroll_top_fade(scroll.clone(), p.surface))
            .child(crate::dock::menu_bottom_fade(scroll, p.surface, 28.))
            .into_any_element()
    }

    fn work_processes<'a>(&'a self, query: &'a str) -> impl Iterator<Item = &'a ProcRow> {
        let cleared = self.store.current.as_ref().and_then(|id| self.panel_ui.process_cleared.get(id));
        self.processes().filter(move |proc| {
            (proc.state == ProcState::Running || cleared.and_then(|ids| ids.get(&proc.id)) != Some(&proc.started_at))
                && (query.is_empty()
                    || proc.command.to_lowercase().contains(query)
                    || proc.label.as_ref().is_some_and(|label| label.to_lowercase().contains(query))
                    || proc.owner.as_ref().is_some_and(|owner| owner.label.to_lowercase().contains(query)))
        })
    }

    pub(super) fn sync_work_process(&mut self, cx: &mut Context<Self>) {
        if self.panel_ui.process_log.as_ref().is_some_and(|log| log.mode == LogMode::Focus) {
            return;
        }
        let current = self.panel_ui.process_log.as_ref().filter(|log| log.mode == LogMode::Work);
        let active = self.panel_ui.expanded && self.panel == super::PanelId::Processes && self.can_write();
        let query = self.work_query(cx);
        let selected = if active && let Some(session) = self.store.current.as_ref() {
            let rows = || self.work_processes(&query);
            let explicit = self.panel_ui.work_process_pick.as_ref()
                .filter(|(owner, _)| owner == session)
                .and_then(|(_, task)| rows().find(|proc| &proc.id == task));
            let picked = explicit.or_else(|| rows().max_by(|left, right| {
                (left.state == ProcState::Running).cmp(&(right.state == ProcState::Running))
                    .then_with(|| left.started_at.total_cmp(&right.started_at))
            }));
            picked.map(|proc| (session, &proc.id))
        } else { None };
        if let Some((session, task)) = selected {
            if !current.is_some_and(|log| &log.session == session && &log.task == task) {
                self.watch_work_process(session.clone(), task.clone(), cx);
            }
        } else if current.is_some() {
            self.unwatch_process_log();
        }
        if !active {
            self.panel_ui.work_process_pick = None;
            self.panel_ui.process_rows_focus.get_mut().clear();
        }
    }

    fn pick_work_process(&mut self, session: String, task: String, cx: &mut Context<Self>) {
        self.panel_ui.work_process_pick = Some((session.clone(), task.clone()));
        self.watch_work_process(session, task, cx);
    }

    fn watch_work_process(&mut self, session: String, task: String, cx: &mut Context<Self>) {
        if self.panel_ui.process_log.as_ref().is_some_and(|log| log.mode == LogMode::Work && log.session == session && log.task == task) {
            return;
        }
        self.unwatch_process_log();
        self.start_process_log(ProcessLog::new(session, task, LogMode::Work), cx);
    }

    fn render_work_processes(&self, query: &str, now: f64, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let selected = self.panel_ui.process_log.as_ref().filter(|log| log.mode == LogMode::Work && self.is_selected(&log.session));
        let mut rows: Vec<_> = self.work_processes(query).collect();
        let selected = selected.filter(|log| rows.iter().any(|proc| proc.id == log.task));
        rows.sort_by(|a, b| a.started_at.total_cmp(&b.started_at));
        let mut focus = self.panel_ui.process_rows_focus.borrow_mut();
        let visible: HashSet<_> = rows.iter().map(|proc| proc.id.as_str()).collect();
        focus.retain(|id, _| visible.contains(id.as_str()));
        for proc in &rows {
            focus.entry(proc.id.clone()).or_insert_with(|| cx.focus_handle());
        }
        let mut list = div().id("work-process-list").role(Role::ListBox).aria_label(tr("Processes"))
            .flex_1().min_h_0().track_scroll(&self.panel_ui.process_rows_scroll).overflow_y_scroll().p(px(8.));
        if rows.is_empty() {
            list = list.child(div().p(px(6.)).text_color(p.muted)
                .child(if query.is_empty() { tr("No processes yet").to_owned() } else { trf("No process matches “{query}”", &[("query", &query)]) }));
        }
        if let Some(session) = self.store.current.as_ref() {
            list = list.children(rows.iter().enumerate().map(|(index, proc)| {
                let (label, color) = match proc.state {
                    ProcState::Running => (tr("Running"), p.accent_text),
                    ProcState::Done => (tr("Done"), p.appearance.color("--green").unwrap_or(p.muted)),
                    ProcState::Failed => (tr("Failed"), p.red),
                    _ => (tr("Stopped"), p.muted),
                };
                let on = selected.is_some_and(|log| log.task == proc.id);
                let id = proc.id.clone();
                let key_id = id.clone();
                let session = session.clone();
                let key_session = session.clone();
                let prev = index.saturating_sub(1);
                let next = (index + 1).min(rows.len() - 1);
                let prev = (prev, rows[prev].id.clone());
                let next = (next, rows[next].id.clone());
                let owner = proc.owner.as_ref().map(|owner| if owner.kind == ProcRowOwnerKind::Main { tr("Main session") } else { owner.label.as_str() });
                let status = owner.map_or_else(|| label.to_owned(), |owner| format!("{label} · {owner}"));
                div().id(id.clone()).role(Role::ListBoxOption).aria_selected(on)
                    .aria_label(format!("{}, {status}", process_name(proc)))
                    .track_focus(&focus[&id]).tab_stop(true).cursor_pointer()
                    .flex().items_center().gap(px(8.)).p(px(8.)).rounded(px(7.))
                    .when(on, |row| row.bg(p.soft)).hover(|row| row.bg(p.hover))
                    .focus_visible(|row| row.border_1().border_color(p.accent))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
                    .child(div().min_w_0().flex_1().flex().flex_col()
                        .child(div().truncate().child(one_line(process_name(proc))))
                        .child(div().truncate().text_size(self.text_scale.size(TypeRole::Meta)).text_color(color).child(status)))
                    .child(div().flex_none().text_size(self.text_scale.size(TypeRole::Meta)).text_color(p.muted)
                        .child(super::duration(run_ms(proc, now))))
                    .on_click(cx.listener(move |app, _, _, cx| app.pick_work_process(session.clone(), id.clone(), cx)))
                    .on_key_down(cx.listener(move |app, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.modified() { return; }
                        let (index, target) = match event.keystroke.key.as_str() {
                            "up" => &prev,
                            "down" => &next,
                            "enter" | "space" => {
                                app.pick_work_process(key_session.clone(), key_id.clone(), cx);
                                window.prevent_default();
                                cx.stop_propagation();
                                return;
                            }
                            _ => return,
                        };
                        if let Some(focus) = app.panel_ui.process_rows_focus.borrow().get(target) {
                            focus.focus(window, cx);
                        }
                        app.panel_ui.process_rows_scroll.scroll_to_item(*index);
                        app.pick_work_process(key_session.clone(), target.clone(), cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }))
            }));
        }
        if let Some(log) = selected {
            super::WorkSplit {
                files: false, list: list.into_any_element(), border: p.soft,
                detail: self.render_log(log, now, cx.weak_entity()),
            }.into_any_element()
        } else {
            list.into_any_element()
        }
    }

    pub(super) fn render_processes(
        &self,
        agent_id: Option<&str>,
        query: &str,
        now: f64,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.store.current.as_ref()?;
        let cleared = self.panel_ui.process_cleared.get(session);
        let inline = agent_id.is_some();
        let rows = self.processes().filter(|proc| {
            agent_id.is_none_or(|id| proc.owner.as_ref().and_then(|owner| owner.id.as_deref()) == Some(id))
        }).filter(|proc| {
            (inline || proc.state == ProcState::Running
                || cleared.and_then(|ids| ids.get(&proc.id)) != Some(&proc.started_at))
                && (query.is_empty()
                    || proc.command.to_lowercase().contains(query)
                    || proc.label.as_ref().is_some_and(|label| label.to_lowercase().contains(query))
                    || proc.owner.as_ref().is_some_and(|owner| owner.label.to_lowercase().contains(query)))
        });
        let mut rows: Vec<&ProcRow> = rows.collect();
        let empty = rows.is_empty();
        if inline && empty {
            return None;
        }
        // With more than one owner, rows split into one section per owner, in order of each owner's first process.
        let owner_key = |proc: &ProcRow| match &proc.owner {
            None => String::from("main"),
            Some(owner) if owner.kind == ProcRowOwnerKind::Main => String::from("main"),
            Some(owner) => format!("{:?}:{}", owner.kind, owner.id.as_deref().unwrap_or(&owner.label)),
        };
        let mut order: Vec<String> = Vec::new();
        for proc in &rows {
            let key = owner_key(proc);
            if !order.contains(&key) {
                order.push(key);
            }
        }
        let grouped = !inline && order.len() > 1;
        let counts: Vec<(String, usize, usize)> = order.iter().map(|key| {
            let members = rows.iter().filter(|proc| owner_key(proc) == *key);
            let running = members.clone().filter(|proc| proc.state == ProcState::Running).count();
            (key.clone(), members.count(), running)
        }).collect();
        if grouped {
            rows.sort_by_key(|proc| order.iter().position(|key| *key == owner_key(proc)));
        }
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let ui = self.text_scale.size(TypeRole::Ui);
        let mut groups: Vec<(String, Vec<&ProcRow>)> = Vec::new();
        for proc in rows {
            let key = owner_key(proc);
            match groups.last_mut() {
                Some((last, members)) if *last == key || !grouped => members.push(proc),
                _ => groups.push((key, vec![proc])),
            }
        }
        let lite = self.lite_mode();
        let head = |key: &str, first: &ProcRow, open: bool| {
            let members = counts.iter().find(|(k, _, _)| k == key).map_or(0, |(_, n, _)| *n);
            let running = counts.iter().find(|(k, _, _)| k == key).map_or(0, |(_, _, r)| *r);
            let (kind, label) = owner_kind_label(first);
            let fold_key = (session.to_owned(), key.to_owned());
            div()
                .id(SharedString::from(format!("process-group-{key}")))
                .role(Role::Button)
                .aria_label(trf("{name}, {members} processes", &[("name", &label.as_deref().unwrap_or(kind)), ("members", &members)]))
                .aria_expanded(open)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !app.panel_ui.process_folded.remove(&fold_key) {
                        app.panel_ui.process_folded.insert(fold_key.clone());
                    }
                    cx.notify();
                }))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(6.))
                .rounded(px(7.))
                .bg(p.surface)
                .hover(|head| head.bg(p.hover))
                .border_1()
                .border_color(gpui::transparent_black())
                .focus_visible(|head| head.border_color(p.accent))
                .min_w_0()
                .text_size(meta)
                .child(
                    div().flex_none().size(px(20.)).rounded(px(6.)).bg(p.soft)
                        .flex().items_center().justify_center()
                        .text_color(p.ink).font_weight(FontWeight::BOLD).text_size(px(10.))
                        .child(&kind[..1]),
                )
                .child(
                    div().min_w_0().truncate().text_size(ui).text_color(p.ink)
                        .font_weight(FontWeight::SEMIBOLD).child(label.clone().unwrap_or_else(|| kind.to_owned())),
                )
                .when(label.is_some(), |head| head.child(
                    div().flex_none().px(px(6.)).rounded_full().border_1().border_color(p.line)
                        .text_size(px(10.5)).text_color(p.muted).child(kind.to_uppercase()),
                ))
                .child(
                    div().ml_auto().flex_none().text_color(p.faint).child(if running > 0 {
                        trf("{n} running", &[("n", &running)])
                    } else {
                        members.to_string()
                    }),
                )
                .child(div().flex_none().text_color(p.muted).child(super::task_header::TaskDisclosure { open, lite }))
                .into_any_element()
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .when(inline, |section| {
                    section.max_h(gpui::relative(0.32)).px(px(20.)).pb(px(8.))
                        .border_b_1().border_color(p.soft)
                })
                .when(inline, |section| section.child(
                    div()
                        .flex_none()
                        .px(px(7.))
                        .py(px(4.))
                        .text_size(meta)
                        .text_color(p.muted)
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("Processes")),
                ))
                .child(
                    div()
                        .id("process-rows")
                        .when(inline, |list| list.min_h_0().overflow_y_scroll())
                        .when(empty, |list| {
                            list.child(div().p(px(6.)).text_color(p.muted).child(
                                if query.is_empty() { tr("No processes yet").to_owned() }
                                else { trf("No process matches “{query}”", &[("query", &query)]) },
                            ))
                        })
                        .children(groups.into_iter().enumerate().map(|(index, (key, members))| {
                            let first = members[0];
                            let open = !grouped
                                || !self.panel_ui.process_folded.contains(&(session.to_owned(), key.clone()));
                            let rows = members.into_iter().map(|proc| {
                            let (icon, color, note) = match proc.state {
                                ProcState::Running => (IconName::Circle, p.accent, None),
                                ProcState::Done => (
                                    IconName::Check,
                                    p.appearance.color("--green").unwrap_or(p.muted),
                                    None,
                                ),
                                ProcState::Failed => (
                                    IconName::Close,
                                    p.red,
                                    Some(proc.exit.filter(|exit| *exit != 0.).map_or_else(
                                        || tr("failed").into(),
                                        |exit| trf("exit {code}", &[("code", &exit)]),
                                    )),
                                ),
                                _ => (IconName::Minus, p.muted, Some(tr("stopped").into())),
                            };
                            let name = one_line(process_name(proc));
                            let is_running = proc.state == ProcState::Running;
                            let turn_bash = proc.turn == Some(crate::protocol::ProcRowTurn::Bash);
                            let seconds = (run_ms(proc, now) / 1_000.).max(0.) as u64;
                            let elapsed = super::duration(seconds as f64 * 1_000.);
                            let tip = {
                                let command: SharedString = proc.command.trim().to_owned().into();
                                let label = proc.label.clone().filter(|label| !label.is_empty());
                                let status = note.clone().unwrap_or_else(|| tr(if is_running { "running" } else { "done" }).into());
                                let facts = format!("{elapsed} · {}", local_time::clock(proc.started_at).unwrap_or_default());
                                let owner = proc.owner.as_ref().filter(|_| !grouped || inline).map(|_| {
                                    let (kind, label) = owner_kind_label(proc);
                                    label.map_or_else(|| kind.to_owned(), |label| format!("{kind} · {label}"))
                                });
                                move |window: &mut Window, cx: &mut gpui::App| {
                                    let (command, label, status, facts, owner) =
                                        (command.clone(), label.clone(), status.clone(), facts.clone(), owner.clone());
                                    Tooltip::element(move |_, _| {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.))
                                            .py(px(6.))
                                            .max_w(px(340.))
                                            .text_size(meta)
                                            .child(
                                                div().flex().gap(px(6.)).text_color(p.muted)
                                                    .child(div().text_color(color).child(status.clone()))
                                                    .child("·")
                                                    .child(facts.clone()),
                                            )
                                            .children(label.clone().map(|label| {
                                                div().text_size(ui).text_color(p.ink).font_weight(FontWeight::MEDIUM).child(label)
                                            }))
                                            .child(
                                                div().px(px(10.)).py(px(8.)).rounded(px(7.)).bg(p.soft)
                                                    .font_family(CODE_FONT).text_color(p.ink).line_height(px(18.))
                                                    .line_clamp(10).child(command.clone()),
                                            )
                                            .children(owner.clone().map(|owner| div().text_color(p.faint).child(owner)))
                                    })
                                    .build(window, cx)
                                }
                            };
                            let session = session.to_owned();
                            let stop_session = session.clone();
                            let task = proc.id.clone();
                            let stop_task = task.clone();
                            let title = name.clone();
                            // The server names the main thread in English.
                            let owner = proc.owner.as_ref().map(|owner| if owner.kind == ProcRowOwnerKind::Main {
                                tr("Main session").to_owned()
                            } else {
                                owner.label.clone()
                            });
                            let selected = inline && self.inline_log_task() == Some(proc.id.as_str());
                            let state = note.as_deref().unwrap_or(tr(if is_running { "running" } else { "done" }));
                            let label = owner.as_ref().map_or_else(
                                || format!("{name}, {state}"),
                                |owner| format!("{name}, {owner}, {state}"),
                            );
                            div()
                                .id(format!("process-row-{}", proc.id))
                                .group("process-row")
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child(div().id(format!("process-tip-{}", proc.id)).flex_1().min_w_0().tooltip(tip).child(
                                    Button::new(format!("process-{}", proc.id)).cursor_pointer()
                                        .ghost()
                                        .small()
                                        .w_full()
                                        .min_w_0()
                                        .h(px(32.))
                                        .selected(selected)
                                        .justify_start()
                                        .accessibility_label(label)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(7.))
                                                .w_full()
                                                .min_w_0()
                                                .child(div().flex_none().text_color(color).child(
                                                    if is_running {
                                                        div()
                                                            .size(px(7.))
                                                            .rounded_full()
                                                            .bg(p.accent)
                                                            .into_any_element()
                                                    } else {
                                                        crate::dock::chrome_icon(icon)
                                                            .size(px(11.))
                                                            .into_any_element()
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(ui)
                                                        .when(
                                                            proc.label.as_deref().is_none_or(str::is_empty),
                                                            |label| label.font_family(CODE_FONT).text_size(meta),
                                                        )
                                                        .child(name.clone()),
                                                )
                                                .children(note.map(|note| {
                                                    div()
                                                        .flex_none()
                                                        .text_size(meta)
                                                        .text_color(color)
                                                        .child(note)
                                                }))
                                                // Web `.pr-turn`: a command the turn waits on.
                                                .children((proc.turn.is_some() && is_running).then(|| {
                                                    div().flex_none().px(px(6.)).border_1().border_color(p.line).rounded(px(5.))
                                                        .text_size(meta).line_height(px(18.)).text_color(p.muted)
                                                        .child(tr("in the turn"))
                                                }))
                                                .children(owner.filter(|_| !inline && !grouped).map(|owner| {
                                                    div().flex_none().max_w(px(100.)).truncate().text_size(meta)
                                                        .text_color(p.muted).child(owner)
                                                }))
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(meta)
                                                        .text_color(p.muted)
                                                        .child(elapsed),
                                                ),
                                        )
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            if !inline {
                                                app.open_process_log(session.clone(), task.clone(), title.clone(), window, cx);
                                            } else if app.inline_log_task() == Some(task.as_str()) {
                                                app.close_process_log();
                                                cx.notify();
                                            } else {
                                                app.open_process_log_inline(session.clone(), task.clone(), cx);
                                            }
                                        })),
                                ))
                                .when(is_running, |row| {
                                    row.child(
                                        div()
                                            .id("process-stop")
                                            .opacity(0.)
                                            .group_hover("process-row", |style| style.opacity(1.))
                                            .in_focus(|style| style.opacity(1.))
                                            .child(if turn_bash {
                                                // A foreground Bash cannot stop alone; only the turn that waits on it can.
                                                Button::new(format!("stop-process-{}", proc.id)).cursor_pointer()
                                                    .ghost()
                                                    .xsmall()
                                                    .label(tr("Stop the turn"))
                                                    .disabled(!self.can_write())
                                                    .on_click(cx.listener(move |app, _, _, _| {
                                                        app.request(ClientMessage::Interrupt { session_id: stop_session.clone() });
                                                    }))
                                            } else {
                                                Button::new(format!("stop-process-{}", proc.id)).cursor_pointer()
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::Square)
                                                    .tooltip(tr("Stop"))
                                                    .accessibility_label(trf("Stop {name}", &[("name", &name)]))
                                                    .disabled(!self.can_write())
                                                    .on_click(cx.listener(move |app, _, _, _| {
                                                        app.request(ClientMessage::StopTask {
                                                            session_id: stop_session.clone(),
                                                            task_id: stop_task.clone(),
                                                        });
                                                    }))
                                            }),
                                    )
                                })
                                .into_any_element()
                            });
                            let bottom = Rc::new(std::cell::Cell::new(px(0.)));
                            let measure = bottom.clone();
                            div()
                                .flex()
                                .flex_col()
                                .when(grouped, |group| group.relative()
                                    .when(index > 0, |group| group.mt(px(12.)))
                                    .child(gpui::canvas(
                                        move |bounds, _, _| measure.set(bounds.bottom()),
                                        |_, _, _, _| {},
                                    ).absolute().inset_0())
                                    .child(super::task_header::TaskHeader {
                                        child: Some(head(&key, first, open)),
                                        group_bottom: bottom,
                                        scroll: self.panel_ui.process_rows_scroll.clone(),
                                    }))
                                .when(open, |group| group.child(
                                    div().flex().flex_col().gap(px(4.))
                                        .when(grouped, |rows| rows.ml(px(15.)).pl(px(8.)).border_l_1().border_color(p.line))
                                        .children(rows),
                                ))
                                .into_any_element()
                        })),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn open_process_log(
        &mut self, session: String, task: String, title: String, window: &mut Window, cx: &mut Context<Self>,
    ) {
        self.unwatch_process_log();
        if !self.start_process_log(ProcessLog::new(session.clone(), task.clone(), LogMode::Focus), cx) {
            return;
        }
        let desktop = cx.entity();
        let view = cx.new(|cx: &mut Context<FocusLog>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            FocusLog { desktop: desktop.downgrade(), session: session.clone(), task: task.clone() }
        });
        let close = desktop.downgrade();
        open_focus(
            FocusOverlay::new(title, self.palette, FocusMode::Log, move |_, _, _| view.clone())
                .on_close(move |_, cx| {
                    let _ = close.update(cx, |app, cx| {
                        if app.panel_ui.process_log.as_ref().is_some_and(|log| {
                            log.mode == LogMode::Focus && log.session == session && log.task == task
                        }) {
                            app.unwatch_process_log();
                            app.sync_work_process(cx);
                            cx.notify();
                        }
                    });
                }),
            window,
            cx,
        );
    }

    fn start_process_log(&mut self, log: ProcessLog, cx: &mut Context<Self>) -> bool {
        if !self.request(log.watch(None)) { return false; }
        self.panel_ui.process_log = Some(log);
        cx.notify();
        true
    }

    pub(super) fn open_process_log_inline(&mut self, session: String, task: String, cx: &mut Context<Self>) {
        self.unwatch_process_log();
        self.start_process_log(ProcessLog::new(session, task, LogMode::Agent), cx);
    }

    pub(super) fn inline_log_open(&self) -> bool {
        self.inline_log_task().is_some()
    }

    pub(super) fn inline_log_task(&self) -> Option<&str> {
        self.panel_ui.process_log.as_ref().filter(|log| log.mode == LogMode::Agent).map(|log| log.task.as_str())
    }

    pub(super) fn close_process_log(&mut self) {
        if self.inline_log_open() {
            self.unwatch_process_log();
        }
    }

    fn unwatch_process_log(&mut self) {
        if let Some(log) = self.panel_ui.process_log.take() {
            self.request(ClientMessage::WatchLog { session_id: log.session, task_id: None, source: None });
        }
    }

    pub(super) fn render_inline_log(&self, now: f64, cx: &Context<Self>) -> Option<AnyElement> {
        let log = self.panel_ui.process_log.as_ref().filter(|log| log.mode == LogMode::Agent)?;
        Some(self.render_log(log, now, cx.weak_entity()))
    }

    fn render_log(&self, log: &ProcessLog, now: f64, desktop: gpui::WeakEntity<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let ui = self.text_scale.size(TypeRole::Ui);
        let amber = p.appearance.color("--amber").unwrap_or(p.accent_text);
        let proc = self.store.panels.get(&log.session).and_then(|panel| panel.procs.iter().find(|proc| proc.id == log.task));
        let name = proc.map_or(log.task.as_str(), process_name);
        let info = match log.source.as_ref() {
            Some(LogSource::Live) => tr("Live output from the CLI, last 8 KB").to_owned(),
            Some(LogSource::File) => tr("Read from the output file the SDK reported").to_owned(),
            Some(LogSource::Summary) => tr("Task summary from the SDK").to_owned(),
            Some(LogSource::Redirect) => trf("Read from {path}", &[("path", &log.path.as_deref().unwrap_or(tr("the output file")))]),
            _ => String::new(),
        };
        let stop = desktop.clone();
        let close = desktop.clone();
        let copy = desktop.clone();
        let send = desktop.clone();
        let raw = desktop.clone();
        let folds = desktop.clone();
        let selection = desktop.clone();
        let lines = log.lines.clone();
        let excerpt = log.excerpt.clone();
        let send_name = one_line(name);
        let state = proc.map(|proc| match proc.state {
            ProcState::Running => tr("Running"),
            ProcState::Done => tr("Done"),
            ProcState::Failed => tr("Failed"),
            _ => tr("Stopped"),
        });
        let has_output = !log.text.trim().is_empty();
        div().flex().flex_col().size_full().min_h_0()
            .child(
                div().flex().flex_none().items_center().gap(px(8.)).px(px(12.)).py(px(7.))
                    .text_size(meta).bg(p.appearance.color("--surface2").unwrap_or(p.soft))
                    .border_b_1().border_color(p.line)
                    .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                    .children(state.map(|state| div().text_color(if state == tr("Failed") { p.red } else { p.muted }).child(state)))
                    .children(log.quiet.filter(|_| state == Some(tr("Running"))).map(|(at, exact)| {
                        let elapsed = super::duration(crate::display_time::run_time(at, None, now).max(0.));
                        div().id("log-quiet").flex_none().text_color(p.faint)
                            .text_size(self.text_scale.size(TypeRole::Caption))
                            .tooltip(|window, cx| crate::theme::Tip::new(tr("Time since any of its outputs last grew")).build(window, cx))
                            .child(if exact {
                                trf("last output {duration} ago", &[("duration", &elapsed)])
                            } else {
                                trf("no new output in {duration}", &[("duration", &elapsed)])
                            })
                    }))
                    .children(proc.map(|proc| div().flex_none().text_color(p.muted).child(super::duration(run_ms(proc, now)))))
                    .when(proc.is_some_and(|proc| proc.state == ProcState::Running), |head| {
                        // A foreground Bash cannot stop alone; only the turn that waits on it can.
                        let turn = proc.is_some_and(|proc| proc.turn == Some(crate::protocol::ProcRowTurn::Bash));
                        let message = if turn {
                            ClientMessage::Interrupt { session_id: log.session.clone() }
                        } else {
                            ClientMessage::StopTask { session_id: log.session.clone(), task_id: log.task.clone() }
                        };
                        head.child(Button::new("stop-work-process").ghost().xsmall().label(tr(if turn { "Stop the turn" } else { "Stop" }))
                            .icon(IconName::Square).disabled(!self.can_write())
                            .on_click(move |_, _, cx| {
                                let _ = stop.update(cx, |app, _| { app.request(message.clone()); });
                            }))
                    })
                    .when(log.mode == LogMode::Agent, |head| head.child(
                        Button::new("close-inline-process-log").ghost().xsmall().icon(IconName::Close)
                            .tooltip(tr("Back to the chat")).accessibility_label(tr("Back to the chat"))
                            .on_click(move |_, _, cx| {
                                let _ = close.update(cx, |app, cx| { app.close_process_log(); cx.notify(); });
                            }),
                    )),
            )
            .child(div().flex().flex_none().items_center().flex_wrap().gap(px(6.)).px(px(12.)).py(px(6.))
                .border_b_1().border_color(p.soft)
                .when(log.sources.len() > 1, |bar| bar.child(
                    div().id("log-source-tabs").role(Role::Group).aria_label(tr("Output source"))
                    .flex().items_center().min_w_0().max_w(gpui::relative(0.6))
                    .overflow_x_scroll().rounded(px(8.)).p(px(2.)).bg(p.soft)
                    .children(log.sources.iter().map(|source| {
                    let key = source.key.clone();
                    let choice = desktop.clone();
                    let command = log.watch(Some(key.clone()));
                    let tip = source.path.clone().unwrap_or_else(|| if source.kind == LogSource::Summary {
                        tr("Task summary from the SDK").to_owned()
                    } else {
                        tr("What the command printed").to_owned()
                    });
                    Button::new(key.clone()).ghost().xsmall().flex_none().h(px(22.)).max_w(px(180.))
                        .label(source.label.clone()).tooltip(tip)
                        .selected(log.wanted.as_ref().unwrap_or(&log.shown) == &key)
                        .on_click(move |_, _, cx| {
                            let _ = choice.update(cx, |app, cx| {
                                if app.request(command.clone())
                                    && let Some(log) = &mut app.panel_ui.process_log
                                {
                                    log.wanted = Some(key.clone());
                                    log.source = None;
                                    log.excerpt = None;
                                    log.truncated = false;
                                    log.folds.clear();
                                    log.set_text("");
                                    cx.notify();
                                }
                            });
                        })
                }))))
                .when(!log.raw && (log.filter != Level::All || log.counts[1] + log.counts[2] > 0), |bar| {
                    bar.children([
                        (Level::All, "All", p.muted),
                        (Level::Warning, "Warnings", amber),
                        (Level::Error, "Errors", p.red),
                    ].into_iter().filter(|(level, _, _)| *level == Level::All || *level == log.filter || log.counts[*level as usize] > 0)
                        .map(|(level, label, color)| {
                            let choice = desktop.clone();
                            Button::new(label).ghost().xsmall().h(px(24.)).rounded_full()
                                .text_color(color).selected(log.filter == level)
                                .label(format!("{} {}", tr(label), log.counts[level as usize]))
                                .on_click(move |_, _, cx| {
                                    let _ = choice.update(cx, |app, cx| {
                                        if let Some(log) = &mut app.panel_ui.process_log {
                                            log.filter = level;
                                            log.refresh_rows(false);
                                            cx.notify();
                                        }
                                    });
                                })
                        }))
                })
                .child(div().flex_1())
                .child(Button::new("log-raw").ghost().xsmall().h(px(24.)).label(tr("Raw")).selected(log.raw)
                    .on_click(move |_, _, cx| {
                        let _ = raw.update(cx, |app, cx| {
                            if let Some(log) = &mut app.panel_ui.process_log {
                                log.raw = !log.raw;
                                log.refresh_rows(false);
                                cx.notify();
                            }
                        });
                    }))
                .child(Button::new("log-copy").ghost().xsmall().h(px(24.)).icon(IconName::Copy)
                    .tooltip(tr("Copy raw output")).accessibility_label(tr("Copy raw output")).disabled(!has_output)
                    .on_click(move |_, _, cx| {
                        if let Some(text) = copy.upgrade()
                            .and_then(|app| app.read(cx).panel_ui.process_log.as_ref().map(|log| log.text.clone()))
                        {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        }
                    }))
                .child(Button::new("log-send").ghost().xsmall().h(px(24.)).label(
                    if log.excerpt.is_some() { tr("Send selection to chat") } else { tr("Send to chat") },
                )
                    .disabled(!has_output || !self.can_write() || !self.is_selected(&log.session))
                    .on_click(move |_, window, cx| {
                        let Some(entity) = send.upgrade() else { return };
                        let app = entity.read(cx);
                        let Some(log) = app.panel_ui.process_log.as_ref().filter(|log| app.is_selected(&log.session)) else { return };
                        let mode = log.mode;
                        let body = excerpt.as_deref().unwrap_or(&log.text).trim_end();
                        let mut from = body.len().saturating_sub(if excerpt.is_some() { 6000 } else { 16_000 });
                        while !body.is_char_boundary(from) { from += 1; }
                        let body = &body[from..];
                        let text = if excerpt.is_some() {
                            let longest = body.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
                            let fence = "`".repeat((longest + 1).max(3));
                            let cut = if from > 0 { "…" } else { "" };
                            let gap = if app.composer.read(cx).value().is_empty() { "" } else { "\n\n" };
                            format!("{gap}From the log of \"{send_name}\":\n{fence}\n{cut}{body}\n{fence}\n\n")
                        } else {
                            body.to_owned()
                        };
                        if matches!(mode, LogMode::Focus | LogMode::Work) {
                            close_focus(window, cx);
                        }
                        let _ = send.update(cx, |app, cx| {
                            if mode == LogMode::Work {
                                app.panel_ui.expanded = false;
                            } else if mode == LogMode::Agent {
                                app.close_process_log();
                            }
                            if excerpt.is_some() {
                                app.append_panel_draft(&text, window, cx);
                            } else {
                                app.attach_text(text, window, cx);
                            }
                        });
                    })))
            .child(div().id("process-output").role(Role::Log).aria_label(tr("Process output"))
                .flex_1().min_h_0().font_family(CODE_FONT).text_size(ui).line_height(gpui::relative(1.6))
                .on_mouse_up(gpui::MouseButton::Left, move |_, window, cx| {
                    let desktop = selection.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            if let Some(log) = &mut app.panel_ui.process_log {
                                log.excerpt = log.selected_excerpt(window, cx);
                                cx.notify();
                            }
                        });
                    });
                })
                .text_color(p.muted).map(|body| if lines.is_empty() {
                    body.px(px(16.)).py(px(14.)).child(if log.source.is_none() { tr("Loading output…") }
                        else if !has_output { tr("No output yet") }
                        else if log.filter == Level::Error { tr("No errors") } else { tr("No warnings") })
                } else {
                    body.child(list(log.list.clone(), move |ix, _, cx| {
                        let LogRow { text, level, repeats, depth, group, selection, .. } = &lines[ix];
                        let selection = selection.get_or_init(|| TextSelectionHandle::new("", cx));
                        let mut row = div().id(("log-row", ix)).pl(px(16. + *depth as f32 * 12.)).pr(px(16.))
                            .flex().items_start().gap(px(7.)).whitespace_normal()
                            .text_color(match level { Level::All => p.muted, Level::Warning => amber, Level::Error => p.red });
                        if let Some((key, open)) = group {
                            let key = key.clone();
                            let open = *open;
                            let folds = folds.clone();
                            row = row.role(Role::Button).tab_stop(true).aria_expanded(open).cursor_pointer()
                                .hover(|row| row.bg(p.soft)).font_weight(FontWeight::MEDIUM)
                                .child(if open { "▾" } else { "▸" })
                                .on_click(move |_, window, cx| {
                                    if TextSelection::has_selection(window, cx) { return; }
                                    let _ = folds.update(cx, |app, cx| {
                                        if let Some(log) = &mut app.panel_ui.process_log {
                                            if log.folds.len() >= 256 && !log.folds.contains_key(&key) {
                                                log.folds.clear();
                                            }
                                            log.folds.insert(key.clone(), !open);
                                            log.refresh_rows(false);
                                            cx.notify();
                                        }
                                    });
                                });
                        }
                        row.child(div().min_w_0().flex_1().child(
                            SelectableText::with_handle("log-line", selection.clone(), text.clone())
                                .document_order(ix as u64),
                        ))
                            .when(*repeats > 1, |row| row.child(div().flex_none().child(format!("×{repeats}"))))
                            .into_any_element()
                    }).size_full())
                }))
            .when(!info.is_empty(), |view| view.child(div().flex_none().px(px(12.)).py(px(7.))
                .border_t_1().border_color(p.soft).text_size(meta).text_color(p.faint)
                .child(if log.truncated { trf("{info} · older output cut", &[("info", &info)]) } else { info })))
            .into_any_element()
    }
}

// A finished command's own run time, when Claude Code reported it, beats the panel's clock (web `ProcClock`).
pub(super) fn run_ms(proc: &ProcRow, now: f64) -> f64 {
    proc.ms
        .filter(|_| proc.state != ProcState::Running)
        .unwrap_or_else(|| crate::display_time::run_time(proc.started_at, proc.ended_at, now))
}

// Multi-line scripts keep one row height: their lines join with " · ".
fn one_line(text: &str) -> String {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn owner_kind_label(proc: &ProcRow) -> (&'static str, Option<String>) {
    match proc.owner.as_ref().filter(|owner| owner.kind != ProcRowOwnerKind::Main) {
        None => (tr("Main"), None),
        Some(owner) => (
            match owner.kind {
                ProcRowOwnerKind::Codex => "Codex",
                ProcRowOwnerKind::Opencode => "OpenCode",
                _ => tr("Subagent"),
            },
            Some(owner.label.clone()),
        ),
    }
}

pub(super) fn process_name(proc: &ProcRow) -> &str {
    proc.label
        .as_deref()
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| {
            proc.command
                .strip_prefix("cd ")
                .and_then(|command| command.split_once(" && ").map(|(_, rest)| rest))
                .unwrap_or(&proc.command)
        })
}
