use super::{basename, chrome_icon, folder_path};
use crate::{
    composer::{PROVIDERS, label_model},
    i18n::{tr, trf},
    protocol::{
        ClientMessage, DockState, Effort, GroupMember, Provider, SessionSummary,
    },
    shell::Desktop,
    theme::{
        CODE_FONT,
        dialog::{self as kit, KitDisabled as _},
    },
};
use gpui::{
    Anchor, AnyElement, AppContext, Context, ElementId, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Task,
    Styled, WeakEntity, Window, actions, div, point, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState, TextareaState},
    menu::ContextMenuExt as _,
    popover::Popover,
    switch::Switch,
};
use gpui_kit_assets::IconName;
use std::{cell::Cell, collections::HashSet, time::Duration};

#[derive(gpui::IntoElement)]
struct SidebarRowActions {
    id: SharedString,
    row: AnyElement,
    buttons: [Option<Button>; 2],
    rest: gpui::Hsla,
    hover: gpui::Hsla,
    menu_open: bool,
    lite: bool,
}

impl gpui::RenderOnce for SidebarRowActions {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let key = (ElementId::from("sidebar-row-actions"), self.id);
        let state = window.use_keyed_state(key.clone(), cx, |_, cx| {
            (cx.focus_handle(), crate::theme::HoverFade::default())
        });
        let (focus, hovered) = {
            let (focus, fade) = state.read(cx);
            (focus.clone(), fade.hovered)
        };
        let shown = hovered || window.last_input_was_keyboard() && focus.contains_focused(window, cx);
        let opacity = if self.lite || cx.reduce_motion() || !window.is_visible() {
            f32::from(shown)
        } else {
            state.update(cx, |(_, fade), cx| fade.opacity_over(shown, 0.12, window, cx))
        };
        let color = if hovered || self.menu_open { self.hover } else { self.rest };
        let view = window.current_view();
        div().id(key)
            .track_focus(&focus)
            .tab_stop(false)
            .group("session-picker-item")
            .relative().flex().min_w_0().items_center()
            .on_hover(move |hovered, _, cx| {
                state.update(cx, |(_, fade), _| fade.hovered = *hovered);
                cx.notify(view);
            })
            .child(div().flex_1().min_w_0().child(self.row))
            .when(shown || opacity > 0., |row| {
                row.child(div().absolute().right(px(6.)).top(px(5.)).flex().gap(px(2.)).pl(px(2.))
                    .bg(color).opacity(opacity)
                    .child(div().absolute().right(gpui::relative(1.)).top_0().bottom_0().w(px(16.))
                        .bg(gpui::linear_gradient(90., gpui::linear_color_stop(color.opacity(0.), 0.),
                            gpui::linear_color_stop(color, 1.))))
                    .children(self.buttons.into_iter().flatten().map(|button| button.tab_stop(shown))))
            })
    }
}

actions!(subsession, [OpenSubsession]);

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-enter", OpenSubsession, Some("Subsession > Input")),
        KeyBinding::new("cmd-enter", OpenSubsession, Some("Subsession > Input")),
    ]);
}

impl Desktop {
    // A paired session sits under the open session that controls it, unless either one is a sub-session.
    pub(super) fn pair_owner(&self, session: &SessionSummary) -> Option<&SessionSummary> {
        let by = crate::panels::pairing::controller(session)?;
        if session.group.is_some() {
            return None;
        }
        self.store
            .roster
            .iter()
            .find(|row| row.id == by && row.group.as_ref().is_none_or(|group| group.main_id == row.id))
    }

    // A pinned session outside a group or pair leaves its folder for the Pinned section.
    pub(super) fn pinned_alone(&self, session: &SessionSummary) -> bool {
        session.group.is_none()
            && self.pair_owner(session).is_none()
            && self.panel_ui.pinned.contains(&session.id)
    }

    // A session's row with the rows that belong to it below, like a sub-session group.
    pub(super) fn session_tree(
        &self,
        id: &str,
        main: Option<AnyElement>,
        children: Vec<AnyElement>,
        label: String,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id((
                ElementId::from("session-group"),
                SharedString::from(id.to_owned()),
            ))
            .min_w_0()
            .children(main)
            .when(!children.is_empty(), |row| {
                row.child(
                    div()
                        .id("subsessions")
                        .role(Role::Group)
                        .aria_label(label)
                        .ml(px(13.))
                        .pl(px(6.))
                        .border_l_1()
                        .border_color(self.palette.line)
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .children(children),
                )
            })
    }

