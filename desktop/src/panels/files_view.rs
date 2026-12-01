use crate::{
    protocol::{ClientMessage, ServerMessage, ServerMessageTree, ServerMessageTreeFound, TreeFile},
    shell::Desktop,
    theme::{Appearance, CODE_FONT, Palette},
};
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, Focusable, FontWeight, Image,
    ImageFormat, InteractiveElement, IntoElement, ObjectFit, ParentElement, Render, RenderImage,
    Role, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledImage, Task,
    UniformListScrollHandle, Window, div, img, prelude::FluentBuilder, px, uniform_list,
};
use gpui_component::{
    Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffDecoration, DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState},
    input::{Input, InputEvent, InputState, Position},
    menu::{ContextMenuExt as _, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Read as _,
    path::{Component, Path},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

pub(super) struct FileBrowse {
    session: String,
    cwd: String,
    dirs: BTreeMap<String, ServerMessageTree>,
    open: BTreeSet<String>,
    hidden: bool,
    path: Option<String>,
    line: Option<usize>,
    file: Option<Arc<TreeFile>>,
    query: String,
    found: Option<(String, Result<(Vec<String>, bool), String>)>,
    debounce: Option<Task<()>>,
}

impl FileBrowse {
    pub(super) fn observe(&mut self, message: &ServerMessage) {
        match message {
            ServerMessage::Tree(tree) => {
                let (session, path) = match tree {
                    ServerMessageTree::Case1 {
                        session_id, path, ..
                    }
                    | ServerMessageTree::Error {
                        session_id, path, ..
                    } => (session_id, path),
                };
                if session == &self.session && (path.is_empty() || self.open.contains(path)) {
                    self.dirs.insert(path.clone(), tree.clone());
                }
            }
            ServerMessage::TreeFile {
                session_id,
                path,
                text,
                size,
                binary,
                too_large,
                error,
            } if session_id == &self.session && self.path.as_ref() == Some(path) => {
                self.file = Some(Arc::new(TreeFile {
                    text: text.clone(),
                    size: *size,
                    binary: *binary,
                    too_large: *too_large,
                    error: error.clone(),
                }));
            }
            ServerMessage::TreeFound(found) => match found {
                ServerMessageTreeFound::Case1 {
                    session_id,
                    query,
                    paths,
                    more,
                    ..
                } if session_id == &self.session && query == &self.query => {
                    self.found = Some((query.clone(), Ok((paths.clone(), *more))));
                }
                ServerMessageTreeFound::Error {
                    session_id,
                    query,
                    error,
                } if session_id == &self.session && query == &self.query => {
                    self.found = Some((query.clone(), Err(error.clone())));
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn relative_path(cwd: &str, path: &str) -> Option<String> {
    let path = path.trim();
    let path = Path::new(path.strip_prefix("file://").unwrap_or(path));
    let path = if path.is_absolute() {
        path.strip_prefix(cwd).ok()?
    } else {
        path
    };
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl Desktop {
    pub(super) fn open_file_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_file_view(None, None, window, cx);
    }

    /// Open a project file and optionally highlight a one-based source line.
    pub(crate) fn open_file_view(
        &mut self,
        path: &str,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self
            .store
            .selected()
            .and_then(|session| relative_path(&session.cwd, path))
        else {
            return false;
        };
        if self
            .panel_ui
            .file_browse
            .as_ref()
            .is_some_and(|browse| self.is_selected(&browse.session))
        {
            self.read_file(path, line, cx);
        } else {
            self.show_file_view(Some(path), line, window, cx);
        }
        true
    }

    pub(super) fn replace_diff_with_file(
        &mut self,
        path: &str,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .store
            .selected()
            .and_then(|session| relative_path(&session.cwd, path))
            .is_none()
        {
            return;
        }
        self.panel_ui.diff = None;
        window.close_dialog(cx);
        self.open_file_view(path, line, window, cx);
    }

    fn show_file_view(
        &mut self,
        path: Option<String>,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.store.selected() else {
            return;
        };
        let cwd = session.cwd.clone();
        self.panel_ui.file_browse = Some(FileBrowse {
            session: session.id.clone(),
            cwd,
            dirs: BTreeMap::new(),
            open: BTreeSet::new(),
            hidden: false,
            path: None,
            line: None,
            file: None,
            query: String::new(),
            found: None,
            debounce: None,
        });
        self.list_file_directory(String::new());
        if let Some(path) = path {
            self.read_file(path, line, cx);
        }
        let desktop = cx.entity();
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Go to file"));
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find in file"));
        let code = cx.new(|cx| DiffState::new([], cx).with_context_lines(None));
        let view = cx.new(|cx: &mut Context<FilesView>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(&query, window, |view, input, event, _, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().trim().to_owned();
                    view.desktop.update(cx, |app, cx| app.find_file(query, cx));
                }
                InputEvent::PressEnter { .. } => {
                    view.desktop.update(cx, |app, cx| {
                        let pick = app.panel_ui.file_browse.as_ref().and_then(|browse| {
                            let (query, result) = browse.found.as_ref()?;
                            (query == &browse.query)
                                .then(|| result.as_ref().ok()?.0.first().cloned())
                                .flatten()
                        });
                        if let Some(path) = pick {
                            app.read_file(path, None, cx);
                        }
                    });
                }
                _ => {}
            })
            .detach();
            cx.subscribe_in(&find, window, |view, input, event, _, cx| match event {
                InputEvent::Change => view.update_matches(input.read(cx).value().as_ref(), cx),
                InputEvent::PressEnter { shift, .. } => {
                    view.move_match(if *shift { -1 } else { 1 }, cx);
                }
                _ => {}
            })
            .detach();
            FilesView {
                desktop,
                query,
                code,
                find,
                focus: cx.focus_handle(),
                find_open: false,
                matches: Vec::new(),
                selected_match: 0,
                line_numbers: true,
                reader_only: false,
                path: String::new(),
                loaded: None,
                image: None,
                image_task: None,
                rows: Rc::from([]),
                row_focus: HashMap::new(),
                tree_scroll: UniformListScrollHandle::new(),
                rendered: 0..0,
            }
        });
        let desktop = cx.weak_entity();
        let scrim = self.chrome_scrim(0.22);
        gpui_component::Theme::update(cx, |theme| theme.colors.overlay = scrim);
        window.open_dialog(cx, move |dialog, window, _| {
            let desktop = desktop.clone();
            let cancel_view = view.clone();
            dialog
                .width(window.viewport_size().width - px(24.))
                .p(px(11.))
                .margin_top(px(12.))
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, window, cx| {
                    cancel_view.update(cx, |view, cx| view.cancel_reader_layer(window, cx))
                })
                .child(view.clone())
                .on_close(move |_, _, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        app.panel_ui.file_browse = None;
                        cx.notify();
                    });
                })
        });
    }

    fn list_file_directory(&mut self, path: String) {
        let Some(browse) = &mut self.panel_ui.file_browse else {
            return;
        };
        browse.dirs.remove(&path);
        let session_id = browse.session.clone();
        self.request(ClientMessage::TreeList { session_id, path });
    }

    fn read_file(&mut self, path: String, line: Option<usize>, cx: &mut Context<Self>) {
        let Some(browse) = &mut self.panel_ui.file_browse else {
            return;
        };
        let session_id = browse.session.clone();
        let mut parents = Vec::new();
        for (end, _) in path.match_indices('/') {
            let dir = path[..end].to_owned();
            if browse.open.insert(dir.clone()) {
                parents.push(dir);
            }
        }
        browse.path = Some(path.clone());
        browse.line = line.filter(|&line| line > 0);
        browse.file = None;
        for dir in parents {
            self.list_file_directory(dir);
        }
        if !self.request(ClientMessage::TreeRead { session_id, path })
            && let Some(browse) = &mut self.panel_ui.file_browse
        {
            browse.file = Some(Arc::new(TreeFile {
                text: None,
                size: 0.,
                binary: false,
                too_large: false,
                error: Some("Not connected to the server".to_owned()),
            }));
        }
        cx.notify();
    }

    fn find_file(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(browse) = &mut self.panel_ui.file_browse else {
            return;
        };
        if browse.query == query {
            return;
        }
        browse.query.clone_from(&query);
        browse.debounce = None;
        if query.is_empty() {
            browse.found = None;
        } else {
            let session_id = browse.session.clone();
            browse.debounce = Some(cx.spawn(async move |desktop, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let _ = desktop.update(cx, |app, cx| {
                    let Some(browse) = &app.panel_ui.file_browse else {
                        return;
                    };
                    if browse.session == session_id
                        && browse.query == query
                        && !app.request(ClientMessage::TreeFind {
                            session_id,
                            query: query.clone(),
                        })
                        && let Some(browse) = &mut app.panel_ui.file_browse
                    {
                        browse.found = Some((query, Err("Not connected to the server".to_owned())));
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }

    pub(super) fn append_panel_draft(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desktop = cx.weak_entity();
        let text = text.to_owned();
        window.defer(cx, move |window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                app.composer.update(cx, |editor, cx| {
                    let current = editor.text().to_string();
                    let end = current.rsplit('\n').next().unwrap_or("");
                    let line = current.bytes().filter(|&byte| byte == b'\n').count();
                    editor.set_cursor_position(
                        Position::new(line as u32, end.chars().count() as u32),
                        window,
                        cx,
                    );
                    let separator = if current.is_empty()
                        || current.ends_with(char::is_whitespace)
                        || text.starts_with('\n')
                    {
                        ""
                    } else {
                        " "
                    };
                    editor.insert(format!("{separator}{text}"), window, cx);
                });
                app.focus_composer(window, cx);
                cx.notify();
            });
        });
    }
}

struct FilesView {
    desktop: Entity<Desktop>,
    query: Entity<InputState>,
    code: Entity<DiffState>,
    find: Entity<InputState>,
    focus: gpui::FocusHandle,
    find_open: bool,
    matches: Vec<usize>,
    selected_match: usize,
    line_numbers: bool,
    reader_only: bool,
    path: String,
    loaded: Option<Arc<TreeFile>>,
    image: Option<Result<Arc<RenderImage>, ()>>,
    image_task: Option<Task<()>>,
    // The tree is a flat row list; only the rows in view become elements.
    rows: Rc<[TreeRow]>,
    row_focus: HashMap<String, gpui::FocusHandle>,
    tree_scroll: UniformListScrollHandle,
    rendered: std::ops::Range<usize>,
}

enum TreeRow {
    Entry {
        path: String,
        dir: bool,
        depth: usize,
        on: bool,
        dim: bool,
        link: bool,
        show_parent: bool,
    },
    Note {
        depth: usize,
        text: SharedString,
    },
}

impl TreeRow {
    fn note(depth: usize, text: impl Into<SharedString>) -> Self {
        Self::Note { depth, text: text.into() }
    }
}

impl FilesView {
    fn update_matches(&mut self, query: &str, cx: &mut Context<Self>) {
        self.matches.clear();
        self.selected_match = 0;
        if self.find_open
            && !query.is_empty()
            && let Some(text) = self.loaded.as_ref().and_then(|file| file.text.as_deref())
        {
            let query = query.to_lowercase();
            self.matches.extend(text.lines().enumerate().filter_map(|(index, line)| {
                line.to_lowercase().contains(&query).then_some(index + 1)
            }));
            self.move_match(0, cx);
        }
        cx.notify();
    }

    fn move_match(&mut self, direction: isize, cx: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        self.selected_match = (self.selected_match as isize + direction)
            .rem_euclid(self.matches.len() as isize) as usize;
        let position = DiffLinePosition::new(
            self.path.clone(),
            DiffSide::Modified,
            self.matches[self.selected_match],
        );
        self.code.update(cx, |code, cx| code.scroll_to_line(position, cx));
        cx.notify();
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        let query = self.find.read(cx).value();
        self.update_matches(query.as_ref(), cx);
        let focus = self.find.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    fn cancel_reader_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.find_open {
            self.close_find(window, cx);
        } else if self.reader_only {
            self.reader_only = false;
            cx.notify();
        } else if self.query.read(cx).focus_handle(cx).is_focused(window)
            && !self.query.read(cx).value().is_empty()
        {
            self.query.update(cx, |input, cx| input.set_value("", window, cx));
            self.desktop.update(cx, |app, cx| app.find_file(String::new(), cx));
        } else {
            return true;
        }
        false
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        self.matches.clear();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn render_row(&mut self, row: &TreeRow, p: Palette, cx: &Context<Self>) -> AnyElement {
        match row {
            TreeRow::Note { depth, text } => note(p, *depth, text.clone()),
            TreeRow::Entry { path, dir, depth, on, dim, link, show_parent } => {
                let focus = self.row_focus(path, cx);
                self.row(path.clone(), *dir, *depth, *on, *dim, *link, *show_parent, focus, p, cx)
            }
        }
    }

    // An explicit handle keeps its own tab stop flag; the div's `.tab_stop(true)` does not reach it.
    fn row_focus(&mut self, path: &String, cx: &Context<Self>) -> gpui::FocusHandle {
        self.row_focus
            .entry(path.clone())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    // Keeps handles for the focused row and rows near the last rendered range; collapsed or far rows let theirs go.
    fn prune_row_focus(&mut self, window: &Window) {
        let end = (self.rendered.end + 64).min(self.rows.len());
        let near: std::collections::HashSet<&str> = self.rows[self.rendered.start.saturating_sub(64).min(end)..end]
            .iter()
            .filter_map(|row| match row {
                TreeRow::Entry { path, .. } => Some(path.as_str()),
                TreeRow::Note { .. } => None,
            })
            .collect();
        self.row_focus
            .retain(|path, focus| near.contains(path.as_str()) || focus.is_focused(window));
    }

    // Tab walks every row, rendered or not, then leaves the tree as before virtualization.
    fn tab_row(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let entries: Vec<(usize, &String)> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(ix, row)| match row {
                TreeRow::Entry { path, .. } => Some((ix, path)),
                TreeRow::Note { .. } => None,
            })
            .collect();
        let Some(at) = entries.iter().position(|(_, path)| {
            self.row_focus.get(*path).is_some_and(|focus| focus.is_focused(window))
        }) else {
            return false;
        };
        let Some(&(ix, path)) = (if forward { entries.get(at + 1) } else { at.checked_sub(1).and_then(|at| entries.get(at)) }) else {
            return false;
        };
        let focus = self.row_focus(&path.clone(), cx);
        self.tree_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        focus.focus(window, cx);
        cx.notify();
        true
    }

    fn row(
        &self,
        path: String,
        dir: bool,
        depth: usize,
        on: bool,
        dim: bool,
        link: bool,
        show_parent: bool,
        focus: gpui::FocusHandle,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
        let label = name.to_owned();
        let icon = super::file_icons::image(name, dir, on, p.appearance != Appearance::Light);
        let parent = parent.to_owned();
        let selected = if dir { false } else { on };
        let open_path = path.clone();
        let menu_path = path.clone();
        let desktop = self.desktop.downgrade();
        let raw = if dir {
            format!("{menu_path}/")
        } else {
            menu_path.clone()
        };
        let mention = if raw.contains(char::is_whitespace) {
            format!("@\"{}\"", raw.replace('"', "\\\""))
        } else {
            format!("@{raw}")
        };
        div()
            .id(SharedString::from(path.clone()))
            .role(Role::Button)
            .aria_label(path)
            .aria_selected(selected)
            .track_focus(&focus)
            .tab_stop(true)
            .w_full()
            .h(px(26.))
            .flex_none()
            .pl(px(8. + 14. * depth as f32))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(dim, |row| row.text_color(p.muted))
            .when(selected, |row| {
                row.bg(p.accent.opacity(if p.appearance == Appearance::Carbon {
                    0.14
                } else {
                    0.16
                }))
            })
            .when(!selected, |row| row.hover(|row| row.bg(p.soft)))
            .child(
                div().flex_none().size(px(16.)).child(
                    icon.map(|icon| img(icon).size_full().into_any_element())
                        .unwrap_or_else(|| {
                            gpui_component::Icon::new(if dir {
                                IconName::Folder
                            } else {
                                IconName::File
                            })
                            .size(px(16.))
                            .into_any_element()
                        }),
                ),
            )
            .child(div().min_w_0().truncate().child(label))
            .when(link, |row| row.child(div().text_color(p.muted).child("↗")))
            .when(show_parent && !parent.is_empty(), |row| {
                row.child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(p.muted)
                        .text_size(px(11.))
                        .child(parent),
                )
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.desktop.update(cx, |app, cx| {
                    if dir {
                        let Some(browse) = &mut app.panel_ui.file_browse else {
                            return;
                        };
                        if !browse.open.remove(&open_path) {
                            browse.open.insert(open_path.clone());
                            app.list_file_directory(open_path.clone());
                        }
                        cx.notify();
                    } else {
                        app.read_file(open_path.clone(), None, cx);
                    }
                })
            }))
            .context_menu(move |menu, _, _| {
                let text = format!("{mention} ");
                let desktop = desktop.clone();
                let path = menu_path.clone();
                menu.label(mention.clone())
                    .item(
                        PopupMenuItem::new("Send to chat").on_click(move |_, window, cx| {
                            let _ = desktop.update(cx, |app, cx| {
                                app.panel_ui.file_browse = None;
                                window.close_dialog(cx);
                                app.append_panel_draft(&text, window, cx);
                                cx.notify();
                            });
                        }),
                    )
                    .item(PopupMenuItem::new("Copy path").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                    }))
            })
            .into_any_element()
    }

    fn folder(browse: &FileBrowse, path: &str, depth: usize, rows: &mut Vec<TreeRow>) {
        match browse.dirs.get(path) {
            Some(ServerMessageTree::Case1 { entries, more, .. }) => {
                let mut visible = 0;
                for entry in entries {
                    let hidden = entry.name.starts_with('.') || entry.name == "node_modules";
                    if hidden && !browse.hidden {
                        continue;
                    }
                    visible += 1;
                    let path = if path.is_empty() {
                        entry.name.clone()
                    } else {
                        format!("{path}/{}", entry.name)
                    };
                    let open = if entry.dir {
                        browse.open.contains(&path)
                    } else {
                        browse.path.as_ref() == Some(&path)
                    };
                    rows.push(TreeRow::Entry {
                        path: path.clone(),
                        dir: entry.dir,
                        depth,
                        on: open,
                        dim: hidden || entry.ignored.is_some(),
                        link: entry.link.is_some(),
                        show_parent: false,
                    });
                    if entry.dir && open {
                        Self::folder(browse, &path, depth + 1, rows);
                    }
                }
                if visible == 0 {
                    rows.push(TreeRow::note(
                        depth,
                        if entries.is_empty() {
                            "Empty folder"
                        } else {
                            "Only hidden files"
                        },
                    ));
                }
                if *more > 0. {
                    rows.push(TreeRow::note(depth, format!("{more} more not shown")));
                }
            }
            Some(ServerMessageTree::Error { error, .. }) => {
                rows.push(TreeRow::note(depth, error.clone()))
            }
            None => rows.push(TreeRow::note(
                depth,
                if path.is_empty() {
                    "Loading files…"
                } else {
                    "Loading…"
                },
            )),
        }
    }

    fn load_image(
        &mut self,
        cwd: String,
        path: String,
        format: ImageFormat,
        cx: &mut Context<Self>,
    ) {
        let renderer = cx.svg_renderer();
        let work = cx.background_spawn(async move {
            let root = Path::new(&cwd).canonicalize().ok()?;
            let path = root.join(path).canonicalize().ok()?;
            if !path.starts_with(root) {
                return None;
            }
            let mut file = std::fs::File::open(path).ok()?.take(32 * 1024 * 1024 + 1);
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).ok()?;
            (bytes.len() <= 32 * 1024 * 1024).then_some(())?;
            Image::from_bytes(format, bytes)
                .to_image_data(renderer)
                .ok()
        });
        self.image_task = Some(cx.spawn(async move |view, cx| {
            let result = work.await.ok_or(());
            let _ = view.update(cx, |view, cx| {
                view.image = Some(result);
                cx.notify();
            });
        }));
    }
}

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = self.desktop.clone();
        let app = desktop.read(cx);
        let p = app.palette;
        let root = div()
            .id("file-browser")
            .track_focus(&self.focus)
            .h((window.viewport_size().height - px(64.)).max(px(180.)))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(14.))
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                if stroke.key == "f"
                    && (stroke.modifiers.control || stroke.modifiers.platform)
                    && view.loaded.as_ref().is_some_and(|file| file.text.is_some())
                {
                    view.open_find(window, cx);
                    cx.stop_propagation();
                }
            }));
        let Some(browse) = app
            .panel_ui
            .file_browse
            .as_ref()
            .filter(|browse| app.is_selected(&browse.session))
        else {
            return root;
        };
        let path = browse.path.clone().unwrap_or_default();
        let file = browse.file.clone();
        let line = browse.line;
        let cwd = browse.cwd.clone();
        // The server is local, so $HOME stands in until its hello names the home folder.
        let home = Some(app.store.home.clone())
            .filter(|home| !home.is_empty())
            .or_else(|| std::env::var("HOME").ok())
            .unwrap_or_default();
        let title = if !home.is_empty() {
            cwd.strip_prefix(&home)
                .filter(|tail| tail.is_empty() || tail.starts_with('/'))
                .map_or(cwd.clone(), |tail| format!("~{tail}"))
        } else {
            cwd.clone()
        };
        let root_name = Path::new(&cwd)
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or(&cwd)
            .to_owned();
        let mut rows = Vec::new();
        if browse.query.is_empty() {
            Self::folder(browse, "", 0, &mut rows);
        } else {
            if browse
                .found
                .as_ref()
                .is_none_or(|(query, _)| query != &browse.query)
            {
                rows.push(TreeRow::note(0, "Searching…"));
            }
            if let Some((query, result)) = &browse.found {
                match result {
                    Ok((paths, more)) => {
                        rows.extend(paths.iter().map(|path| TreeRow::Entry {
                            path: path.clone(),
                            dir: false,
                            depth: 0,
                            on: browse.path.as_ref() == Some(path),
                            dim: query != &browse.query,
                            link: false,
                            show_parent: true,
                        }));
                        if query == &browse.query && paths.is_empty() {
                            rows.push(TreeRow::note(0, "No matching files"));
                        }
                        if *more {
                            rows.push(TreeRow::note(0, "Type more to narrow it down"));
                        }
                    }
                    Err(error) if query == &browse.query => {
                        rows.push(TreeRow::note(0, error.clone()))
                    }
                    _ => {}
                }
            }
        }
        let row_count = rows.len();
        self.rows = rows.into();
        self.prune_row_focus(window);
        let hidden = browse.hidden;
        let format = raster_format(&path);
        let load_changed = match (&self.loaded, &file) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if load_changed || self.path != path {
            self.path.clone_from(&path);
            self.loaded.clone_from(&file);
            self.image_task = None;
            if let Some(Ok(image)) = self.image.take() {
                cx.drop_image(image, Some(window));
            }
            let files = file
                .as_ref()
                .and_then(|file| file.text.as_ref())
                .map(|text| DiffFile::unchanged(path.clone(), text));
            self.code.update(cx, |state, cx| {
                state.set_files(files, cx);
                if let Some(line) = line {
                    state.scroll_to_line(
                        DiffLinePosition::new(path.clone(), DiffSide::Modified, line),
                        cx,
                    );
                }
            });
            if self.find_open {
                let find_query = self.find.read(cx).value();
                self.update_matches(find_query.as_ref(), cx);
            }
            if let Some(format) = format
                && file.as_ref().is_some_and(|file| file.error.is_none())
            {
                self.load_image(cwd, path.clone(), format, cx);
            }
        }
        let sidebar = pane(p)
            .w(px(300.).min(window.viewport_size().width * 0.32))
            .flex_none()
            .child(
                bar(p)
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(root_name),
                    )
                    .child(
                        Button::new("tree-hidden").cursor_pointer()
                            .ghost()
                            .small()
                            .label("Hidden")
                            .selected(hidden)
                            .tooltip("Show dotfiles, .git and node_modules")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.desktop.update(cx, |app, cx| {
                                    if let Some(browse) = &mut app.panel_ui.file_browse {
                                        browse.hidden = !browse.hidden;
                                    }
                                    cx.notify();
                                })
                            })),
                    )
                    .child(
                        Button::new("tree-collapse").cursor_pointer()
                            .ghost()
                            .small()
                            .label("Collapse")
                            .tooltip("Collapse all folders")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.desktop.update(cx, |app, cx| {
                                    if let Some(browse) = &mut app.panel_ui.file_browse {
                                        browse.open.clear();
                                    }
                                    cx.notify();
                                })
                            })),
                    ),
            )
            .child(
                div()
                    .p(px(6.))
                    .child(Input::new(&self.query).small().cleanable(true)),
            )
            .child(
                div()
                    .id("file-tree-rows")
                    .role(Role::Region)
                    .aria_label("Project files")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                        let stroke = &event.keystroke;
                        if stroke.key == "tab"
                            && !stroke.modifiers.control
                            && !stroke.modifiers.alt
                            && view.tab_row(!stroke.modifiers.shift, window, cx)
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        uniform_list(
                            "file-tree-list",
                            row_count,
                            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                                let rows = view.rows.clone();
                                view.rendered = range.clone();
                                rows[range].iter().map(|row| view.render_row(row, p, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.tree_scroll)
                        .flex_1()
                        .px(px(4.)),
                    ),
            );
        let mut viewer = pane(p).flex_1().min_w_0();
        if !path.is_empty() {
            let reload_path = path.clone();
            let text = file.as_ref().and_then(|file| file.text.clone());
            let markdown = Path::new(&path)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx")
                });
            let within_color_limit = text.as_ref().is_some_and(|text| {
                text.len() <= 256 * 1024 && text.lines().take(3000).count() < 3000
            });
            let syntax = !markdown && within_color_limit;
            viewer = viewer.child(
                bar(p)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(CODE_FONT)
                            .child(path.clone()),
                    )
                    .children(
                        file.as_ref()
                            .filter(|file| file.error.is_none())
                            .map(|file| {
                                div()
                                    .flex_none()
                                    .text_color(p.appearance.color("--faint").unwrap_or(p.muted))
                                    .text_size(px(12.))
                                    .child(format!(
                                        "{}{}",
                                        size(file.size),
                                        if text.is_some() && !within_color_limit {
                                            " · too big to color"
                                        } else {
                                            ""
                                        }
                                    ))
                            }),
                    )
                    .child(div().flex_1())
                    .children(text.as_ref().map(|_| {
                        Button::new("file-find").cursor_pointer()
                            .ghost()
                            .small()
                            .label("Find")
                            .on_click(cx.listener(|view, _, window, cx| view.open_find(window, cx)))
                    }))
                    .children(text.as_ref().map(|_| {
                        Button::new("file-line-numbers").cursor_pointer()
                            .ghost()
                            .small()
                            .label("Line numbers")
                            .selected(self.line_numbers)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.line_numbers = !view.line_numbers;
                                cx.notify();
                            }))
                    }))
                    .child(
                        Button::new("file-fullscreen").cursor_pointer()
                            .ghost()
                            .small()
                            .accessibility_label(if self.reader_only { "Restore file tree" } else { "Full screen file" })
                            .icon(if self.reader_only { IconName::Minimize } else { IconName::Maximize })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.reader_only = !view.reader_only;
                                view.focus.focus(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("file-reload").cursor_pointer()
                            .ghost()
                            .small()
                            .text_size(px(13.))
                            .text_color(p.muted)
                            .label("Reload")
                            .tooltip("Read the file again")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.desktop.update(cx, |app, cx| {
                                    app.read_file(reload_path.clone(), line, cx)
                                })
                            })),
                    )
                    .children(text.map(|text| {
                        Button::new("file-copy").cursor_pointer()
                            .ghost()
                            .small()
                            .text_size(px(13.))
                            .text_color(p.muted)
                            .icon(IconName::Copy)
                            .label("Copy")
                            .tooltip("Copy file")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                            })
                    })),
            );
            if self.find_open && file.as_ref().is_some_and(|file| file.text.is_some()) {
                let count = self.matches.len();
                let result = if self.find.read(cx).value().is_empty() {
                    String::new()
                } else if count == 0 {
                    "No matching lines".to_owned()
                } else {
                    format!("{} of {count} matching lines", self.selected_match + 1)
                };
                viewer = viewer.child(
                    bar(p)
                        .child(div().min_w_0().flex_1().child(
                            Input::new(&self.find).small().cleanable(true).aria_label("Find in file"),
                        ))
                        .child(
                            div().id("file-find-result").role(Role::Status)
                                .aria_label(result.clone()).text_color(p.muted).child(result),
                        )
                        .child(
                            Button::new("file-find-previous").cursor_pointer()
                                .ghost()
                                .small()
                                .icon(IconName::ChevronUp)
                                .accessibility_label("Previous matching line")
                                .on_click(cx.listener(|view, _, _, cx| view.move_match(-1, cx))),
                        )
                        .child(
                            Button::new("file-find-next").cursor_pointer()
                                .ghost()
                                .small()
                                .icon(IconName::ChevronDown)
                                .accessibility_label("Next matching line")
                                .on_click(cx.listener(|view, _, _, cx| view.move_match(1, cx))),
                        )
                        .child(
                            Button::new("file-find-close").cursor_pointer()
                                .ghost()
                                .small()
                                .icon(IconName::Close)
                                .accessibility_label("Close Find in file")
                                .on_click(cx.listener(|view, _, window, cx| view.close_find(window, cx))),
                        ),
                );
            }
            let content = match (file.as_deref(), format, self.image.as_ref()) {
                (None, _, _) => blank(p, "Loading…"),
                (Some(file), _, _) if file.error.is_some() => {
                    blank(p, file.error.clone().unwrap_or_default())
                }
                (_, Some(_), Some(Ok(image))) => {
                    let image = image.clone();
                    let zoom = image.clone();
                    div()
                        .id("file-image")
                        .size_full()
                        .cursor_pointer()
                        .p(px(12.))
                        .child(img(image).size_full().object_fit(ObjectFit::Contain))
                        .on_click(move |_, window, cx| {
                            let image = zoom.clone();
                            window.open_dialog(cx, move |dialog, window, _| {
                                let available = window.viewport_size();
                                dialog
                                    .width(available.width - px(40.))
                                    .margin_top(px(18.))
                                    .child(
                                        img(image.clone())
                                            .w_full()
                                            .h(available.height - px(88.))
                                            .object_fit(ObjectFit::Contain),
                                    )
                            });
                        })
                        .into_any_element()
                }
                (_, Some(_), Some(Err(()))) => blank(p, "This image could not be opened."),
                (_, Some(_), None) => blank(p, "Loading image…"),
                (Some(file), _, _) if file.binary => {
                    blank(p, format!("Binary file, {}. Not shown.", size(file.size)))
                }
                (Some(file), _, _) if file.too_large => blank(
                    p,
                    format!(
                        "Too large to show ({}). Files up to 1 MB open here.",
                        size(file.size)
                    ),
                ),
                _ => {
                    let selection_path = path.clone();
                    let desktop = self.desktop.clone();
                    let code = self.code.clone();
                    let language = Path::new(&path)
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or("")
                        .to_owned();
                    Diff::new(&self.code)
                        .size_full()
                        .header_visible(false)
                        .soft_wrap(true)
                        .change_background(false)
                        .syntax_highlight(syntax)
                        .line_number(self.line_numbers)
                        .decorations(self.matches.get(self.selected_match).copied().or(line).map(|line| {
                            DiffDecoration::new(DiffLineRange::new(
                                path.clone(),
                                DiffSide::Modified,
                                line,
                                line,
                            ))
                            .with_background(p.selection)
                        }))
                        .on_add_annotation(move |range, window, cx| {
                            let text = code.read(cx).selected_text(cx);
                            let fallback = code.read(cx).files().first().and_then(|_| {
                                let file = desktop
                                    .read(cx)
                                    .panel_ui
                                    .file_browse
                                    .as_ref()?
                                    .file
                                    .as_ref()?;
                                Some(
                                    file.text
                                        .as_ref()?
                                        .split('\n')
                                        .nth(range.start().saturating_sub(1))?
                                        .to_owned(),
                                )
                            });
                            let text = if text.is_empty() {
                                fallback.unwrap_or_default()
                            } else {
                                text
                            };
                            let count =
                                text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0) + 1;
                            let fence = "`".repeat(count.max(3));
                            let reference = if range.start() == range.end() {
                                format!("{selection_path}:L{}", range.start())
                            } else {
                                format!("{selection_path}:L{}-{}", range.start(), range.end())
                            };
                            let quote =
                                format!("{reference}\n{fence}{language}\n{text}\n{fence}\n");
                            desktop.update(cx, |app, cx| {
                                app.panel_ui.file_browse = None;
                                window.close_dialog(cx);
                                app.append_panel_draft(&quote, window, cx);
                                cx.notify();
                            });
                        })
                        .into_any_element()
                }
            };
            viewer = viewer.child(div().flex_1().min_h_0().overflow_hidden().child(content));
        } else {
            viewer = viewer.child(blank(p, "Pick a file to read it here"));
        }
        root.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .child(div().flex_1().truncate().text_color(p.muted).child(title))
                .child(
                    Button::new("close-files").cursor_pointer()
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .accessibility_label("Close project files")
                        .tooltip("Close")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.desktop.update(cx, |app, cx| {
                                app.panel_ui.file_browse = None;
                                cx.notify();
                            });
                            if let Some(Ok(image)) = view.image.take() {
                                cx.drop_image(image, Some(window));
                            }
                            window.close_dialog(cx);
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(px(12.))
                .when(!self.reader_only, |body| body.child(sidebar))
                .child(viewer),
        )
        .child(
            div()
                .px(px(6.))
                .text_size(px(12.))
                .text_color(p.muted)
                .child("Read only"),
        )
    }
}

