use crate::{
    protocol::{
        ChangeFile, ClientMessage, DiffDetail, DiffLine, DiffLineValueField1 as Kind, FileDiff,
        FileDiffHunksItem, ServerEvent, ServerMessage, ToolDetail,
    },
    shell::Desktop,
    theme::{CODE_FONT, Palette},
};
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, Role, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    diff::{
        Diff, DiffAnnotation, DiffDecoration, DiffFile, DiffHunkSeparator, DiffInlineUnit,
        DiffLinePosition, DiffLineRange, DiffMode, DiffParseOptions, DiffSide, DiffState,
    },
};
use gpui_kit_assets::IconName;
use std::{collections::BTreeMap, fmt::Write as _, sync::Arc};

pub(super) struct DiffBrowse {
    session: String,
    card: Option<String>,
    title: String,
    files: Vec<ChangeFile>,
    more: f64,
    selected: usize,
    detail: Option<Option<Arc<FileDiff>>>,
    context: BTreeMap<usize, Vec<String>>,
    context_revision: usize,
    loading_context: Option<(usize, usize)>,
    revealed_context: Option<usize>,
    context_error: bool,
    revert: Option<Revert>,
}

struct Revert {
    request: String,
    label: String,
    undoing: bool,
    result: Option<Result<Option<String>, String>>,
}

impl DiffBrowse {
    pub(super) fn observe(&mut self, message: &ServerMessage) {
        let current = self.files.get(self.selected).map(|file| file.path.as_str());
        match message {
            ServerMessage::ChangesDetail {
                session_id,
                id,
                path,
                diff,
            } if session_id == &self.session
                && self.card.as_ref() == Some(id)
                && current == Some(path) =>
            {
                self.detail = Some(diff.clone().map(Arc::new));
            }
            ServerMessage::ChangesContextLines {
                session_id,
                id,
                path,
                from,
                lines,
            } if session_id == &self.session
                && self.card.as_ref() == Some(id)
                && current == Some(path)
                && self
                    .loading_context
                    .is_some_and(|(start, _)| start == *from as usize) =>
            {
                self.revealed_context = self.loading_context.take().map(|(_, line)| line);
                self.context_error = lines.as_ref().is_none_or(Vec::is_empty);
                if let Some(lines) = lines {
                    self.context.insert(*from as usize, lines.clone());
                    self.context_revision += 1;
                }
            }
            ServerMessage::ChangesReverted {
                session_id,
                req,
                error,
                undo,
            } if session_id == &self.session => {
                if let Some(revert) = self.revert.as_mut().filter(|item| &item.request == req) {
                    revert.result = Some(match error {
                        Some(error) => Err(error.clone()),
                        None => Ok(undo.clone()),
                    });
                }
            }
            _ => {}
        }
    }
}

impl Desktop {
    /// Open the saved diff for a changes event, optionally selecting one of its files.
    pub(crate) fn open_changes_diff(
        &mut self,
        card: &str,
        path: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.store.current.clone() else {
            return false;
        };
        let events = self.panel_ui.events.get_mut();
        events.refresh(&self.store);
        let Some(event) = events.changes.get(card).cloned() else {
            return false;
        };
        let ServerEvent::Changes {
            name, files, more, ..
        } = &event.body
        else {
            return false;
        };
        let selected = path
            .and_then(|path| files.iter().position(|file| file.path == path))
            .unwrap_or_default();
        self.show_diff(
            session,
            Some(card.to_owned()),
            name.clone(),
            files.clone(),
            *more,
            selected,
            None,
            window,
            cx,
        );
        true
    }

    /// Open an inline tool diff when there is no saved changes card.
    pub(crate) fn open_tool_diff(
        &mut self,
        detail: &DiffDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        let file = ChangeFile {
            path: detail.path.clone(),
            add: detail.add,
            rm: detail.rm,
            created: detail.created,
            note: None,
        };
        // Tool previews have no hunk offsets. The full changes card keeps the original line numbers.
        let diff = FileDiff {
            path: file.path.clone(),
            add: file.add,
            rm: file.rm,
            created: file.created,
            note: None,
            hunks: vec![FileDiffHunksItem {
                a: 1.,
                b: 1.,
                lines: detail.lines.clone(),
            }],
            truncated: detail.more > 0.,
            lines: None,
            revertable: None,
        };
        self.show_diff(
            session,
            None,
            "Changes".to_owned(),
            vec![file],
            0.,
            0,
            Some(diff),
            window,
            cx,
        );
    }

