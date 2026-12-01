use super::{ChromeMenu, basename, chrome_icon};
use crate::{
    protocol::{ClientMessage, DockState, HandoffPhase, PastSession, Provider, RemoteStateState, SessionKind},
    shell::Desktop,
};
use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, point, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::cell::Cell;

struct TitleEdit {
    input: Entity<InputState>,
    _events: Subscription,
}

#[derive(IntoElement)]
struct SessionTitle {
    id: String,
    name: String,
    width: Pixels,
    font_size: Pixels,
    editable: bool,
    commander: bool,
    focus: FocusHandle,
    palette: crate::theme::Palette,
    desktop: WeakEntity<Desktop>,
}

impl SessionTitle {
    fn finish(edit: &Entity<Option<TitleEdit>>, id: &str, original: &str, desktop: &WeakEntity<Desktop>, save: bool, cx: &mut App) {
        let Some(active) = edit.update(cx, |edit, cx| {
            let active = edit.take();
            if active.is_some() {
                cx.notify();
            }
            active
        }) else {
            return;
        };
        let value = active.input.read(cx).value();
        let title = value.trim();
        if save && !title.is_empty() && title != original {
            let _ = desktop.update(cx, |app, _| {
                if app.is_selected(id) && app.can_write() {
                    app.request(ClientMessage::Rename { id: id.into(), title: title.into() });
                }
            });
        }
    }
}

impl RenderOnce for SessionTitle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let edit = window.use_keyed_state(
            (gpui::ElementId::from("session-title-edit"), self.id.clone()),
            cx,
            |_, _| None::<TitleEdit>,
        );
        let Self { id, name, width, font_size, editable, commander, focus, palette, desktop } = self;
        if let Some(active) = edit.read(cx) {
            let input = active.input.clone();
            let chars = input.read(cx).value();
            let font = window.text_style().font().bold();
            let text_width = window.text_system().shape_line(chars.clone(), font_size, &[gpui::TextRun {
                len: chars.len(), font, color: palette.ink,
                background_color: None, underline: None, strikethrough: None,
            }], None).width;
            let cancel = edit.clone();
            let outside_input = input.clone();
            return div()
                .id("session-title-editor")
                .w((text_width + px(16.)).max(px(80.)).min(width))
                .capture_action(move |_: &Escape, window, cx| {
                    cx.stop_propagation();
                    Self::finish(&cancel, &id, &name, &desktop, false, cx);
                    focus.focus(window, cx);
                })
                .on_mouse_down_out(move |_, window, cx| {
                    if outside_input.focus_handle(cx).is_focused(window) {
                        window.blur(cx);
                    }
                })
                .child(Input::new(&input)
                    .aria_label("Session name")
                    .xsmall()
                    .appearance(false).rounded(px(6.)).bg(palette.soft)
                    .px(px(6.))
                    .text_size(font_size).line_height(px(16.)).font_weight(gpui::FontWeight::BOLD))
                .into_any_element();
        }
        let heading = div().id("session-title").role(Role::Heading).max_w(width).truncate()
            .text_size(font_size).font_weight(gpui::FontWeight::BOLD).child(name.clone());
        if commander || !editable {
            return heading.into_any_element();
        }
        Button::new("rename-title").cursor_pointer()
            .track_focus(&focus)
            .xsmall().ghost().px(px(0.)).gap(px(6.))
            .child(heading)
            .child(super::path_icon(14, "M9.2 2.8l2 2L5 11H3v-2zM8 4l2 2")
                .size(px(12.)).text_color(palette.faint))
            .accessibility_label("Rename session")
            .on_click(move |_, window, cx| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone())
                    .validate(|title, _| title.encode_utf16().count() <= 80));
                let weak_edit = edit.downgrade();
                let (id, name, desktop, focus) = (id.clone(), name.clone(), desktop.clone(), focus.clone());
                let events = edit.update(cx, |_, cx| {
                    cx.subscribe_in(&input, window, move |_, _, event: &InputEvent, window, cx| {
                        let enter = matches!(event, InputEvent::PressEnter { .. });
                        if enter || matches!(event, InputEvent::Blur) {
                            let (weak_edit, id, name, desktop, focus) =
                                (weak_edit.clone(), id.clone(), name.clone(), desktop.clone(), focus.clone());
                            window.defer(cx, move |window, cx| {
                                if let Some(edit) = weak_edit.upgrade() {
                                    Self::finish(&edit, &id, &name, &desktop, true, cx);
                                    if enter {
                                        focus.focus(window, cx);
                                    }
                                }
                            });
                        } else if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    })
                });
                input.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
                edit.update(cx, |edit, cx| {
                    *edit = Some(TitleEdit { input, _events: events });
                    cx.notify();
                });
            })
            .into_any_element()
    }
}

