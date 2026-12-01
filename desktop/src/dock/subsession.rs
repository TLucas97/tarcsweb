use super::{basename, chrome_icon, folder_path};
use crate::{
    composer::{PROVIDERS, label_model},
    protocol::{
        ClientMessage, DockState, Effort, GroupMember, Provider, SessionKind, SessionSummary,
    },
    shell::Desktop,
    theme::TypeRole,
};
use gpui::{
    Anchor, AnyElement, AppContext, Context, ElementId, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Task,
    Styled, WeakEntity, Window, actions, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::ContextMenuExt as _,
    popover::Popover,
    switch::Switch,
};
use gpui_kit_assets::IconName;
use std::{cell::Cell, collections::HashSet, time::Duration};

actions!(subsession, [OpenSubsession]);

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-enter", OpenSubsession, Some("Subsession > Input")),
        KeyBinding::new("cmd-enter", OpenSubsession, Some("Subsession > Input")),
    ]);
}

impl Desktop {
    pub(super) fn picker_folder<'a>(&'a self, session: &'a SessionSummary) -> &'a str {
        let Some(group) = &session.group else {
            return folder_path(session);
        };
        if let Some(main) = self
            .store
            .roster
            .iter()
            .find(|entry| entry.id == group.main_id)
        {
            return folder_path(main);
        }
        self.store
            .groups
            .iter()
            .find(|entry| entry.id == group.id)
            .map_or_else(
                || folder_path(session),
                |group| {
                    group
                        .main
                        .worktree
                        .as_ref()
                        .and_then(|tree| tree.source_cwd.as_deref())
                        .unwrap_or(&group.main.cwd)
                },
            )
    }

    pub(super) fn nested_recent_ids(&self) -> HashSet<&str> {
        self.store
            .groups
            .iter()
            .filter(|group| {
                self.store.roster.iter().any(|session| {
                    session
                        .group
                        .as_ref()
                        .is_some_and(|link| link.id == group.id)
                })
            })
            .flat_map(|group| std::iter::once(&group.main).chain(group.children.iter()))
            .filter_map(|member| member.saved_id.as_deref())
            .collect()
    }

    pub(crate) fn can_open_subsession(session: &SessionSummary) -> bool {
        session.kind != Some(SessionKind::Commander)
            && session
                .group
                .as_ref()
                .is_none_or(|group| group.main_id == session.id)
    }