    pub(super) fn open_file_diff(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = self.panel_ui.events.get_mut();
        events.refresh(&self.store);
        let card = events.changes.values().filter(|event| {
            matches!(&event.body, ServerEvent::Changes { files, .. } if files.iter().any(|file| file.path == path))
        }).max_by_key(|event| event.seq).and_then(|event| match &event.body {
            ServerEvent::Changes { id, .. } => Some(id.clone()),
            _ => None,
        });
        if let Some(card) = card {
            self.open_changes_diff(&card, Some(path), window, cx);
        } else if let Some(detail) = self.store.active.events.iter().rev().find_map(|event| {
            let ServerEvent::Tool {
                detail:
                    Some(ToolDetail::Diff {
                        path: file,
                        add,
                        rm,
                        lines,
                        more,
                        created,
                    }),
                ..
            } = &event.body
            else {
                return None;
            };
            (file == path).then(|| DiffDetail {
                kind: crate::protocol::DiffDetailKind::Diff,
                path: file.clone(),
                add: *add,
                rm: *rm,
                lines: lines.clone(),
                more: *more,
                created: *created,
            })
        }) {
            self.open_tool_diff(&detail, window, cx);
        } else if !self.open_file_view(path, None, window, cx) {
            self.open_file_tree(window, cx);
        }
    }

    pub(super) fn open_latest_diff(
        &mut self,
        label: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = self.panel_ui.events.get_mut();
        events.refresh(&self.store);
        let card = events
            .changes
            .values()
            .filter(|event| matches!(&event.body, ServerEvent::Changes { name, files, .. } if !files.is_empty() && label.is_none_or(|label| name == label)))
            .max_by_key(|event| event.seq)
            .and_then(|event| match &event.body {
                ServerEvent::Changes { id, .. } => Some(id.clone()),
                _ => None,
            });
        if let Some(card) = card {
            self.open_changes_diff(&card, None, window, cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_diff(
        &mut self,
        session: String,
        card: Option<String>,
        title: String,
        files: Vec<ChangeFile>,
        more: f64,
        selected: usize,
        detail: Option<FileDiff>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel_ui.diff = Some(DiffBrowse {
            session,
            card,
            title,
            files,
            more,
            selected,
            detail: detail.map(|detail| Some(Arc::new(detail))),
            context: BTreeMap::new(),
            context_revision: 0,
            loading_context: None,
            revealed_context: None,
            context_error: false,
            revert: None,
        });
        self.request_diff();
        let desktop = cx.entity();
        let focus = cx.focus_handle();
        let view_focus = focus.clone();
        let state = cx.new(|cx| {
            DiffState::new([], cx)
                .with_context_lines(None)
                .with_inline_unit(Some(DiffInlineUnit::Word))
                .with_inline_max_line_length(1000)
        });
        let view = cx.new(|cx: &mut Context<DiffView>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            DiffView {
                desktop,
                state,
                loaded: None,
                gaps: Vec::new(),
                changed_lines: Vec::new(),
                syntax: false,
                focus: view_focus,
                hunk: 0,
                files_scroll: ScrollHandle::new(),
            }
        });
        let desktop = cx.weak_entity();
        let scrim = self.chrome_scrim(0.22);
        gpui_component::Theme::update(cx, |theme| theme.colors.overlay = scrim);
        window.open_dialog(cx, move |dialog, window, _| {
            let desktop = desktop.clone();
            dialog
                .width(window.viewport_size().width - px(24.))
                .p(px(11.))
                .margin_top(px(12.))
                .close_button(false)
                .child(view.clone())
                .on_close(move |_, _, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        app.panel_ui.diff = None;
                        cx.notify();
                    });
                })
        });
        focus.focus(window, cx);
    }

    fn request_diff(&mut self) {
        let Some(view) = self.panel_ui.diff.as_ref() else {
            return;
        };
        if let (Some(id), Some(file)) = (&view.card, view.files.get(view.selected)) {
            let message = ClientMessage::ChangesLoad {
                session_id: view.session.clone(),
                id: id.clone(),
                path: file.path.clone(),
            };
            if !self.request(message)
                && let Some(view) = &mut self.panel_ui.diff
            {
                view.detail = Some(None);
            }
        }
    }
}

struct DiffView {
    desktop: Entity<Desktop>,
    state: Entity<DiffState>,
    loaded: Option<(Arc<FileDiff>, usize)>,
    gaps: Vec<Gap>,
    changed_lines: Vec<(DiffSide, usize)>,
    syntax: bool,
    focus: FocusHandle,
    hunk: usize,
    files_scroll: ScrollHandle,
}

#[derive(Clone, Copy)]
pub(super) struct Gap {
    old: usize,
    new: usize,
    count: usize,
    previous: Option<(DiffSide, usize)>,
}

#[derive(Clone)]
pub(super) struct Hunk {
    pub(super) old: usize,
    pub(super) new: usize,
    pub(super) lines: Vec<DiffLine>,
}