fn recent_menu_item(
    label: &'static str,
    description: &'static str,
    icon: gpui_component::Icon,
    palette: crate::theme::Palette,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        div().flex().flex_col().py(px(8.))
            .child(
                div().flex().items_center().gap(px(9.)).text_size(px(15.)).line_height(px(22.))
                    .child(icon.clone().size(px(14.)).text_color(palette.muted))
                    .child(label),
            )
            .child(
                div().pl(px(23.)).text_size(px(13.)).line_height(px(17.))
                    .text_color(palette.muted).child(description),
            )
    })
}

impl Desktop {
    pub(super) fn recent_session_menu(
        &self,
        id: String,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let desktop = cx.weak_entity();
        let web = self.web_url();
        let palette = self.palette;
        let enabled = self.store.connected() && self.stress.is_none();
        move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let open_id = id.clone();
            let open_desktop = desktop.clone();
            let widget_url = web.clone();
            let history = super::path_icon(12, "M10.6 6a4.6 4.6 0 1 1-9.2 0 4.6 4.6 0 0 1 9.2 0zM6 3.6V6l1.6 1.1");
            let widget = super::path_icon(12, "M3.2 1.8h5.6a2 2 0 0 1 2 2v4.4a2 2 0 0 1-2 2H3.2a2 2 0 0 1-2-2V3.8a2 2 0 0 1 2-2zM3.6 4.4h4.8m-4.8 2h2.8");
            let mut menu = menu.min_w(px(272.)).max_w(px(272.))
                .item(recent_menu_item("Open", "Picks it up where it stopped", history, palette)
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        let _ = open_desktop.update(cx, |app, cx| app.open_session(open_id.clone(), window, cx));
                    }))
                .item(recent_menu_item("Open as widget", "Reopens it beside this session", widget, palette)
                    .disabled(widget_url.is_none())
                    .on_click(move |_, _, cx| {
                        if let Some(url) = &widget_url {
                            cx.open_url(url);
                        }
                    }));
            for (label, description, icon, confirmation, message) in [
                ("Archive", "Closes it and hides it from the list",
                    "M2 3h10v2.5H2zM3 5.5V11h8V5.5M5.8 7.8h2.4",
                    "Hide this session from recent sessions?",
                    ClientMessage::Archive { id: id.clone(), archived: true }),
                ("Delete", "Removes the transcript for good",
                    "M2.5 4h9M5.5 4V2.6h3V4M3.8 4l.6 7.4h5.2l.6-7.4",
                    "Permanently remove this session and its transcript?",
                    ClientMessage::Delete { id: id.clone(), worktree: None }),
            ] {
                if matches!(message, ClientMessage::Delete { .. }) {
                    menu = menu.separator();
                }
                let desktop = desktop.clone();
                menu = menu.item(recent_menu_item(label, description, super::path_icon(14, icon), palette)
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            app.confirm_session_change(label, confirmation, message.clone(), window, cx);
                        });
                    }));
            }
            menu
        }
    }

    pub(super) fn render_recent(
        &self,
        session: &PastSession,
        sidebar: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = session.id.clone();
        let enabled = self.store.connected() && self.stress.is_none();
        let menu = self.recent_session_menu(id.clone(), cx);
        let key = format!("recent-{id}");
        let open = cx.listener(move |app, _: &gpui::ClickEvent, window, cx| {
            if enabled {
                app.open_session(id.clone(), window, cx);
            }
        });
        if !sidebar {
            return Button::new(key).cursor_pointer()
                .small()
                .ghost()
                .w_full()
                .justify_start()
                .icon(chrome_icon(IconName::Clock))
                .label(format!("{} · {}", session.name, basename(&session.cwd)))
                .disabled(!enabled)
                .on_click(open)
                .context_menu(menu)
                .into_any_element();
        }

        let p = self.palette;
        let age = super::popover::relative_activity(session.last_modified as i64);
        let provider = match session.provider {
            Provider::Codex => Some("Codex"),
            Provider::Opencode => Some("OpenCode"),
            _ => None,
        };
        Button::new(key).cursor_pointer()
            .ghost()
            .small()
            .accessibility_label(format!("{}, {age}", session.name))
            .disabled(!enabled)
            .w_full()
            .min_w_0()
            .flex_none()
            .h(px(32.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .text_color(p.muted)
            .child(
                div().w_full().min_w_0().h(px(20.)).flex().items_center().gap(px(10.))
                    .child(
                        div().size(px(20.)).flex_none().flex().items_center().justify_center()
                            .child(chrome_icon(IconName::Clock).size(px(12.)).text_color(p.faint)),
                    )
                    .child(
                        div().flex_1().min_w_0().flex().items_center().gap(px(6.))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).child(session.name.clone()))
                            .children(provider.map(|provider| {
                                div().flex_none().px(px(6.)).rounded(px(4.)).border_1().border_color(p.line2)
                                    .text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).child(provider)
                            }))
                            .child(div().flex_none().max_w(gpui::relative(0.48)).truncate()
                                .text_size(px(13.)).text_color(p.faint).child(age)),
                    ),
            )
            .on_click(open)
            .context_menu(menu)
            .into_any_element()
    }

    pub(crate) fn open_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.roster.iter().any(|session| session.id == id) {
            self.select(id, window, cx);
        } else if self.stress.is_none() {
            self.request(ClientMessage::Resume { id, widget: None });
        }
        self.dock_open = false;
        cx.notify();
    }

    pub(crate) fn render_title_row(&self, max_width: gpui::Pixels, cx: &Context<Self>) -> impl IntoElement {
        use gpui::{InteractiveElement as _, Role};
        div()
            .id("conversation-title")
            .role(Role::Group)
            .aria_label("Current session")
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.))
            .px(px(12.))
            .gap(px(4.))
            .child({
                let bounds = self.title_row_bounds.clone();
                gpui::canvas(move |area, _, _| bounds.set(Some(area)), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
            })
            .children(self.store.selected().map(|session| {
                let id = session.id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .min_w_0()
                    .child(SessionTitle {
                        id: id.clone(),
                        name: session.name.clone(),
                        width: max_width,
                        font_size: px(12.),
                        editable: self.can_write(),
                        commander: session.kind == Some(SessionKind::Commander),
                        focus: self.rename_title_focus.clone(),
                        palette: self.palette,
                        desktop: cx.weak_entity(),
                    })
                    .child(
                        div().relative().child(
                        Button::new("session-menu").cursor_pointer()
                            .when_some(self.dock_motion.chrome_trigger(&ChromeMenu::App), |button, focus| button.track_focus(focus))
                            .xsmall()
                            .ghost()
                            .w(px(20.))
                            .child(self.chrome_chevron(ChromeMenu::App, 180, 9., cx)
                                .text_color(self.palette.muted.opacity(0.7)))
                            .when(self.dock_motion.menu_open(&ChromeMenu::App), |button| {
                                button.bg(self.palette.soft)
                            })
                            .accessibility_label("Session tools")
                            .on_click(cx.listener(|app, event: &gpui::ClickEvent, window, cx| {
                                let at = app.dock_motion.app_menu_anchor.get()
                                    .unwrap_or_else(|| point(event.position().x, event.position().y + px(18.)));
                                app.toggle_chrome_menu(
                                    ChromeMenu::App,
                                    at,
                                    window,
                                    cx,
                                );
                            })),
                        ).child(gpui::canvas({
                            let anchor = self.dock_motion.app_menu_anchor.clone();
                            move |bounds, _, _| anchor.set(Some(point(bounds.center().x, bounds.bottom() + px(8.))))
                        }, |_, _, _, _| {}).absolute().inset_0()),
                    )
                    .children(session.remote.as_ref().map(|remote| {
                        let p = self.palette;
                        let (label, status, color, bg) = match remote.state {
                            RemoteStateState::On => (
                                "Remote",
                                "Remote Control is on",
                                p.accent_text,
                                p.appearance.color("--coral-wash").unwrap_or(p.soft),
                            ),
                            RemoteStateState::Error => (
                                "Remote failed",
                                "Remote Control stopped",
                                p.red,
                                p.appearance.color("--redT").unwrap_or(p.soft),
                            ),
                            _ => ("Connecting…", "Connecting to claude.ai…", p.muted, p.soft),
                        };
                        let url = remote.url.clone();
                        let error = remote.error.clone();
                        let failed = remote.state == RemoteStateState::Error;
                        let desktop = cx.weak_entity();
                        let enabled = self.can_write();
                        Button::new("remote-control").cursor_pointer()
                            .ghost()
                            .xsmall()
                            .h(px(22.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .bg(bg)
                            .text_color(color)
                            .text_size(px(12.))
                            .icon(chrome_icon(IconName::Smartphone).size(px(12.)))
                            .label(label)
                            .accessibility_label(format!("Remote Control, {label}"))
                            .dropdown_menu(move |menu, _, _| {
                                let mut menu = menu.label(status);
                                if let Some(error) = &error {
                                    menu = menu.label(error.clone());
                                }
                                if let Some(url) = &url {
                                    let copy = url.clone();
                                    let open = url.clone();
                                    menu = menu
                                        .item(
                                            PopupMenuItem::new("Copy link")
                                                .icon(IconName::Copy)
                                                .on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(copy.clone()),
                                                    )
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Open")
                                                .icon(IconName::ExternalLink)
                                                .on_click(move |_, _, cx| cx.open_url(&open)),
                                        );
                                }
                                let action = |label, on| {
                                    let desktop = desktop.clone();
                                    let session_id = id.clone();
                                    PopupMenuItem::new(label).disabled(!enabled).on_click(
                                        move |_, _, cx| {
                                            let _ = desktop.update(cx, |app, _| {
                                                app.request(ClientMessage::RemoteControl {
                                                    session_id: session_id.clone(),
                                                    on,
                                                })
                                            });
                                        },
                                    )
                                };
                                menu.item(action(
                                    if failed { "Dismiss" } else { "Turn off" },
                                    false,
                                ))
                                .when(failed, |menu| menu.item(action("Try again", true)))
                            })
                    }))
                    .children(session.branch.as_ref().map(|branch| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .ml(px(5.))
                            .px(px(5.))
                            .rounded(px(5.))
                            .text_size(self.text_scale.size(crate::theme::TypeRole::Meta))
                            .text_color(self.palette.muted)
                            .font_family(crate::theme::CODE_FONT)
                            .child(
                                chrome_icon(IconName::GitBranch)
                                    .with_size(gpui_component::Size::Size(px(12.))),
                            )
                            .child(branch.clone())
                    }))
            }))
    }

    pub(super) fn tab_menu(&self, id: &str, cx: &Context<Self>) -> AnyElement {
        let Some(session) = self.store.roster.iter().find(|session| session.id == id) else {
            return div().into_any_element();
        };
        let working = matches!(session.state, DockState::Working | DockState::Waiting);
        let busy = working || session.background;
        let enabled = self.store.connected() && self.stress.is_none();
        let handing = self.store.notifications.get(id)
            .and_then(|notices| notices.handoff.as_ref())
            .is_some_and(|handoff| matches!(handoff.phase, HandoffPhase::Writing | HandoffPhase::Compacting | HandoffPhase::Handing));
        let pinned = self.panel_ui.pinned.iter().any(|item| item == id);
        let id = &session.id;
        let action =
            |label,
             icon,
             detail,
             side,
             enabled,
             run: fn(&mut Desktop, String, &mut Window, &mut Context<Self>)| {
                let id = id.clone();
                self.chrome_menu_row(
                    label,
                    icon,
                    Some(detail),
                    side,
                    enabled,
                    cx,
                    move |app, window, cx| {
                        run(app, id.clone(), window, cx);
                    },
                )
            };
        let wire = |label, icon, detail, side, enabled, message: ClientMessage| {
            self.chrome_menu_row(
                label,
                icon,
                Some(detail),
                side,
                enabled,
                cx,
                move |app, _, cx| {
                    app.request(message.clone());
                    cx.notify();
                },
            )
        };
        let confirm = |label, icon, detail, message: ClientMessage| {
            self.chrome_menu_row(
                label,
                icon,
                Some(detail),
                None,
                enabled,
                cx,
                move |app, window, cx| {
                    app.confirm_session_change(label, detail, message.clone(), window, cx);
                },
            )
        };
        let web = self.web_url();
        let fallback = |label, icon, detail| {
            let web = web.clone();
            self.chrome_menu_row(
                label,
                icon,
                Some(detail),
                None,
                web.is_some(),
                cx,
                move |_, _, cx| {
                    if let Some(url) = &web {
                        cx.open_url(url);
                    }
                },
            )
        };
        div()
            // Web `.ctx .swatches`: margin -2px 0 6px, padding 4px 10px 10px, bottom line; rows here add 2px on top.
            .child(
                div()
                    .mt(px(-2.))
                    .mb(px(4.))
                    .pb(px(6.))
                    .border_b_1()
                    .border_color(self.palette.line)
                    .child(self.robot_swatches(id, cx)),
            )
            .child(action(
                "Close",
                IconName::Close,
                "Stops it here; the history stays",
                Some("alt W"),
                enabled,
                Self::close_session,
            ))
            .child(action(
                "Rename",
                IconName::Pencil,
                "Also renames it in the terminal",
                None,
                enabled,
                Self::rename_session,
            ))
            .child(wire(
                "Regenerate title",
                IconName::Sparkles,
                "Names it from the whole conversation",
                None,
                enabled,
                ClientMessage::Retitle { id: id.clone() },
            ))
            .child(action(
                if pinned { "Unpin" } else { "Pin" },
                IconName::Pin,
                if pinned {
                    "Back to its place among the tabs"
                } else {
                    "Keeps it first on the dock"
                },
                pinned.then_some("✓"),
                self.stress.is_none(),
                |app, id, _, cx| {
                    if app.panel_ui.pinned.contains(&id) {
                        app.panel_ui.pinned.retain(|key| key != &id);
                    } else {
                        app.panel_ui.pinned.push(id);
                    }
                    app.save_native_preferences();
                    cx.notify();
                },
            ))
            .child(fallback(
                "Open as widget",
                IconName::PanelRight,
                if self.is_selected(id) {
                    "Shows up once you switch sessions"
                } else {
                    "Chat with it from any session"
                },
            ))
            .child(wire(
                "Reload",
                IconName::RefreshCw,
                if busy {
                    "Available once it finishes"
                } else {
                    "Picks up new instructions and settings"
                },
                None,
                enabled && !busy,
                ClientMessage::Reload {
                    session_id: id.clone(),
                    style: self.panel_ui.preferences.reply_style(),
                },
            ))
            .when(session.caps.handoff, |menu| {
                menu.child(wire(
                    "Hand off now",
                    IconName::ArrowUpDown,
                    if handing {
                        "A handoff is running"
                    } else if working {
                        "Available once it finishes"
                    } else {
                        "Writes a handoff, then compacts"
                    },
                    None,
                    enabled && !working && !handing,
                    ClientMessage::Handoff {
                        session_id: id.clone(),
                    },
                ))
            })
            .child(action(
                "Take to a new session…",
                IconName::ArrowUpDown,
                "Pick a folder and focus for its handoff",
                None,
                enabled,
                Self::take_to_session,
            ))
            .when(session.caps.remote, |menu| {
                let remote_on = session.remote.is_some();
                let detail = match session.remote.as_ref().map(|remote| &remote.state) {
                    Some(RemoteStateState::Connecting) => "Connecting… click to turn off",
                    Some(_) => "On. Click to turn off",
                    None => "Continue it from your phone",
                };
                menu.child(wire(
                    "Remote Control",
                    IconName::Smartphone,
                    detail,
                    remote_on.then_some("✓"),
                    enabled,
                    ClientMessage::RemoteControl {
                        session_id: id.clone(),
                        on: !remote_on,
                    },
                ))
            })
            .children(session.parent.as_ref().map(|parent| {
                let parent_id = parent.id.clone();
                self.chrome_menu_row(
                    format!("Branched from {}", parent.name),
                    IconName::GitBranch,
                    None,
                    None,
                    enabled,
                    cx,
                    move |app, window, cx| app.open_session(parent_id.clone(), window, cx),
                )
            }))
            .children(session.group.as_ref().map(|group| {
                div()
                    .child(action(
                        "Read shared summary",
                        IconName::ArrowUpDown,
                        "Decisions shared by its sessions",
                        None,
                        enabled,
                        Self::read_shared_summary,
                    ))
                    .when(
                        self.store
                            .groups
                            .iter()
                            .any(|state| state.id == group.id && state.cleanup_notice),
                        |rows| {
                            rows.child(wire(
                                "Keep group",
                                IconName::Pin,
                                "Keeps the shared summary",
                                None,
                                enabled,
                                ClientMessage::GroupKeep {
                                    group_id: group.id.clone(),
                                },
                            ))
                        },
                    )
                    .child(confirm(
                        "Delete group",
                        IconName::Trash,
                        "Removes the group and its shared summary",
                        ClientMessage::GroupDelete {
                            group_id: group.id.clone(),
                        },
                    ))
            }))
            .children(session.branches.iter().flatten().map(|branch| {
                let branch_id = branch.id.clone();
                self.chrome_menu_row(
                    branch.name.clone(),
                    IconName::GitBranch,
                    None,
                    None,
                    enabled,
                    cx,
                    move |app, window, cx| app.open_session(branch_id.clone(), window, cx),
                )
            }))
            .child(confirm(
                "Archive",
                IconName::Archive,
                "Closes it and hides it from the list",
                ClientMessage::Archive {
                    id: id.clone(),
                    archived: true,
                },
            ))
            .child(self.menu_separator().my(px(6.)))
            .child(confirm(
                "Delete",
                IconName::Trash,
                "Removes the transcript for good",
                ClientMessage::Delete {
                    id: id.clone(),
                    worktree: None,
                },
            ))
            .when(session.worktree.is_some(), |menu| {
                menu.child(confirm(
                    "Delete with its worktree",
                    IconName::Trash,
                    "Also removes the worktree folder",
                    ClientMessage::Delete {
                        id: id.clone(),
                        worktree: Some(crate::protocol::LiteralBool),
                    },
                ))
            })
            .into_any_element()
    }

    // The web `.pal.quit-dialog`: centred, 140ms fade and 160ms rise from 4px above.
    fn take_to_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.roster.iter().find(|session| session.id == id) else { return };
        let folder = cx.new(|cx| InputState::new(window, cx).default_value(session.cwd.clone()));
        let focus = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 8));
        cx.observe(&folder, |_, _, cx| cx.notify()).detach();
        cx.observe(&focus, |_, _, cx| cx.notify()).detach();
        let desktop = cx.weak_entity();
        let initial = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial.replace(false) {
                focus.focus_handle(cx).focus(window, cx);
            }
            let path = folder.read(cx).value().trim().to_owned();
            let instruction = focus.read(cx).text().to_string().trim().to_owned();
            let valid = !path.is_empty() && path.encode_utf16().count() <= 4_096
                && !instruction.is_empty() && instruction.encode_utf16().count() <= 16_000;
            let id = id.clone();
            let desktop = desktop.clone();
            dialog.title("Take to a new session").width(px(520.).min(window.viewport_size().width - px(32.)))
                .child(div().flex().flex_col().gap(px(8.))
                    .child("Destination folder")
                    .child(Input::new(&folder).aria_label("Destination folder"))
                    .child("Focus for the new session")
                    .child(Textarea::new(&focus).aria_label("Focus for the new session")))
                .footer(div().flex().justify_end().gap(px(8.))
                    .child(Button::new("handoff-cancel").cursor_pointer().ghost().label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("handoff-open").cursor_pointer().primary().label("Write handoff and open session")
                        .disabled(!valid)
                        .on_click(move |_, window, cx| {
                            let sent = desktop.update(cx, |app, cx| {
                                let sent = app.request(ClientMessage::RequestSession {
                                    session_id: id.clone(), folder: path.clone(), instruction: instruction.clone(),
                                });
                                if sent {
                                    app.select(id.clone(), window, cx);
                                }
                                cx.notify();
                                sent
                            }).unwrap_or(false);
                            if sent {
                                window.close_dialog(cx);
                            }
                        })))
        });
    }

    fn read_shared_summary(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.request(ClientMessage::GroupRead { session_id: id.clone() }) {
            return;
        }
        let desktop = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let body = desktop.upgrade().map(|desktop| {
                let app = desktop.read(cx);
                let group = app.store.roster.iter().find(|session| session.id == id)
                    .and_then(|session| session.group.as_ref())
                    .and_then(|link| app.store.groups.iter().find(|group| group.id == link.id));
                match app.store.group_summaries.get(&id) {
                    None => "Loading shared summary…".to_owned(),
                    Some(text) if text.trim().is_empty() => "The shared summary is empty.".to_owned(),
                    Some(text) => text.lines().map(|line| {
                        let member = line.strip_prefix('[').and_then(|line| line.split_once("] "));
                        if let (Some(group), Some((id, note))) = (group, member) {
                            let name = std::iter::once(&group.main).chain(&group.children)
                                .find(|member| member.id == id || member.saved_id.as_deref() == Some(id))
                                .map_or("Former session", |member| member.name.as_str());
                            format!("{name}: {note}")
                        } else {
                            line.to_owned()
                        }
                    }).collect::<Vec<_>>().join("\n"),
                }
            }).unwrap_or_default();
            dialog.title("Shared group summary").width(px(760.).min(window.viewport_size().width - px(32.)))
                .child(div().id("dock-group-summary").role(Role::Document).aria_label("Shared group summary")
                    .max_h((window.viewport_size().height - px(160.)).max(px(100.)))
                    .overflow_y_scroll().whitespace_normal().child(body))
        });
    }

    pub(crate) fn confirm_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.begin_dialog_scrim(0.10, cx);
        let height = std::rc::Rc::new(Cell::new(px(139.)));
        let first = Cell::new(true);
        let p = self.palette;
        // Quitting drops an owned server (SIGTERM to its group); an attached one keeps running.
        let owned = match self.store.connection {
            _ if self.panel_ui.quit_owned_fixture => Some(true),
            crate::state::ConnectionState::Connected { owned, .. } => Some(owned),
            _ => None,
        };
        self.panel_ui.quit_work = None;
        let checking = owned.is_some() && self.request(ClientMessage::QuitCheck);
        let app = cx.entity().downgrade();
        let cancel_focus = cx.focus_handle();
        let quit_focus = cx.focus_handle();
        window.open_dialog(cx, move |dialog, window, cx| {
            use gpui::InteractiveElement as _;
            if first.replace(false) {
                let opened = opened.clone();
                window.on_next_frame(move |window, _| {
                    opened.set(Some(std::time::Instant::now()));
                    window.refresh();
                });
            }
            let elapsed = opened.get().map_or(0., |start| start.elapsed().as_secs_f32() * 1000.);
            let reduced = cx.reduce_motion();
            if !reduced && elapsed < 160. {
                window.on_next_frame(|window, _| window.refresh());
            }
            let opacity = if reduced { 1. } else { super::css_ease((elapsed / 140.).min(1.)) };
            let shift = if reduced { 0. } else { 4. * (1. - super::css_out((elapsed / 160.).min(1.))) };
            let measured = height.clone();
            let top = (window.viewport_size().height - height.get()) / 2. - px(shift);
            let work = app
                .upgrade()
                .and_then(|app| app.read(cx).panel_ui.quit_work.clone());
            let hint = match owned {
                Some(true) => "This shuts down tarcsweb on this computer, not only this window. Saved sessions and settings are kept for the next time you open it.",
                Some(false) => "Closes this desktop window. tarcsweb was already running when this app opened, so it keeps running with its sessions.",
                None => "Closes this desktop window. If this app started tarcsweb, quitting also shuts it down.",
            };
            let count = |n: f64, one: &str| match n as u64 {
                0 => String::new(),
                1 => format!("1 {one}"),
                n => format!("{n} {one}s"),
            };
            let session_rows = work.iter().flat_map(|work| &work.sessions).map(|session| {
                let line = [
                    if session.turn { "reply in progress".to_owned() } else { String::new() },
                    count(session.agents, "agent"),
                    count(session.codex, "Codex agent"),
                    count(session.procs, "background command"),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                (session.name.clone(), line)
            });
            let run_rows = work.iter().flat_map(|work| &work.runs).map(|run| {
                (run.label.clone(), format!("Project command · {}", basename(&run.folder)))
            });
            // Detached project commands outlive the server's SIGTERM, so an owned quit stops only sessions.
            let (stops, keeps): (Vec<_>, Vec<_>) = if owned == Some(true) {
                (session_rows.collect(), run_rows.collect())
            } else {
                (Vec::new(), session_rows.chain(run_rows).collect())
            };
            let note = |text: &'static str| div().text_size(px(14.)).line_height(px(21.)).text_color(p.ink).child(text);
            let list = |label: &'static str, rows: Vec<(String, String)>| {
                div().flex().flex_col().gap(px(8.)).child(note(label)).child(
                    div()
                        .id(label)
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .p(px(6.))
                        .rounded(px(10.))
                        .bg(p.soft)
                        .children(rows.into_iter().map(|(name, line)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .min_w_0()
                                .px(px(8.))
                                .py(px(5.))
                                .child(div().truncate().text_size(px(14.)).line_height(px(21.)).font_weight(gpui::FontWeight::MEDIUM).child(name))
                                .child(div().truncate().text_size(px(13.)).line_height(px(19.5)).text_color(p.muted).child(line))
                        })),
                )
            };
            let idle = work.is_some() && stops.is_empty() && keeps.is_empty();
            let can_quit = owned != Some(true) || work.is_some() || !checking;
            // The dialog maps Enter to Confirm before the focused button sees it, so act for that button here.
            let (on_cancel, on_quit) = (cancel_focus.clone(), quit_focus.clone());
            dialog
                .on_ok(move |_, window, _| {
                    if on_quit.is_focused(window) && can_quit {
                        window.remove_window();
                    }
                    on_cancel.is_focused(window)
                })
                .entrance(gpui_component::dialog::DialogEntrance::None)
                .close_button(false)
                .margin_top(top.max(px(24.)))
                .width(px(460.).min(window.viewport_size().width - px(32.)))
                .bg(gpui::black().opacity(0.))
                .border_color(p.line.opacity(opacity))
                .p(px(0.))
                .rounded(px(14.))
                .child(
                    div()
                        .relative()
                        .opacity(opacity)
                        .bg(p.surface)
                        .rounded(px(14.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .pt(px(20.))
                        .px(px(22.))
                        .pb(px(18.))
                        .text_color(p.ink)
                        .child(
                            div()
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Quit tarcsweb?"),
                        )
                        .child(
                            div()
                                .mt(px(-8.))
                                .text_size(px(13.))
                                .line_height(px(18.85))
                                .text_color(p.muted)
                                .child(hint),
                        )
                        .when(checking && work.is_none(), |body| body.child(note("Checking what is running…")))
                        .when(owned.is_some() && !checking, |body| {
                            body.child(note("Not connected, so running work could not be checked."))
                        })
                        .when(idle, |body| body.child(note("Nothing is running right now.")))
                        .when(!stops.is_empty(), |body| body.child(list("This stops:", stops)))
                        .when(!keeps.is_empty(), |body| body.child(list("Keeps running:", keeps)))
                        .child(
                            div()
                                .mt(px(4.))
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                // Real buttons, so Tab reaches them, the focus ring shows and Enter or Space acts.
                                .child(
                                    Button::new("quit-cancel").cursor_pointer()
                                        .track_focus(&cancel_focus)
                                        .ghost()
                                        .label("Cancel")
                                        .h(px(34.))
                                        .px(px(12.))
                                        .rounded(px(6.))
                                        .text_size(px(14.))
                                        .text_color(p.muted)
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("quit-confirm").cursor_pointer()
                                        .track_focus(&quit_focus)
                                        .label("Quit tarcsweb")
                                        .h(px(34.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .bg(p.fill)
                                        .border_color(p.fill)
                                        .text_color(p.on_fill)
                                        .text_size(px(14.))
                                        .disabled(!can_quit)
                                        .on_click(|_, window, _| window.remove_window()),
                                ),
                        )
                        .child(
                            gpui::canvas(
                                move |bounds, window, _| {
                                    let next = bounds.size.height + px(2.);
                                    if measured.replace(next) != next {
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
        });
    }

    pub(crate) fn rename_session(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let name = self
            .store
            .roster
            .iter()
            .find(|session| session.id == id)
            .map(|session| session.name.as_str())
            .or_else(|| {
                self.store
                    .past
                    .iter()
                    .find(|session| session.id == id)
                    .map(|session| session.name.as_str())
            });
        let Some(name) = name else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_owned()));
        let initial_focus = Cell::new(true);
        let desktop = cx.weak_entity();
        let p = self.palette;
        // Returns whether the rename was sent, so the dialog closes only then.
        let save = std::rc::Rc::new({
            let input = input.clone();
            move |cx: &mut App| {
                let title = input
                    .read(cx)
                    .value()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(80)
                    .collect::<String>();
                !title.is_empty()
                    && desktop
                        .update(cx, |app, cx| {
                            let sent = app.stress.is_none()
                                && app.request(ClientMessage::Rename { id: id.clone(), title });
                            cx.notify();
                            sent
                        })
                        .unwrap_or(false)
            }
        });
        let cancel_focus = cx.focus_handle();
        // Centred like the web's `.pal` frame, with the app's fill button instead of the stock alert.
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let on_ok = save.clone();
            let on_save = save.clone();
            dialog
                .centered()
                .close_button(false)
                .width(px(420.).min(window.viewport_size().width - px(32.)))
                .title(div().text_size(px(16.)).font_weight(gpui::FontWeight::SEMIBOLD).child("Rename session"))
                .child(Input::new(&input).aria_label("Session name"))
                .on_ok({
                    let cancel = cancel_focus.clone();
                    move |_, window, cx| cancel.is_focused(window) || on_ok(cx)
                })
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            Button::new("rename-cancel").cursor_pointer()
                                .track_focus(&cancel_focus)
                                .ghost()
                                .label("Cancel")
                                .h(px(34.))
                                .text_color(p.muted)
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("rename-save").cursor_pointer()
                                .label("Save")
                                .h(px(34.))
                                .px(px(14.))
                                .rounded(px(8.))
                                .bg(p.fill)
                                .border_color(p.fill)
                                .text_color(p.on_fill)
                                .on_click(move |_, window, cx| {
                                    if on_save(cx) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }

    pub(crate) fn close_session(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let busy = self
            .store
            .roster
            .iter()
            .find(|session| session.id == id)
            .is_some_and(|session| {
                matches!(session.state, DockState::Working | DockState::Waiting)
                    || session.background
            });
        let message = ClientMessage::Close {
            session_id: id.clone(),
        };
        if busy {
            self.confirm_session_change(
                "Stop and close session?",
                "Its turn and agents will stop. The history stays.",
                message,
                window,
                cx,
            );
        } else {
            if self.request(message) {
                self.dock_motion.last_closed = Some(id);
            }
            cx.notify();
        }
    }

    pub(crate) fn confirm_session_change(
        &self,
        title: &'static str,
        description: &'static str,
        message: ClientMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desktop = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let desktop = desktop.clone();
            let message = message.clone();
            dialog
                .title(title)
                .description(description)
                .confirm()
                .on_ok(move |_, _, cx: &mut App| {
                    desktop
                        .update(cx, |app, cx| {
                            let sent = app.stress.is_none() && app.request(message.clone());
                            cx.notify();
                            sent
                        })
                        .unwrap_or(false)
                })
        });
    }
}