    fn folder_header(&self, folder: &str, count: usize, busy: bool, side: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let path = folder.to_owned();
        let collapsed = self.panel_ui.preferences.side_folders_collapsed.contains(&path);
        let label = basename(folder).to_owned();
        let color = self.folder_color(folder);
        div()
            .id("folder-header")
            .group("folder-header")
            .flex()
            .items_center()
            .child(
                Button::new((ElementId::from("toggle-dock-folder"), SharedString::from(path.clone())))
                    .cursor_pointer()
                    .small()
                    .ghost()
                    .when(side, |header| header.h(px(33.)))
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .child(
                        div().flex_1().min_w_0().flex().items_center().gap(px(8.))
                            .child(chrome_icon(if side {
                                IconName::Folder
                            } else if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            }).text_color(if side { p.amber } else { p.muted }))
                            .text_color(color.unwrap_or(if side { p.ink } else { p.muted }))
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(label))
                            .when(side, |row| {
                                row.child(
                                    div()
                                        .px(px(6.))
                                        .rounded_full()
                                        .h(px(18.))
                                        .line_height(px(18.))
                                        .bg(if busy { p.amber_bg } else { p.soft })
                                        .text_color(if busy { p.amber } else { p.muted })
                                        .text_size(px(11.))
                                        .child(count.to_string()),
                                )
                                .child(chrome_icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                                    .size(px(12.)).text_color(p.faint))
                            }),
                    )
                    .accessibility_label(format!("{}, {} sessions", basename(folder), count))
                    .tooltip(path.clone())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let list = &mut app.panel_ui.preferences.side_folders_collapsed;
                        if list.contains(&path) {
                            list.retain(|folder| folder != &path);
                        } else {
                            list.push(path.clone());
                        }
                        app.save_native_preferences();
                        cx.notify();
                    }))
                    .context_menu(Self::folder_color_menu(folder.to_owned(), cx.weak_entity())),
            )
            .when(side, |header| {
                let folder = folder.to_owned();
                header.child(Button::new("new-folder-session").cursor_pointer().ghost().small().size(px(24.))
                    .icon(chrome_icon(IconName::Plus))
                    .accessibility_label(format!("New session in {}", basename(&folder)))
                    .opacity(0.).group_hover("folder-header", |button| button.opacity(1.))
                    .focus_visible(|button| button.opacity(1.))
                    .disabled(!self.can_write())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.open_folder(folder.clone());
                        cx.notify();
                    })))
            })
            .into_any_element()
    }

    pub(super) fn render_folder_sessions(
        &self,
        folder: &str,
        sessions: Vec<&SessionSummary>,
        sidebar: Option<(&[&SessionSummary], bool)>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let path = folder.to_owned();
        let collapsed = self
            .panel_ui
            .preferences
            .side_folders_collapsed
            .contains(&path);
        let label = basename(folder).to_owned();
        let busy = sessions.iter().any(|session| {
            session.needs_you || session.background
                || matches!(session.state, DockState::Working | DockState::Waiting)
        });
        let mut rendered = HashSet::new();
        div()
            .id((
                ElementId::from("dock-folder"),
                SharedString::from(path.clone()),
            ))
            .role(Role::Group)
            .aria_label(label.clone())
            .flex()
            .flex_col()
            .min_w_0()
            .when(sidebar.is_some(), |section| section.gap(px(2.)))
            .when(sidebar.is_none_or(|(_, brief)| brief), |section| {
                section.child({
                    let count = sessions.len();
                    let side = sidebar.is_some();
                    let owned = folder.to_owned();
                    let header = sidebar.and_then(|_| self.parts.place(&format!("side-folder:{folder}"), crate::shell::part::Fit::Measured,
                        move |app, _, cx| app.folder_header(&owned, count, busy, side, cx)));
                    header.unwrap_or_else(|| self.folder_header(folder, count, busy, side, cx))
                })
            })
            .when(!collapsed || sidebar.is_some_and(|(_, brief)| !brief), |section| {
                // Sidebar rows are parts, so a row's LED tick leaves its sibling rows cached.
                let live_row = |session: &SessionSummary| {
                    let part = sidebar.and_then(|(numbered, brief)| {
                        let owned = session.clone();
                        let numbered: Vec<SessionSummary> = numbered.iter().map(|tab| (*tab).clone()).collect();
                        self.parts.place(&format!("side-row:{}", session.id), crate::shell::part::Fit::Measured,
                            move |app, _, cx| {
                                let numbered: Vec<&SessionSummary> = numbered.iter().collect();
                                app.live_picker_row(&owned, Some((&numbered, brief)), cx)
                            })
                    });
                    part.unwrap_or_else(|| self.live_picker_row(session, sidebar, cx))
                };
                section.children(sessions.iter().filter_map(|session| {
                    let Some(link) = &session.group else {
                        return Some(live_row(session));
                    };
                    if !rendered.insert(link.id.as_str()) {
                        return None;
                    }
                    let group = self.store.groups.iter().find(|group| group.id == link.id);
                    let main = sessions
                        .iter()
                        .find(|session| session.id == link.main_id)
                        .map(|main| live_row(main))
                        .or_else(|| group.map(|group| self.closed_picker_row(&group.main, cx)));
                    let mut children: Vec<_> = sessions
                        .iter()
                        .filter(|candidate| {
                            candidate.id != link.main_id
                                && candidate
                                    .group
                                    .as_ref()
                                    .is_some_and(|child| child.id == link.id)
                        })
                        .map(|child| live_row(child))
                        .collect();
                    if let Some(group) = group {
                        children.extend(
                            group
                                .children
                                .iter()
                                .filter(|member| {
                                    !sessions.iter().any(|session| session.id == member.id)
                                })
                                .map(|member| self.closed_picker_row(member, cx)),
                        );
                    }
                    let name = group
                        .map(|group| group.main.name.as_str())
                        .or_else(|| {
                            sessions
                                .iter()
                                .find(|session| session.id == link.main_id)
                                .map(|session| session.name.as_str())
                        })
                        .unwrap_or("main session");
                    Some(
                        div()
                            .id((
                                ElementId::from("session-group"),
                                SharedString::from(link.id.clone()),
                            ))
                            .min_w_0()
                            .children(main)
                            .when(!children.is_empty(), |row| {
                                row.child(
                                    div()
                                        .id("subsessions")
                                        .role(Role::Group)
                                        .aria_label(format!("Sub-sessions of {name}"))
                                        .ml(px(13.))
                                        .pl(px(6.))
                                        .border_l_1()
                                        .border_color(p.line)
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .children(children),
                                )
                            })
                            .when_some(group.filter(|group| sidebar.is_some() && group.cleanup_notice && group.cleanup_at.is_some()), |row, group| {
                                let id = group.id.clone();
                                row.child(div().flex().items_center().gap(px(4.)).ml(px(13.))
                                    .text_size(px(12.)).text_color(p.faint).child("Group cleanup scheduled")
                                    .child(Button::new("keep-sidebar-group").cursor_pointer().ghost().xsmall().label("Keep")
                                        .disabled(!self.can_write())
                                        .accessibility_label("Keep group")
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.request(ClientMessage::GroupKeep { group_id: id.clone() });
                                            cx.notify();
                                        }))))
                            })
                            .into_any_element(),
                    )
                }))
            })
    }

    pub(super) fn live_picker_row(
        &self,
        session: &SessionSummary,
        sidebar: Option<(&[&SessionSummary], bool)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = session.id.clone();
        let p = self.palette;
        let can_add = Self::can_open_subsession(session);
        let close_id = id.clone();
        let row_color = if self.is_selected(&id) {
            p.appearance.color("--track").unwrap_or(p.soft)
        } else {
            p.soft
        };
        let add = can_add.then(|| Button::new((
            ElementId::from("new-subsession"),
            SharedString::from(id.clone()),
        )).cursor_pointer()
            .ghost()
            .xsmall()
            .size(px(24.))
            .child(super::path_icon(12, "M6 1.5v9M1.5 6h9").size(px(12.)).text_color(p.muted))
            .tooltip("New sub-session")
            .accessibility_label(format!("New sub-session of {}", session.name))
            .disabled(!self.can_write())
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_subsession(id.clone(), window, cx)
            })));
        let row_id = session.id.clone();
        div().id((ElementId::from("session-picker-item"), SharedString::from(row_id.clone())))
            .group("session-picker-item")
            .relative()
            .flex()
            .min_w_0()
            .items_center()
            .child(div().flex_1().min_w_0().child(if let Some((numbered, brief)) = sidebar {
                let number = numbered.iter().position(|tab| tab.id == row_id);
                self.sidebar_session_row(session, brief, number, cx)
            } else {
                self.render_tab(session, true, 0., 0., 128., cx)
            }))
            .child(if sidebar.is_some() {
                div().id("sidebar-row-actions")
                    .absolute().right(px(6.)).top(px(5.)).flex().gap(px(2.)).pl(px(2.))
                    .bg(row_color).invisible()
                    .group_hover("session-picker-item", |actions| actions.visible())
                    .child(div().absolute().right(gpui::relative(1.)).top_0().bottom_0().w(px(16.))
                        .bg(gpui::linear_gradient(90., gpui::linear_color_stop(row_color.opacity(0.), 0.),
                            gpui::linear_color_stop(row_color, 1.))))
                    .children(add)
                    .child(Button::new("close-sidebar-session").cursor_pointer().ghost().xsmall().size(px(24.))
                        .child(super::path_icon(14, "M4 4l6 6M10 4l-6 6").size(px(14.)).text_color(p.muted))
                        .accessibility_label(format!("Close {}", session.name))
                        .tooltip("Close session")
                        .disabled(!self.can_write())
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.close_session(close_id.clone(), window, cx);
                        })))
                    .into_any_element()
            } else {
                div().children(add).into_any_element()
            })
            .into_any_element()
    }

    fn closed_picker_row(&self, member: &GroupMember, cx: &Context<Self>) -> AnyElement {
        let id = member.saved_id.clone();
        let status = if id.is_some() { "Closed" } else { "No history" };
        let button = Button::new((
            ElementId::from("closed-subsession"),
            SharedString::from(member.id.clone()),
        )).cursor_pointer()
        .ghost()
        .small()
        .w_full()
        .justify_start()
        .icon(chrome_icon(IconName::Clock))
        .accessibility_label(format!("{} · {status}", member.name))
        .tooltip(format!("{} · {status}", member.name))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(member.name.clone()),
        )
        .child(div().text_color(self.palette.muted).child(status))
        .disabled(id.is_none() || !self.store.connected() || self.stress.is_some())
        .on_click(cx.listener(move |app, _, window, cx| {
            if let Some(id) = &id {
                app.open_session(id.clone(), window, cx);
            }
        }));
        if let Some(id) = &member.saved_id {
            button.context_menu(self.recent_session_menu(id.clone(), cx)).into_any_element()
        } else {
            button.into_any_element()
        }
    }

    pub(crate) fn open_subsession(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let Some(source) = self
            .store
            .roster
            .iter()
            .find(|entry| entry.id == id && Self::can_open_subsession(entry))
            .cloned()
        else {
            return;
        };
        let folder_query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search folders or type a path")
        });
        let model_query = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        let task = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 8)
                .placeholder("What should this sub-session do?")
        });
        let desktop = cx.weak_entity();
        let view = cx.new(|cx: &mut Context<Subsession>| {
            cx.subscribe_in(&folder_query, window, |view, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    view.search_folders(input.read(cx).value().trim(), cx);
                    cx.notify();
                }
            }).detach();
            cx.observe(&model_query, |_, _, cx| cx.notify()).detach();
            cx.observe(&task, |_, _, cx| cx.notify()).detach();
            if let Some(desktop) = desktop.upgrade() {
                cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            }
            Subsession {
                desktop,
                folder: source.cwd.clone(),
                folder_query,
                folder_search: None,
                model: source.model.clone(),
                provider: source.provider.clone(),
                browsing: source.provider.clone(),
                model_query,
                task: task.clone(),
                error: None,
                effort: source.effort.clone(),
                source,
                worktree: true,
            }
        });
        let initial = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial.replace(false) {
                task.focus_handle(cx).focus(window, cx);
            }
            dialog
                .centered()
                .close_button(false)
                .title("New sub-session")
                .width(px(540.).min(window.viewport_size().width - px(32.)))
                .child(view.clone())
        });
    }
}