impl Hunk {
    fn end(&self) -> (usize, usize) {
        let old = self
            .lines
            .iter()
            .filter(|(kind, _)| *kind != Kind::Add)
            .count();
        let new = self
            .lines
            .iter()
            .filter(|(kind, _)| *kind != Kind::Remove)
            .count();
        (self.old.max(1) + old, self.new.max(1) + new)
    }

    fn last_line(&self) -> Option<(DiffSide, usize)> {
        let (old, new) = self.end();
        Some(if self.lines.last()?.0 == Kind::Remove {
            (DiffSide::Original, old - 1)
        } else {
            (DiffSide::Modified, new - 1)
        })
    }
}

pub(super) fn hunks(diff: &FileDiff, context: &BTreeMap<usize, Vec<String>>) -> (Vec<Hunk>, Vec<Gap>) {
    let mut chunks = Vec::<Hunk>::new();
    let mut gaps = Vec::new();
    let (mut old, mut new) = (1, 1);
    let mut add_gap = |end: usize, old: usize, new: usize, chunks: &mut Vec<Hunk>| {
        let mut position = old;
        for (&start, lines) in context.range(old..end) {
            if start > position {
                gaps.push(Gap {
                    old: position,
                    new: new + position - old,
                    count: start - position,
                    previous: chunks.last().and_then(Hunk::last_line),
                });
            }
            if !lines.is_empty() {
                chunks.push(Hunk {
                    old: start,
                    new: new + start - old,
                    lines: lines
                        .iter()
                        .cloned()
                        .map(|line| (Kind::Context, line))
                        .collect(),
                });
                position = start + lines.len();
            }
        }
        if end > position {
            gaps.push(Gap {
                old: position,
                new: new + position - old,
                count: end - position,
                previous: chunks.last().and_then(Hunk::last_line),
            });
        }
    };
    for hunk in &diff.hunks {
        let chunk = Hunk {
            old: hunk.a as usize,
            new: hunk.b as usize,
            lines: hunk.lines.clone(),
        };
        add_gap(chunk.old.max(old), old, new, &mut chunks);
        (old, new) = chunk.end();
        chunks.push(chunk);
    }
    if !diff.truncated {
        add_gap(
            diff.lines.map_or(old, |lines| lines as usize + 1).max(old),
            old,
            new,
            &mut chunks,
        );
    }
    let mut merged = Vec::<Hunk>::new();
    for chunk in chunks {
        if let Some(last) = merged
            .last_mut()
            .filter(|last| last.end() == (chunk.old, chunk.new))
        {
            last.lines.extend(chunk.lines);
        } else {
            merged.push(chunk);
        }
    }
    (merged, gaps)
}

pub(super) fn deleted(diff: &FileDiff) -> bool {
    diff.rm > 0.
        && diff
            .hunks
            .iter()
            .all(|hunk| hunk.lines.iter().all(|(kind, _)| *kind == Kind::Remove))
}

pub(super) fn document(diff: &FileDiff, hunks: &[Hunk], syntax: bool) -> Vec<DiffFile> {
    let removed = deleted(diff);
    let old_path = if diff.created {
        "/dev/null"
    } else {
        "a/patch-file"
    };
    let new_path = if removed { "/dev/null" } else { "b/patch-file" };
    let mut patch = format!("--- {old_path}\n+++ {new_path}\n");
    for hunk in hunks.iter().filter(|hunk| !hunk.lines.is_empty()) {
        let a = hunk
            .lines
            .iter()
            .filter(|(kind, _)| *kind != Kind::Add)
            .count();
        let b = hunk
            .lines
            .iter()
            .filter(|(kind, _)| *kind != Kind::Remove)
            .count();
        let _ = writeln!(patch, "@@ -{},{} +{},{} @@", hunk.old, a, hunk.new, b);
        for (kind, line) in &hunk.lines {
            let sign = match kind {
                Kind::Add => '+',
                Kind::Remove => '-',
                _ => ' ',
            };
            let _ = writeln!(patch, "{sign}{line}");
        }
    }
    let language = syntax
        .then(|| {
            std::path::Path::new(&diff.path)
                .extension()
                .and_then(|ext| ext.to_str())
        })
        .flatten()
        .unwrap_or("text");
    DiffFile::parse_with(
        &patch,
        DiffParseOptions::new().truncated_hunks(diff.truncated),
    )
    .unwrap_or_default()
    .into_iter()
    .map(|file| file.with_language(language))
    .collect()
}

fn hunk_line(hunk: &FileDiffHunksItem) -> usize {
    let mut line = (hunk.b as usize).max(1);
    for (kind, _) in &hunk.lines {
        if *kind != Kind::Context {
            break;
        }
        line += 1;
    }
    line
}