    pub(super) fn picker_folder<'a>(&'a self, session: &'a SessionSummary) -> &'a str {
        if let Some(owner) = self.pair_owner(session) {
            return folder_path(owner);
        }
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

    /// Web `SubsessionDialog`'s rule, now for a paired session: not a paired target, another account or a group child.
    pub(crate) fn can_open_subsession(session: &SessionSummary) -> bool {
        crate::panels::pairing::controller(session).is_none()
            && session.account_id.as_deref().unwrap_or("main") == "main"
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
                    .accessibility_label(format!("{}, {}", basename(folder), trf("{n} sessions", &[("n", &count)])))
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
                    .accessibility_label(trf("New session in {folder}", &[("folder", &basename(&folder))]))
                    .opacity(0.).group_hover("folder-header", |button| button.opacity(1.))
                    .focus_visible(|button| button.opacity(1.))
                    .disabled(!self.can_write())
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_folder(folder.clone(), window, cx);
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
                    let header = header.unwrap_or_else(|| self.folder_header(folder, count, busy, side, cx));
                    if side {
                        super::morph::SidebarShift {
                            id: "sidebar-folder-header-motion".into(),
                            child: header,
                            scroll: self.sidebar_scroll.clone(),
                            lite: self.lite_mode(),
                        }.into_any_element()
                    } else {
                        header
                    }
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
                    let shift = |id: &str, child| {
                        if sidebar.is_some() {
                            super::morph::SidebarShift {
                                id: (ElementId::from("sidebar-group-motion"), SharedString::from(id.to_owned())).into(),
                                child,
                                scroll: self.sidebar_scroll.clone(),
                                lite: self.lite_mode(),
                            }.into_any_element()
                        } else {
                            child
                        }
                    };
                    // Whichever of a pair comes first places the whole pair.
                    let lead: &SessionSummary = self.pair_owner(session)
                        .and_then(|owner| sessions.iter().copied().find(|row| row.id == owner.id))
                        .unwrap_or(session);
                    let paired = |owner: &str| sessions.iter()
                        .filter(|row| self.pair_owner(row).is_some_and(|row| row.id == owner))
                        .map(|row| live_row(row))
                        .collect::<Vec<_>>();
                    let Some(link) = &lead.group else {
                        if !rendered.insert(lead.id.as_str()) {
                            return None;
                        }
                        let row = live_row(lead);
                        let children = paired(&lead.id);
                        return Some(shift(&lead.id, if children.is_empty() {
                            row
                        } else {
                            self.session_tree(&lead.id, Some(row), children, tr("Paired").into()).into_any_element()
                        }));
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
                    children.extend(paired(&link.main_id));
                    let name = group
                        .map(|group| group.main.name.as_str())
                        .or_else(|| {
                            sessions
                                .iter()
                                .find(|session| session.id == link.main_id)
                                .map(|session| session.name.as_str())
                        })
                        .unwrap_or(tr("main session"));
                    Some(shift(&link.id,
                        self.session_tree(&link.id, main, children, trf("Sub-sessions of {name}", &[("name", &name)]).to_string())
                            .when_some(group.filter(|group| sidebar.is_some() && group.cleanup_notice && group.cleanup_at.is_some()), |row, group| {
                                let id = group.id.clone();
                                row.child(div().flex().items_center().gap(px(4.)).ml(px(13.))
                                    .text_size(px(12.)).text_color(p.faint).child(tr("Group cleanup scheduled"))
                                    .child(Button::new("keep-sidebar-group").cursor_pointer().ghost().xsmall().label(tr("Keep"))
                                        .disabled(!self.can_write())
                                        .accessibility_label(tr("Keep group"))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.request(ClientMessage::GroupKeep { group_id: id.clone() });
                                            cx.notify();
                                        }))))
                            })
                            .into_any_element(),
                    ))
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
        let add = can_add.then(|| Button::new((
            ElementId::from("new-subsession"),
            SharedString::from(id.clone()),
        )).cursor_pointer()
            .ghost()
            .xsmall()
            .size(px(24.))
            .child(super::path_icon(12, "M6 1.5v9M1.5 6h9").size(px(12.)).text_color(p.muted))
            .tooltip(tr("New paired session"))
            .accessibility_label(trf("New paired session of {session}", &[("session", &session.name)]))
            .disabled(!self.can_write())
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_subsession(id.clone(), window, cx)
            })));
        if let Some((numbered, brief)) = sidebar {
            let (rest, hover) = self.sidebar_row_colors(session);
            let number = numbered.iter().position(|tab| tab.id == session.id);
            SidebarRowActions {
                id: session.id.clone().into(),
                row: self.sidebar_session_row(session, brief, number, cx),
                buttons: [add, Some(Button::new("close-sidebar-session").cursor_pointer().ghost().xsmall().size(px(24.))
                        .child(super::path_icon(14, "M4 4l6 6M10 4l-6 6").size(px(14.)).text_color(p.muted))
                        .accessibility_label(trf("Close {session}", &[("session", &session.name)]))
                        .tooltip(tr("Close session"))
                        .disabled(!self.can_write())
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.close_session(close_id.clone(), window, cx);
                        })))],
                rest: rest.unwrap_or(p.surface),
                hover,
                menu_open: self.dock_motion.tab_menu_id() == Some(session.id.as_str()),
                lite: self.lite_mode(),
            }.into_any_element()
        } else {
            div().id((ElementId::from("session-picker-item"), SharedString::from(session.id.clone())))
                .group("session-picker-item").relative().flex().min_w_0().items_center()
                .child(div().flex_1().min_w_0().child(self.render_tab(session, true, false, 0., 0., 128., false, cx)))
                .child(div().children(add))
                .into_any_element()
        }
    }

    fn closed_picker_row(&self, member: &GroupMember, cx: &Context<Self>) -> AnyElement {
        let id = member.saved_id.clone();
        let status = tr(if id.is_some() { "Closed##session" } else { "No history" });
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
            InputState::new(window, cx).placeholder(tr("Search folders or type a path"))
        });
        let model_query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search models")));
        let task = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder(tr("What should this session do?"))
        });
        let desktop = cx.weak_entity();
        let view = cx.new(|cx: &mut Context<Subsession>| {
            cx.subscribe_in(&folder_query, window, |view, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    view.search_folders(input.read(cx).value().trim(), cx);
                    view.folder_scroll.set_offset(point(px(0.), px(0.)));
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
                folder_scroll: ScrollHandle::new(),
                folder_open: false,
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
        let p = self.palette;
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial.replace(false) {
                task.focus_handle(cx).focus(window, cx);
            }
            crate::theme::dialog::compact_frame(dialog, 520., p, window, cx).child(view.clone())
        });
    }
}