struct Subsession {
    desktop: WeakEntity<Desktop>,
    source: SessionSummary,
    folder: String,
    folder_query: Entity<InputState>,
    folder_search: Option<Task<()>>,
    model: String,
    provider: Provider,
    browsing: Provider,
    model_query: Entity<InputState>,
    task: Entity<TextareaState>,
    effort: Effort,
    worktree: bool,
    error: Option<&'static str>,
}

impl Subsession {
    fn search_folders(&mut self, query: &str, cx: &mut Context<Self>) {
        self.folder_search = (query.chars().count() >= 2 && !query.starts_with(['/', '~'])).then(|| {
            let query = query.to_owned();
            let desktop = self.desktop.clone();
            let timer = cx.background_executor().timer(Duration::from_millis(180));
            cx.spawn(async move |_, cx| {
                timer.await;
                let _ = desktop.update(cx, |app, _| app.request(ClientMessage::FindDirs { query }));
            })
        });
    }

    fn folder_picker(&self, window: &Window, cx: &Context<Self>) -> Popover {
        let width = px(488.).min(window.viewport_size().width - px(84.));
        let view = cx.weak_entity();
        let input = self.folder_query.clone();
        let trigger_style = gpui::StyleRefinement::default().w_full();
        Popover::new("subsession-folder-picker")
            .anchor(Anchor::TopLeft)
            .offset(px(6.))
            .appearance(true)
            .trigger_style(trigger_style)
            .track_focus(&input.focus_handle(cx))
            .trigger(Button::new("subsession-folder").cursor_pointer().small().outline().w_full().justify_start()
                .accessibility_label(format!("Folder, {}", self.folder))
                .icon(chrome_icon(IconName::Folder))
                .child(div().min_w_0().flex_1().truncate().child(self.folder.clone()))
                .child(chrome_icon(IconName::ChevronDown)))
            .on_open_change(move |open, window, cx| {
                if *open {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            })
            .content(move |_, _, cx| {
                let Some(entity) = view.upgrade() else { return div().into_any_element(); };
                let dialog = entity.read(cx);
                let Some(desktop) = dialog.desktop.upgrade() else { return div().into_any_element(); };
                let app = desktop.read(cx);
                let raw = dialog.folder_query.read(cx).value();
                let query = raw.trim();
                let typed = query.starts_with(['/', '~']) && query.encode_utf16().count() <= 4096;
                let lower = query.to_lowercase();
                let worktrees = ["claude-web", "tarcsweb"].map(|name| {
                    format!("{}/.cache/{name}/worktrees/", app.store.home)
                });
                let matches = |path: &str| {
                    worktrees.iter().find_map(|root| path.strip_prefix(root))
                        .unwrap_or(path).to_lowercase().contains(&lower)
                };
                let source = &dialog.source.cwd;
                let mut recent: Vec<_> = app.store.folders.iter().map(|f| &f.path)
                    .filter(|path| *path != source && matches(path)).collect();
                recent.sort_by_key(|path| !basename(path).to_lowercase().contains(&lower));
                let found = app.panel_ui.found_folders.as_ref()
                    .filter(|(requested, _)| requested == query && !typed && query.chars().count() >= 2);
                let hits = found.into_iter().flat_map(|(_, dirs)| dirs).map(|dir| &dir.path)
                    .filter(|path| *path != source && !recent.contains(path)).take(8);
                let rows: Vec<_> = typed.then_some(("Typed path", query)).into_iter()
                    .chain(matches(source).then_some(("This session", source.as_str())))
                    .chain(recent.iter().map(|path| ("Recent", path.as_str())))
                    .chain(hits.map(|path| ("Found in home", path.as_str())))
                    .collect();
                let first = rows.first().map(|(_, path)| (*path).to_owned());
                let pick = {
                    let view = view.clone();
                    let popup = cx.weak_entity();
                    move |path: String, window: &mut Window, cx: &mut gpui::App| {
                        let _ = view.update(cx, |dialog, cx| {
                            dialog.folder = path;
                            cx.notify();
                        });
                        let _ = popup.update(cx, |popup, cx| popup.dismiss(window, cx));
                    }
                };
                let folder_input = dialog.folder_query.focus_handle(cx);
                let mut previous = None;
                div().w(width).flex().flex_col().gap(px(4.))
                    .child(Input::new(&dialog.folder_query).aria_label("Search folders or type a path"))
                    .child(div().id("subsession-folder-results").max_h(px(240.)).overflow_y_scroll()
                        .children(rows.into_iter().enumerate().map(|(index, (section, path))| {
                            let heading = (previous != Some(section)).then(|| {
                                previous = Some(section);
                                div().px(px(8.)).pt(px(6.)).text_color(app.palette.muted).child(section)
                            });
                            let selected = dialog.folder == path;
                            let label = if section == "Typed path" { "Use this path" } else { basename(path) };
                            let path = path.to_owned();
                            let pick = pick.clone();
                            div().children(heading).child(Button::new(("subsession-folder-result", index)).cursor_pointer()
                                .ghost().small().w_full().justify_start()
                                .accessibility_label(format!("{label}, {path}"))
                                .child(div().flex_1().min_w_0().truncate().child(format!("{label} · {path}")))
                                .when(selected, |row| row.child("✓"))
                                .on_click(move |_, window, cx| pick(path.clone(), window, cx)))
                        }))
                        .when(first.is_none(), |list| list.child(div().px(px(8.)).text_color(app.palette.muted)
                            .child(if dialog.folder_search.is_some() && found.is_none() {
                                "Searching…"
                            } else {
                                "No folder matches"
                            }))))
                    .id("subsession-folder-content")
                    .capture_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter"
                            && !event.keystroke.modifiers.control
                            && !event.keystroke.modifiers.platform
                            && folder_input.is_focused(window)
                            && let Some(path) = &first
                        {
                            pick(path.clone(), window, cx);
                            cx.stop_propagation();
                            window.prevent_default();
                        }
                    })
                    .into_any_element()
            })
    }

    fn model_picker(&self, cx: &Context<Self>) -> Popover {
        let view = cx.weak_entity();
        let desktop = self.desktop.clone();
        let browsing = self.browsing.clone();
        let input = self.model_query.clone();
        let query = input.clone();
        Popover::new("subsession-model-picker")
            .anchor(Anchor::BottomRight)
            .offset(px(6.))
            .appearance(true)
            .track_focus(&input.focus_handle(cx))
            .trigger(Button::new("subsession-model").cursor_pointer().small().outline()
                .label(label_model(&self.model))
                .accessibility_label(format!("Model and effort, {}", label_model(&self.model)))
                .child(chrome_icon(IconName::ChevronDown)))
            .on_open_change(move |open, window, cx| {
                if *open {
                    let _ = desktop.update(cx, |app, _| app.load_model_catalog(browsing.clone()));
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            })
            .content(move |_, _, cx| {
                let Some(entity) = view.upgrade() else { return div(); };
                let dialog = entity.read(cx);
                let Some(desktop) = dialog.desktop.upgrade() else { return div(); };
                let app = desktop.read(cx);
                let query_text = query.read(cx).value();
                let (models, note) = app.model_catalog(&dialog.browsing, &query_text);
                let mut models = models.peekable();
                let note = note.or_else(|| models.peek().is_none().then(|| "No models found".into()));
                let effort_view = view.clone();
                let provider_view = view.clone();
                div().w(px(290.)).flex().flex_col().gap(px(4.))
                    .child(app.render_segments("subsession-provider", &dialog.browsing,
                        PROVIDERS.iter().map(|(provider, name)| (provider.clone(), *name, true)).collect(),
                        move |provider, cx| {
                            let _ = provider_view.update(cx, |dialog, cx| {
                                dialog.browsing = provider.clone();
                                let _ = dialog.desktop.update(cx, |app, _| app.load_model_catalog(provider));
                                cx.notify();
                            });
                        }))
                    .child(Input::new(&query).aria_label("Search models"))
                    .child(div().id("subsession-model-results").max_h(px(192.)).overflow_y_scroll()
                        .children(models.enumerate().map(|(index, model)| {
                            let selected = dialog.provider == dialog.browsing && model.matches(&dialog.model);
                            let model = model.clone();
                            let view = view.clone();
                            app.render_model_option(&model, index, selected, false, None)
                                .focusable().tab_stop(true)
                                .hover(|row| row.bg(app.palette.soft))
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |dialog, cx| {
                                        dialog.model = model.id.clone();
                                        dialog.provider.clone_from(&dialog.browsing);
                                        dialog.effort = model.compatible_effort(&dialog.effort);
                                        cx.notify();
                                    });
                                })
                        }))
                        .children(note.map(|note| div().px(px(8.)).text_color(app.palette.muted).child(note))))
                    .children(app.render_model_efforts(
                        app.model_efforts(&dialog.provider, &dialog.model),
                        &dialog.effort,
                        move |effort, cx| {
                            let _ = effort_view.update(cx, |dialog, cx| {
                                dialog.effort = effort;
                                cx.notify();
                            });
                        },
                    ))
            })
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let model = self.model.clone();
        let instruction = self.task.read(cx).text().to_string();
        let instruction = instruction.trim();
        if folder.is_empty() || instruction.is_empty() {
            return;
        }
        // The server counts UTF-16 units, as JavaScript string lengths do.
        if instruction.encode_utf16().count() > 16_000 {
            self.error = Some("Keep the task under 16,000 characters.");
            cx.notify();
            return;
        }
        if folder.encode_utf16().count() > 4_096 {
            self.error = Some("That folder path is too long.");
            cx.notify();
            return;
        }
        let result =
            self.desktop
                .update(cx, |app, cx| {
                    let source = app
                        .store
                        .roster
                        .iter()
                        .find(|session| {
                            session.id == self.source.id && Desktop::can_open_subsession(session)
                        })
                        .ok_or("The main session is no longer open.")?;
                    if source.provider == Provider::Codex
                        && !source.fresh
                        && !matches!(source.state, DockState::Done | DockState::Idle)
                    {
                        return Err("This session is busy. Try again when its turn ends.");
                    }
                    let worktree = self.worktree
                        || app.store.roster.iter().any(|session| {
                            folder_path(session) == folder && session.branch.is_some()
                        });
                    if !app.request(ClientMessage::GroupOpen {
                        session_id: source.id.clone(),
                        folder,
                        worktree,
                        instruction: instruction.to_owned(),
                        handoff: None,
                        model: (!model.is_empty()).then_some(model),
                        effort: Some(self.effort.clone()),
                    }) {
                        return Err("Not connected. Try again when the connection returns.");
                    }
                    app.dock_open = false;
                    cx.notify();
                    Ok(())
                })
                .unwrap_or(Err("The main session is no longer open."));
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}