fn counts(p: Palette, add: f64, rm: f64, on_fill: bool) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .gap(px(5.))
        .font_family(CODE_FONT)
        .text_size(px(12.))
        .child(
            div()
                .text_color(
                    p.appearance
                        .color(if on_fill { "--add-on-fill" } else { "--green" })
                        .unwrap_or(p.ink),
                )
                .child(format!("+{add}")),
        )
        .child(
            div()
                .text_color(
                    p.appearance
                        .color(if on_fill { "--rm-on-fill" } else { "--red" })
                        .unwrap_or(p.red),
                )
                .child(format!("−{rm}")),
        )
}

impl DiffView {
    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        self.desktop.update(cx, |app, cx| {
            if let Some(view) = &mut app.panel_ui.diff
                && index != view.selected
                && index < view.files.len()
            {
                view.selected = index;
                view.detail = None;
                view.context.clear();
                view.context_revision = 0;
                view.loading_context = None;
                view.revealed_context = None;
                view.context_error = false;
                app.request_diff();
                cx.notify();
            }
        });
        self.files_scroll.scroll_to_item(index);
    }

    fn jump(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(Some(diff)) = self
            .desktop
            .read(cx)
            .panel_ui
            .diff
            .as_ref()
            .and_then(|view| view.detail.as_ref())
        else {
            return;
        };
        self.hunk = self
            .hunk
            .saturating_add_signed(delta)
            .min(diff.hunks.len().saturating_sub(1));
        if let Some(hunk) = diff.hunks.get(self.hunk) {
            let side = if deleted(diff) {
                DiffSide::Original
            } else {
                DiffSide::Modified
            };
            let line = if side == DiffSide::Original {
                (hunk.a as usize).max(1)
            } else {
                hunk_line(hunk)
            };
            self.state.update(cx, |state, cx| {
                state.scroll_to_line(DiffLinePosition::new("patch-file", side, line), cx)
            });
        }
        cx.notify();
    }

    fn gap_button(gap: Gap, desktop: Entity<Desktop>, enabled: bool, p: Palette) -> Button {
        let count = gap.count.min(300);
        Button::new(("diff-gap", gap.old)).cursor_pointer()
            .ghost()
            .small()
            .w_full()
            .h(px(29.))
            .rounded(px(0.))
            .bg(p.soft)
            .text_size(px(13.))
            .text_color(p.muted)
            .accessibility_label(format!("Show {count} unchanged lines"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .child(format!(
                        "⋯ {} unchanged line{}",
                        gap.count,
                        if gap.count == 1 { "" } else { "s" }
                    ))
                    .when(enabled, |row| {
                        row.child(div().text_color(p.accent_text).child(if count < gap.count {
                            format!("Show {count}")
                        } else {
                            "Show".to_owned()
                        }))
                    }),
            )
            .disabled(!enabled)
            .on_click(move |_, _, cx| {
                desktop.update(cx, |app, cx| {
                    let Some(view) = &mut app.panel_ui.diff else {
                        return;
                    };
                    let (Some(id), Some(file)) = (view.card.clone(), view.files.get(view.selected))
                    else {
                        return;
                    };
                    let from = if gap.previous.is_none() && gap.new == 1 {
                        gap.old + gap.count - count
                    } else {
                        gap.old
                    };
                    view.loading_context = Some((from, gap.new + from - gap.old));
                    view.context_error = false;
                    let msg = ClientMessage::ChangesContext {
                        session_id: view.session.clone(),
                        id,
                        path: file.path.clone(),
                        from: from as f64,
                        count: count as f64,
                    };
                    if !app.request(msg)
                        && let Some(view) = &mut app.panel_ui.diff
                    {
                        view.loading_context = None;
                        view.context_error = true;
                    }
                    cx.notify();
                })
            })
    }

    fn confirm_revert(
        &self,
        hunk: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = self.desktop.read(cx);
        let Some(file) = app.panel_ui.diff.as_ref().and_then(|view| view.files.get(view.selected)) else {
            return;
        };
        let title = hunk.map_or_else(
            || format!("Revert {}?", file.path),
            |index| format!("Revert change {} in {}?", index + 1, file.path),
        );
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(title.clone())
                .confirm()
                .ok_text("Revert")
                .on_ok(move |_, _, cx| {
                    view.update(cx, |view, cx| view.revert(hunk, false, cx)).is_ok()
                })
        });
    }

    fn revert(&mut self, hunk: Option<usize>, undo: bool, cx: &mut Context<Self>) {
        self.desktop.update(cx, |app, cx| {
            if !app.can_write()
                || app.store.active.transcript.status == crate::protocol::Status::Working
            {
                return;
            }
            let selected = app.store.current.as_deref();
            let Some(view) = app.panel_ui.diff.as_mut().filter(|view| selected == Some(view.session.as_str())) else {
                return;
            };
            let (Some(id), Some(file)) = (view.card.clone(), view.files.get(view.selected)) else {
                return;
            };
            let request = format!("gpui-{:016x}", rand::random::<u64>());
            let (label, message) = if undo {
                let Some(Revert {
                    label,
                    result: Some(Ok(Some(token))),
                    ..
                }) = &view.revert
                else {
                    return;
                };
                (
                    label.clone(),
                    ClientMessage::ChangesUndo {
                        session_id: view.session.clone(),
                        undo: token.clone(),
                        req: request.clone(),
                    },
                )
            } else {
                (
                    hunk.map_or_else(
                        || file.path.clone(),
                        |hunk| format!("change {} in {}", hunk + 1, file.path),
                    ),
                    ClientMessage::ChangesRevert {
                        session_id: view.session.clone(),
                        id,
                        path: file.path.clone(),
                        hunk: hunk.map(|hunk| hunk as f64),
                        req: request.clone(),
                    },
                )
            };
            view.revert = Some(Revert {
                request,
                label,
                undoing: undo,
                result: None,
            });
            if !app.request(message)
                && let Some(revert) = app
                    .panel_ui
                    .diff
                    .as_mut()
                    .and_then(|view| view.revert.as_mut())
            {
                revert.result = Some(Err("Not connected to the server".to_owned()));
            }
            cx.notify();
        });
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = self.desktop.clone();
        let app = desktop.read(cx);
        let p = app.palette;
        let root = div()
            .id("diff-view")
            .track_focus(&self.focus)
            .tab_stop(true)
            .flex()
            .flex_col()
            .gap(px(8.))
            .h((window.viewport_size().height - px(64.)).max(px(200.)));
        let Some(view) = app
            .panel_ui
            .diff
            .as_ref()
            .filter(|view| app.is_selected(&view.session))
        else {
            return root;
        };
        let detail = view.detail.as_ref().and_then(Option::as_ref);
        let split = !app.panel_ui.diff_unified;
        let active_index = view.selected;
        let file_count = view.files.len();
        let changed = match (&self.loaded, detail) {
            (Some((previous, revision)), Some(current)) => {
                !Arc::ptr_eq(previous, current) || *revision != view.context_revision
            }
            (None, None) => false,
            _ => true,
        };
        let one_side = detail.is_some_and(|diff| diff.created || deleted(diff));
        if changed {
            let same_file = self
                .loaded
                .as_ref()
                .zip(detail)
                .is_some_and(|((previous, _), current)| Arc::ptr_eq(previous, current));
            if !same_file {
                self.hunk = 0;
            }
            let (chunks, gaps) = detail
                .map(|diff| hunks(diff, &view.context))
                .unwrap_or_default();
            self.syntax = chunks.iter().map(|chunk| chunk.lines.len()).sum::<usize>() <= 4000;
            self.gaps = gaps;
            self.changed_lines.clear();
            for chunk in &chunks {
                let (mut old, mut new) = (chunk.old.max(1), chunk.new.max(1));
                for (kind, _) in &chunk.lines {
                    match kind {
                        Kind::Add => {
                            self.changed_lines.push((DiffSide::Modified, new));
                            new += 1;
                        }
                        Kind::Remove => {
                            self.changed_lines.push((DiffSide::Original, old));
                            old += 1;
                        }
                        _ => {
                            old += 1;
                            new += 1;
                        }
                    }
                }
            }
            let files = detail
                .map(|diff| document(diff, &chunks, self.syntax))
                .unwrap_or_default();
            self.loaded = detail.map(|diff| (diff.clone(), view.context_revision));
            let revealed = view.revealed_context.filter(|_| same_file);
            self.state.update(cx, |state, cx| {
                state.set_files(files, cx);
                if let Some(line) = revealed {
                    state.scroll_to_line(
                        DiffLinePosition::new("patch-file", DiffSide::Modified, line),
                        cx,
                    );
                }
            });
        }
        let mode = if split && !one_side {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        if self.state.read(cx).mode() != mode {
            self.state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        let app = desktop.read(cx);
        let view = app.panel_ui.diff.as_ref().expect("dialog state");
        let detail = view.detail.as_ref().and_then(Option::as_ref);
        let hunk_count = detail.map_or(0, |diff| diff.hunks.len());
        let hunk_index = self.hunk.min(hunk_count.saturating_sub(1));
        let sidebar_width = px(280.).min(window.viewport_size().width * 0.3);
        let body_width = window.viewport_size().width - sidebar_width - px(48.);
        let (add, rm) = view
            .files
            .iter()
            .fold((0., 0.), |(add, rm), file| (add + file.add, rm + file.rm));
        let sidebar = div()
            .id("diff-files")
            .role(Role::Region)
            .aria_label("Changed files")
            .flex()
            .flex_col()
            .w(sidebar_width)
            .flex_none()
            .bg(p.appearance.color("--surface2").unwrap_or(p.soft))
            .border_r_1()
            .border_color(p.line)
            .p(px(6.))
            .overflow_y_scroll()
            .track_scroll(&self.files_scroll)
            .children(view.files.iter().enumerate().map(|(index, file)| {
                let (dir, name) = file
                    .path
                    .rsplit_once('/')
                    .unwrap_or(("", file.path.as_str()));
                let active = index == active_index;
                div()
                    .id(("diff-file", index))
                    .role(Role::Button)
                    .aria_selected(active)
                    .tab_stop(true)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .cursor_pointer()
                    .hover(|row| row.bg(p.hover))
                    .when(active, |row| row.bg(p.fill).text_color(p.on_fill))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name.to_owned()),
                            )
                            .when(!dir.is_empty(), |row| {
                                row.child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(if active {
                                            p.on_fill.opacity(0.65)
                                        } else {
                                            p.muted
                                        })
                                        .child(dir.to_owned()),
                                )
                            }),
                    )
                    .child(file.note.as_ref().map_or_else(
                        || counts(p, file.add, file.rm, active),
                        |note| div().text_size(px(11.)).child(note.clone()),
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| view.choose(index, cx)))
            }))
            .when(view.more > 0., |sidebar| {
                sidebar.child(
                    div()
                        .p(px(8.))
                        .text_color(p.muted)
                        .child(format!("{} more files not tracked", view.more)),
                )
            });
        let mut body = div().flex().flex_col().min_w_0().min_h_0().flex_1();
        if let Some(file) = view.files.get(active_index) {
            let path = file.path.clone();
            let open_path = path.clone();
            let line = detail
                .and_then(|diff| diff.hunks.get(hunk_index))
                .map(hunk_line);
            let available = detail.is_none_or(|diff| {
                diff.hunks.is_empty()
                    || diff
                        .hunks
                        .iter()
                        .any(|hunk| hunk.lines.iter().any(|(kind, _)| *kind != Kind::Remove))
            });
            let can_revert = app.can_write()
                && app.store.active.transcript.status != crate::protocol::Status::Working
                && !view
                    .revert
                    .as_ref()
                    .is_some_and(|revert| revert.result.is_none());
            let is_shell = app
                .panel_ui
                .files_net
                .iter()
                .any(|candidate| candidate.path == file.path && candidate.shell.is_some());
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(p.line)
                    .child({
                        // The file name stays whole; the folder truncates after it.
                        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .font_family(CODE_FONT)
                            .child(div().flex_none().font_weight(gpui::FontWeight::SEMIBOLD).child(name.to_owned()))
                            .child(div().min_w_0().truncate().text_color(p.muted).child(folder.to_owned()))
                    })
                    .child(
                        Button::new("copy-diff").cursor_pointer()
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .tooltip("Copy path")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
                            }),
                    )
                    .when(file.created, |row| {
                        row.child(
                            div()
                                .px(px(7.))
                                .rounded_full()
                                .bg(p.appearance.color("--greenT").unwrap_or(p.soft))
                                .text_color(p.appearance.color("--green").unwrap_or(p.muted))
                                .child("new"),
                        )
                    })
                    .when(is_shell, |row| {
                        row.child(
                            div()
                                .px(px(7.))
                                .rounded_full()
                                .bg(p.soft)
                                .text_color(p.muted)
                                .child("no file tool"),
                        )
                    })
                    .child(counts(p, file.add, file.rm, false).flex_wrap().flex_shrink(1.).min_w(px(36.)))
                    .when(hunk_count > 1, |row| {
                        row.child(
                            Button::new("diff-prev-hunk").cursor_pointer()
                                .ghost()
                                .small()
                                .text_color(p.muted)
                                .icon(IconName::ChevronUp)
                                .tooltip("Previous change (p)")
                                .accessibility_label("Previous change")
                                .disabled(hunk_index == 0)
                                .on_click(cx.listener(|view, _, _, cx| view.jump(-1, cx))),
                        )
                        .child({
                            let position = format!("Change {} / {hunk_count}", hunk_index + 1);
                            div()
                                .id("diff-hunk-position")
                                .role(Role::Status)
                                .aria_label(position.clone())
                                .child(position)
                        })
                        .child(
                            Button::new("diff-next-hunk").cursor_pointer()
                                .ghost()
                                .small()
                                .text_color(p.muted)
                                .icon(IconName::ChevronDown)
                                .tooltip("Next change (n)")
                                .accessibility_label("Next change")
                                .disabled(hunk_index + 1 == hunk_count)
                                .on_click(cx.listener(|view, _, _, cx| view.jump(1, cx))),
                        )
                    })
                    .when(
                        detail.is_some_and(|diff| diff.revertable == Some(true)),
                        |row| {
                            row.when(hunk_count > 1, |row| {
                                row.child(
                                    Button::new("diff-revert-hunk").cursor_pointer()
                                        .outline()
                                        .small()
                                        .text_color(p.muted)
                                        .label("Revert change")
                                        .tooltip(if can_revert {
                                            "Put this change back as it was"
                                        } else {
                                            "Wait for the turn to end"
                                        })
                                        .disabled(!can_revert)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.confirm_revert(Some(hunk_index), window, cx)
                                        })),
                                )
                            })
                            .child(
                                Button::new("diff-revert-file").cursor_pointer()
                                    .outline()
                                    .small()
                                    .text_color(p.muted)
                                    .label("Revert file")
                                    .tooltip(if can_revert {
                                        "Put this file back as it was before these edits"
                                    } else {
                                        "Wait for the turn to end"
                                    })
                                    .disabled(!can_revert)
                                    .on_click(
                                        cx.listener(|view, _, window, cx| view.confirm_revert(None, window, cx)),
                                    ),
                            )
                        },
                    )
                    .when(available, |row| {
                        row.child(
                            Button::new("diff-open-file").cursor_pointer()
                                .outline()
                                .small()
                                .text_color(p.muted)
                                .label("Open file")
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.desktop.update(cx, |app, cx| {
                                        app.replace_diff_with_file(&open_path, line, window, cx);
                                    });
                                })),
                        )
                    })
                    .child(div().flex().p(px(2.)).rounded(px(8.)).bg(p.soft).children(
                        [(true, "Split"), (false, "Unified")].map(|(mode, label)| {
                            Button::new(label).cursor_pointer()
                                .ghost()
                                .small()
                                .label(label)
                                .text_color(if mode == split { p.ink } else { p.muted })
                                .tooltip(if mode {
                                    "Old and new side by side"
                                } else {
                                    "One column, removed lines above added ones"
                                })
                                .when(mode == split, |button| {
                                    button.bg(p.surface).border_1().border_color(p.line)
                                })
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.desktop.update(cx, |app, cx| {
                                        app.panel_ui.diff_unified = !mode;
                                        app.panel_ui.preferences.diff_unified = !mode;
                                        app.save_native_preferences();
                                        cx.notify();
                                    })
                                }))
                        }),
                    ))
                    .when(file_count > 1, |row| {
                        row.child(
                            Button::new("diff-prev-file").cursor_pointer()
                                .ghost()
                                .small()
                                .text_color(p.muted)
                                .icon(IconName::ChevronUp)
                                .tooltip("Previous file (↑)")
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.choose((active_index + file_count - 1) % file_count, cx)
                                })),
                        )
                        .child(format!("{} / {file_count}", active_index + 1))
                        .child(
                            Button::new("diff-next-file").cursor_pointer()
                                .ghost()
                                .small()
                                .text_color(p.muted)
                                .icon(IconName::ChevronDown)
                                .tooltip("Next file (↓)")
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.choose((active_index + 1) % file_count, cx)
                                })),
                        )
                    }),
            );
            if let Some(revert) = &view.revert {
                let text = match &revert.result {
                    None if revert.undoing => "Undoing the revert…".to_owned(),
                    None => "Reverting…".to_owned(),
                    Some(Ok(_)) if revert.undoing => {
                        format!("Revert undone: {} is back", revert.label)
                    }
                    Some(Ok(_)) => format!("Reverted {}", revert.label),
                    Some(Err(error)) => error.clone(),
                };
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(4.))
                        .bg(p.soft)
                        .child(div().flex_1().child(text))
                        .when(matches!(revert.result, Some(Ok(Some(_)))), |row| {
                            row.child(
                                Button::new("diff-undo").cursor_pointer()
                                    .ghost()
                                    .small()
                                    .label("Undo revert")
                                    .disabled(!can_revert)
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.revert(None, true, cx)),
                                    ),
                            )
                        })
                        .when(revert.result.is_some(), |row| {
                            row.child(
                                Button::new("diff-dismiss").cursor_pointer()
                                    .ghost()
                                    .small()
                                    .icon(IconName::Close)
                                    .tooltip("Dismiss")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.desktop.update(cx, |app, cx| {
                                            if let Some(diff) = &mut app.panel_ui.diff {
                                                diff.revert = None;
                                            }
                                            cx.notify();
                                        })
                                    })),
                            )
                        }),
                );
            }
            let note = match &view.detail {
                None => Some("Loading…"),
                Some(None) => Some("This diff is no longer available"),
                Some(Some(diff)) => diff
                    .note
                    .as_deref()
                    .or((diff.hunks.is_empty()).then_some("No line changes")),
            };
            if let Some(note) = note {
                body = body.child(empty(p, note));
            } else if let Some(diff) = detail {
                let inline_gaps: Vec<_> = self
                    .gaps
                    .iter()
                    .copied()
                    .filter(|gap| gap.previous.is_some())
                    .collect();
                let enabled =
                    view.loading_context.is_none() && view.card.is_some() && diff.lines.is_some();
                let truncated = diff.truncated;
                let annotation_desktop = desktop.clone();
                body = body
                    .children(
                        self.gaps
                            .iter()
                            .filter(|gap| gap.previous.is_none())
                            .map(|gap| Self::gap_button(*gap, desktop.clone(), enabled, p)),
                    )
                    .child(
                        div().flex_1().min_h_0().child(
                            Diff::new(&self.state)
                                .size_full()
                                .header_visible(false)
                                .soft_wrap(true)
                                .syntax_highlight(self.syntax)
                                .hunk_separator(DiffHunkSeparator::Simple)
                                .change_background(false)
                                .decorations(self.changed_lines.iter().map(|(side, line)| {
                                    let color = if *side == DiffSide::Original {
                                        "--diff-rm"
                                    } else {
                                        "--diff-add"
                                    };
                                    DiffDecoration::new(DiffLineRange::new(
                                        "patch-file",
                                        *side,
                                        *line,
                                        *line,
                                    ))
                                    .with_background(p.appearance.color(color).unwrap_or(p.soft))
                                }))
                                .annotations(inline_gaps.iter().filter_map(|gap| {
                                    let (side, line) = gap.previous?;
                                    Some(DiffAnnotation::line(
                                        ("diff-context", gap.old),
                                        DiffLinePosition::new("patch-file", side, line),
                                    ))
                                }))
                                .render_annotation(move |annotation, window, _| {
                                    inline_gaps
                                        .iter()
                                        .find(|gap| {
                                            annotation.id() == &("diff-context", gap.old).into()
                                        })
                                        .map(|gap| {
                                            let right = mode == DiffMode::Split
                                                && gap.previous.is_some_and(|(side, _)| {
                                                    side == DiffSide::Modified
                                                });
                                            let inset = window.rem_size() * 0.75;
                                            div()
                                                .relative()
                                                .h(px(4.))
                                                .child(
                                                    div()
                                                        .absolute()
                                                        .top(-inset + px(1.))
                                                        .left(
                                                            -inset
                                                                - if right {
                                                                    body_width / 2.
                                                                } else {
                                                                    px(0.)
                                                                },
                                                        )
                                                        .w(body_width)
                                                        .child(Self::gap_button(
                                                            *gap,
                                                            annotation_desktop.clone(),
                                                            enabled,
                                                            p,
                                                        )),
                                                )
                                                .into_any_element()
                                        })
                                        .unwrap_or_else(|| div().into_any_element())
                                }),
                        ),
                    )
                    .when(truncated, |body| {
                        body.child(
                            div()
                                .p(px(8.))
                                .text_color(p.muted)
                                .child("The rest of this diff is too long to show"),
                        )
                    })
                    .when(view.context_error, |body| {
                        body.child(
                            div()
                                .p(px(8.))
                                .text_color(p.red)
                                .child("These lines are no longer available"),
                        )
                    });
            }
        } else {
            body = body.child(empty(p, "No changed files"));
        }
        root.text_size(px(13.))
            .capture_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "p" => view.jump(-1, cx),
                    "n" => view.jump(1, cx),
                    "up" | "k" if file_count > 0 => {
                        view.choose((active_index + file_count - 1) % file_count, cx)
                    }
                    "down" | "j" if file_count > 0 => {
                        view.choose((active_index + 1) % file_count, cx)
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(view.title.clone()),
                    )
                    .child(div().text_color(p.muted).child(format!(
                        "· {file_count} file{}",
                        if file_count == 1 { "" } else { "s" }
                    )))
                    .child(counts(p, add, rm, false))
                    .child(div().flex_1())
                    .child(
                        Button::new("diff-close").cursor_pointer()
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("Close")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.desktop.update(cx, |app, cx| {
                                    app.panel_ui.diff = None;
                                    cx.notify();
                                });
                                window.close_dialog(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .rounded(px(12.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.line)
                    .child(sidebar)
                    .child(body),
            )
            .child(
                div()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .children(["↑", "↓"].map(|key| diff_keycap(key, p)))
                    .child("switch files ·")
                    .children(["p", "n"].map(|key| diff_keycap(key, p)))
                    .child("previous or next change"),
            )
    }
}

fn diff_keycap(key: &'static str, p: Palette) -> gpui::Div {
    div()
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(p.line)
        .bg(p.soft)
        .font_family(CODE_FONT)
        .child(key)
}

fn empty(p: Palette, message: &str) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_color(p.muted)
        .child(message.to_owned())
        .into_any_element()
}