fn raster_format(path: &str) -> Option<ImageFormat> {
    match Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Some(ImageFormat::Png),
        "jpeg" | "jpg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        _ => None,
    }
}

fn size(bytes: f64) -> String {
    if bytes < 1024. {
        format!("{bytes} B")
    } else if bytes < 1024. * 1024. {
        format!("{:.0} KB", bytes / 1024.)
    } else {
        format!("{:.1} MB", bytes / (1024. * 1024.))
    }
}

fn note(p: Palette, depth: usize, text: impl Into<SharedString>) -> AnyElement {
    div()
        .pl(px(8. + 14. * depth as f32))
        .h(px(26.))
        .flex_none()
        .text_size(px(12.))
        .flex()
        .items_center()
        .text_color(p.muted)
        .child(text.into())
        .into_any_element()
}

fn blank(p: Palette, message: impl Into<SharedString>) -> AnyElement {
    div()
        .size_full()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_color(p.muted)
        .child(message.into())
        .into_any_element()
}

fn pane(p: Palette) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .bg(p.surface)
}

fn bar(p: Palette) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .px(px(9.))
        .py(px(6.))
        .border_b_1()
        .border_color(p.line)
        .bg(p.appearance.color("--surface2").unwrap_or(p.soft))
        .text_size(px(12.))
}