impl Render for Subsession {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(desktop) = self.desktop.upgrade() else {
            return div();
        };
        let app = desktop.read(cx);
        let p = app.palette;
        let sharer = app
            .store
            .roster
            .iter()
            .find(|session| folder_path(session) == self.folder && session.branch.is_some())
            .map(|session| session.name.clone());
        let ready = !self.folder.is_empty() && !self.task.read(cx).text().to_string().trim().is_empty();
        let label = |text: &'static str| div().font_weight(FontWeight::MEDIUM).child(text);
        div().key_context("Subsession")
            .on_action(cx.listener(|view, _: &OpenSubsession, window, cx| view.submit(window, cx)))
            .flex().flex_col().gap(px(11.)).text_size(app.text_scale.size(TypeRole::Ui))
            .child(div().text_color(p.muted).child(if self.source.fresh {
                "This session has no conversation yet, so it starts with your task and the group’s shared summary. The main session merges the results."
            } else {
                "It starts with a handoff written from this session’s conversation, your task and the group’s shared summary. The main session merges the results."
            }))
            .child(label("Folder"))
            .child(self.folder_picker(window, cx))
            .child(div().flex().items_center().justify_between().gap(px(10.))
                .child(div().child(label("Use a separate worktree")).child(div().text_color(p.muted)
                    .child(sharer.as_ref().map_or_else(|| "Used anyway if an open session already works in this repository".to_owned(),
                        |name| format!("Required while {name} is open in this repository")))))
                .child(Switch::new("subsession-worktree").color(p.accent).checked(self.worktree || sharer.is_some())
                    .disabled(sharer.is_some()).when(sharer.is_none(), |el| el.cursor_pointer()).on_click(cx.listener(|view, checked, _, cx| {
                        view.worktree = *checked;
                        cx.notify();
                    }))))
            .child(label("Task"))
            .child(Textarea::new(&self.task).aria_label("Sub-session task").w_full())
            .child(div().flex().items_center().justify_between().gap(px(10.))
                .child(div().child(label("Model")).child(div().text_color(p.muted).child("Defaults to this session’s model")))
                .child(self.model_picker(cx)))
            .children(self.error.map(|error| div().id("subsession-error").role(Role::Alert).aria_label(error).text_color(p.red).child(error)))
            .child(div().flex().gap(px(8.)).justify_end()
                .child(Button::new("cancel-subsession").cursor_pointer().ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(Button::new("open-subsession").cursor_pointer().primary().label("Open sub-session").disabled(!ready)
                    .on_click(cx.listener(|view, _, window, cx| view.submit(window, cx)))))
    }
}