struct Subsession {
    desktop: WeakEntity<Desktop>,
    source: SessionSummary,
    folder: String,
    folder_query: Entity<InputState>,
    folder_search: Option<Task<()>>,
    folder_scroll: ScrollHandle,
    folder_open: bool,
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

    fn folder_path_label(path: &str, home: &str) -> String {
        match path.strip_prefix(home) {
            Some(tail) if !home.is_empty() && (tail.is_empty() || tail.starts_with('/')) => format!("~{tail}"),
            _ => path.to_owned(),
        }
    }

    fn folder_picker(&self, p: crate::theme::Palette, home: &str, window: &Window, cx: &Context<Self>) -> Popover {
        let width = px(464.).min(window.viewport_size().width - px(88.));
        let view = cx.weak_entity();
        let input = self.folder_query.clone();
        let trigger_style = gpui::StyleRefinement::default().w_full();
        let short = Self::folder_path_label(&self.folder, home);
        let open_view = view.clone();
        Popover::new("subsession-folder-picker")
            .anchor(Anchor::TopLeft)
            .offset(px(6.))
            .appearance(true)
            .p(px(6.))
            .trigger_style(trigger_style)
            .track_focus(&input.focus_handle(cx))
            // Web `.set-fp.ssd-fp`: 38px, 0 12px, 10px corners, surface with a line edge that turns coral while open.
            .trigger(Button::new("subsession-folder").cursor_pointer().w_full().justify_start()
                .h(px(38.)).px(px(12.)).rounded(px(10.)).bg(p.surface)
                .border_color(if self.folder_open { p.accent } else { p.line })
                .text_size(px(15.)).text_color(p.ink)
                .accessibility_label(format!("{}, {}", tr("Folder"), self.folder))
                .child(div().flex_1().min_w_0().flex().items_center().gap(px(8.))
                    .child(chrome_icon(IconName::Folder).text_color(p.muted))
                    .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(basename(&self.folder).to_owned()))
                    .child(div().min_w_0().truncate().font_family(CODE_FONT).text_size(px(13.)).text_color(p.muted).child(short)))
                .child(chrome_icon(if self.folder_open { IconName::ChevronUp } else { IconName::ChevronDown })
                    .text_color(p.muted)))
            .on_open_change(move |open, window, cx| {
                if *open {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
                let _ = open_view.update(cx, |dialog, cx| {
                    dialog.folder_open = *open;
                    if *open {
                        dialog.folder_scroll.set_offset(point(px(0.), px(0.)));
                    }
                    cx.notify();
                });
            })
            .content(move |_, window, cx| {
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
                            dialog.folder_open = false;
                            cx.notify();
                        });
                        let _ = popup.update(cx, |popup, cx| popup.dismiss(window, cx));
                    }
                };
                let folder_input = dialog.folder_query.focus_handle(cx);
                let row_height = px(54.);
                let heading_height = px(30.);
                // The web's 380px cap includes the search band and popover padding.
                let height_budget = px(380. - 34. - 4. - 12.);
                let mut last_section = None;
                let results_height = rows.iter()
                    .scan(px(0.), |height, (section, _)| {
                        if last_section != Some(*section) {
                            *height += heading_height;
                            last_section = Some(*section);
                        }
                        *height += row_height;
                        Some(*height)
                    })
                    .take_while(|height| *height <= height_budget)
                    .last()
                    .unwrap_or(row_height);
                let scroll = dialog.folder_scroll.clone();
                let mut previous = None;
                div().w(width).flex().flex_col().gap(px(4.))
                    .child(crate::theme::dialog::field(&dialog.folder_query, tr("Search folders or type a path"), false, app.palette, window, cx))
                    .child(div().relative().child(div().id("subsession-folder-results").max_h(results_height)
                        .overflow_y_scroll().track_scroll(&scroll)
                        .children(rows.into_iter().enumerate().map(|(index, (section, path))| {
                            let heading = (previous != Some(section)).then(|| {
                                previous = Some(section);
                                div().h(heading_height).px(px(10.)).pt(px(8.)).text_size(px(12.))
                                    .line_height(px(18.)).text_color(p.faint).child(tr(section))
                            });
                            let selected = dialog.folder == path;
                            let name = if section == "Typed path" { tr("Use this path") } else { basename(path) }.to_owned();
                            let short = Self::folder_path_label(path, &app.store.home);
                            let path = path.to_owned();
                            let pick = pick.clone();
                            div().children(heading).child(Button::new(("subsession-folder-result", index)).cursor_pointer()
                                .ghost().h(row_height).w_full().px(px(10.)).py(px(7.)).rounded(px(8.))
                                .accessibility_label(format!("{name}, {path}"))
                                .child(div().flex_1().min_w_0().flex().flex_col()
                                    .child(div().flex().items_center().gap(px(9.))
                                        .child(chrome_icon(IconName::Folder).size(px(14.)).flex_none().text_color(p.muted))
                                        .child(div().flex_1().min_w_0().truncate().text_size(px(15.)).line_height(px(22.5))
                                            .text_color(p.ink).child(name))
                                        .when(selected, |row| row.child(div().flex_none().text_color(p.accent_text).child("✓"))))
                                    .child(div().pl(px(23.)).min_w_0().truncate().font_family(CODE_FONT)
                                        .text_size(px(13.)).line_height(px(17.)).text_color(p.faint).child(short)))
                                .on_click(move |_, window, cx| pick(path.clone(), window, cx)))
                        }))
                        .when(first.is_none(), |list| list.child(div().px(px(8.)).text_color(app.palette.muted)
                            .child(tr(if dialog.folder_search.is_some() && found.is_none() {
                                "Searching…"
                            } else {
                                "No folder matches"
                            })))))
                        .child(super::menu_bottom_fade(scroll, p.surface, 18.)))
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

    fn model_picker(&self, p: crate::theme::Palette, cx: &Context<Self>) -> Popover {
        let view = cx.weak_entity();
        let desktop = self.desktop.clone();
        let browsing = self.browsing.clone();
        let input = self.model_query.clone();
        let query = input.clone();
        let effort = match &self.effort {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
            Effort::Ultra => "ultra",
            Effort::Unknown(name) => name.as_str(),
        };
        let model = label_model(&self.model);
        Popover::new("subsession-model-picker")
            .anchor(Anchor::BottomRight)
            .offset(px(6.))
            .appearance(true)
            .track_focus(&input.focus_handle(cx))
            // Web `.ssd .set-swrow .seg`: 36px, 0 10px, 8px corners, a line edge, muted text with the model in ink.
            .trigger(Button::new("subsession-model").cursor_pointer().ghost()
                .h(px(36.)).px(px(10.)).rounded(px(8.)).border_1().border_color(p.line)
                .text_size(px(14.)).text_color(p.muted)
                .accessibility_label(trf("Model and effort, {model} · {effort}", &[("model", &model), ("effort", &effort)]))
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().text_color(p.ink).child(model.clone()))
                    .child("·")
                    .child(effort.to_owned())
                    .child(chrome_icon(IconName::ChevronDown))))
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
                let note = note.or_else(|| models.peek().is_none().then(|| tr("No models found").into()));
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
                    .child(Input::new(&query).aria_label(tr("Search models")))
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
        let home = app.store.home.clone();
        // Web `.set-l`: a 15px name with its 13px muted note on the same baseline, wrapping under it when narrow.
        let row_label = |name: AnyElement, note: String| {
            div().flex_1().min_w_0().flex().flex_wrap().items_baseline().gap_x(px(10.)).gap_y(px(2.))
                .child(name)
                .child(div().text_size(px(13.)).line_height(px(18.85)).text_color(p.muted).child(note))
        };
        let row_name = |text: &'static str| div().text_size(px(15.)).line_height(px(22.5)).text_color(p.ink).child(tr(text));
        let hint = if self.source.fresh {
            "This session has no conversation yet, so it starts with your task."
        } else {
            "It starts with a handoff written from this session's conversation and your task."
        };
        kit::compact_body(tr("New paired session"), Some(tr(hint).into()), p).key_context("Subsession")
            .text_size(app.text_scale.size(crate::theme::TypeRole::Ui))
            .on_action(cx.listener(|view, _: &OpenSubsession, window, cx| view.submit(window, cx)))
            .child(kit::labeled(tr("Folder"), self.folder_picker(p, &home, window, cx), p))
            .child(div().flex().items_center().justify_between().gap(px(16.))
                .child(row_label(row_name("Use a separate worktree").into_any_element(),
                    sharer.as_ref().map_or_else(|| tr("Used anyway if an open session already works in this repository").to_owned(),
                        |name| trf("Required while {session} is open in this repository", &[("session", name)]))))
                .child(Switch::new("subsession-worktree").color(p.accent).checked(self.worktree || sharer.is_some())
                    .disabled(sharer.is_some()).when(sharer.is_none(), |el| el.cursor_pointer()).on_click(cx.listener(|view, checked, _, cx| {
                        view.worktree = *checked;
                        cx.notify();
                    }))))
            .child(kit::labeled(tr("Task"),
                kit::text_area(&self.task, tr("Task"), false, p, window, cx).min_h(px(76.)), p))
            .child(div().flex().items_center().justify_between().gap(px(16.))
                .child(row_label(row_name("Model").font_weight(FontWeight::MEDIUM).into_any_element(),
                    tr("Defaults to this session’s model").to_owned()))
                .child(self.model_picker(p, cx)))
            .children(self.error.map(tr).map(|error| div().id("subsession-error").role(Role::Alert).aria_label(error)
                .text_size(px(13.)).text_color(p.red).child(error)))
            .child(kit::actions()
                .child(kit::secondary_button("cancel-subsession", tr("Cancel"), p).on_click(|_, window, cx| window.close_dialog(cx)))
                .child(kit::primary_button("open-subsession", tr("Open paired session"), p, cx).kit_disabled(!ready)
                    .on_click(cx.listener(|view, _, window, cx| view.submit(window, cx)))))
    }
}
