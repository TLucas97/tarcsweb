use super::{ChromeMenu, basename, chrome_icon};
use crate::{
    i18n::{tr, trf},
    protocol::{ClientMessage, DockState, HandoffPhase, PastSession, Provider, RemoteStateState, SessionKind, SessionSummary, WorkRoot},
    shell::Desktop,
    theme::dialog::KitDisabled as _,
};
use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, point, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, Input, InputEvent, InputState},
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RenameSpot {
    Tab,
    Title,
    // A Rail tile or a large-sidebar row.
    Row,
}

/// The one inline name editor, on a dock tab, a sidebar row or the header title, as the web `RenameInput`.
pub(crate) struct InlineRename {
    pub(crate) id: String,
    pub(crate) spot: RenameSpot,
    original: String,
    pub(crate) input: Entity<InputState>,
    _events: Subscription,
}

/// The field sized to its text (web `field-sizing:content`); Esc cancels and a click outside blurs it, which saves.
#[derive(IntoElement)]
pub(crate) struct RenameField {
    pub(crate) input: Entity<InputState>,
    pub(crate) font_size: Pixels,
    pub(crate) bold: bool,
    pub(crate) min: Pixels,
    pub(crate) max: Pixels,
    pub(crate) pad: Pixels,
    pub(crate) fill: Option<gpui::Hsla>,
    pub(crate) radius: Pixels,
    pub(crate) shadow: Vec<gpui::BoxShadow>,
    pub(crate) height: Option<Pixels>,
    // Takes the row's width instead of its text's, as the web `.dp-nm` (`flex:1`).
    pub(crate) grow: bool,
    pub(crate) desktop: WeakEntity<Desktop>,
}

pub(crate) fn rename_ring(color: gpui::Hsla, spread: f32) -> gpui::BoxShadow {
    gpui::BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(spread), inset: false }
}

impl RenderOnce for RenameField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { input, font_size, bold, min, max, pad, fill, radius, shadow, height, grow, desktop } = self;
        let chars = input.read(cx).value();
        let font = if bold { window.text_style().font().bold() } else { window.text_style().font() };
        let text_width = window.text_system().shape_line(chars.clone(), font_size, &[gpui::TextRun {
            len: chars.len(), font, color: window.text_style().color,
            background_color: None, underline: None, strikethrough: None,
        }], None).width;
        let cancel = input.clone();
        let outside_input = input.clone();
        div()
            .id("inline-rename")
            .when(grow, |field| field.flex_1().min_w_0())
            .when(!grow, |field| field.flex_none().w((text_width + pad * 2. + px(4.)).max(min).min(max)))
            .flex()
            .items_center()
            .when_some(height, |field, height| field.h(height))
            .when_some(fill, |field, fill| field.bg(fill))
            .rounded(radius)
            .shadow(shadow)
            .capture_action(move |_: &Escape, window, cx| {
                // Keeps Esc from stopping a turn or closing a panel, as the web field does.
                cx.stop_propagation();
                let _ = desktop.update(cx, |app, cx| app.finish_inline_rename(&cancel, false, true, window, cx));
            })
            .on_mouse_down_out(move |_, window, cx| {
                if outside_input.focus_handle(cx).is_focused(window) {
                    window.blur(cx);
                }
            })
            .child(Input::new(&input)
                .aria_label(tr("Session name"))
                .xsmall()
                .appearance(false)
                .w_full()
                .px(pad)
                .text_size(font_size)
                .line_height(font_size + px(4.))
                .when(bold, |field| field.font_weight(gpui::FontWeight::BOLD)))
    }
}

#[derive(IntoElement)]
struct SessionTitle {
    id: String,
    name: String,
    width: Pixels,
    font_size: Pixels,
    editable: bool,
    commander: bool,
    editing: Option<Entity<InputState>>,
    focus: FocusHandle,
    palette: crate::theme::Palette,
    desktop: WeakEntity<Desktop>,
}

#[derive(IntoElement)]
struct RemoteActivity {
    body: AnyElement,
    animate: bool,
}

impl RenderOnce for RemoteActivity {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::AnimationExt as _;
        let body = div().flex_none().child(self.body);
        if self.animate && !cx.reduce_motion() && window.is_visible() {
            body.with_animation("remote-activity",
                gpui::Animation::new(std::time::Duration::from_millis(1800)).repeat().with_max_fps(30.),
                |body, progress| {
                    let pulse = 1. - (2. * progress - 1.).abs();
                    body.opacity(0.3 + 0.7 * super::css_ease(pulse))
                },
            ).into_any_element()
        } else {
            body.into_any_element()
        }
    }
}

impl RenderOnce for SessionTitle {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { id, name, width, font_size, editable, commander, editing, focus, palette, desktop } = self;
        if let Some(input) = editing {
            // Web `.ttl-nm`: soft fill, radius 6, 6px sides pulled out by -6px, 80px to min(560px, 36vw).
            let max = px(560.).min(window.viewport_size().width * 0.36).min(width).max(px(80.));
            return div().mx(px(-6.)).child(RenameField {
                input, font_size, bold: true, min: px(80.), max, pad: px(6.), fill: Some(palette.soft),
                radius: px(6.), shadow: Vec::new(), height: None, grow: false, desktop,
            }).into_any_element();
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
            .accessibility_label(tr("Rename session"))
            .on_click(move |_, window, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    app.start_inline_rename(id.clone(), RenameSpot::Title, window, cx);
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
                    .child(tr(label)),
            )
            .child(
                div().pl(px(23.)).text_size(px(13.)).line_height(px(17.))
                    .text_color(palette.muted).child(tr(description)),
            )
    })
}

impl Desktop {
    fn select_view_root(&mut self, session: &str, path: Option<&str>, cx: &mut Context<Self>) {
        if self.store.view_root(session) == path {
            return;
        }
        if let Some(path) = path {
            let known = self.store.roster.iter().find(|s| s.id == session)
                .and_then(|s| s.work_roots.as_ref())
                .is_some_and(|roots| roots.iter().any(|root| root.path == path));
            if !known {
                return;
            }
            self.store.view_roots.insert(session.into(), path.into());
        } else {
            self.store.view_roots.remove(session);
        }
        self.github_root_changed(session, cx);
        cx.notify();
    }

    fn work_root_chip(
        &self, session: &SessionSummary, roots: &[WorkRoot], selected: Option<&WorkRoot>,
        viewport: Pixels, cx: &Context<Self>,
    ) -> AnyElement {
        let root_label = |root: &WorkRoot| {
            format!("{} · {}", basename(&root.path), root.branch.as_deref().unwrap_or(tr("Detached HEAD")))
        };
        let root = selected.unwrap_or(&roots[0]);
        let original = session.branch.as_ref().map_or_else(|| basename(&session.cwd).to_owned(),
            |branch| format!("{} · {branch}", basename(&session.cwd)));
        let title = tr("Choose panel folder");
        let label = selected.map_or_else(|| root_label(root), |_| basename(&session.cwd).to_owned());
        let chip = Button::new("work-root").ghost().xsmall().cursor_pointer()
            .h(px(22.)).px(px(8.)).rounded(px(6.))
            .max_w((viewport * 0.30).min(px(300.))).min_w_0()
            .bg(self.palette.soft)
            .text_color(if selected.is_some() { self.palette.ink } else { self.palette.muted })
            .text_size(self.text_scale.size(crate::theme::TypeRole::Meta))
            .child(div().flex().min_w_0().items_center().gap(px(5.)).font_family(crate::theme::CODE_FONT)
                .child("↳")
                .child(div().min_w_0().truncate().child(label))
                .child(chrome_icon(IconName::ChevronDown).size(px(10.))))
            .tooltip(title).accessibility_label(title);
        let id = session.id.clone();
        let active = selected.map(|root| root.path.clone());
        let destination = root.path.clone();
        let can_continue = root.can_continue.is_some() && self.can_write();
        let items: Vec<_> = std::iter::once((None, original))
            .chain(roots.iter().map(|root| (Some(root.path.clone()), root_label(root)))).collect();
        let desktop = cx.weak_entity();
        chip.dropdown_menu(move |mut menu, _, _| {
            for (path, label) in &items {
                let desktop = desktop.clone();
                let id = id.clone();
                let picked = path == &active;
                let path = path.clone();
                menu = menu.item(PopupMenuItem::new(label.clone()).checked(picked).on_click(move |_, _, cx| {
                    let _ = desktop.update(cx, |app, cx| app.select_view_root(&id, path.as_deref(), cx));
                }));
            }
            let desktop = desktop.clone();
            let session_id = id.clone();
            let view_root = destination.clone();
            menu.separator().item(PopupMenuItem::new(tr("Continue in worktree")).disabled(!can_continue).on_click(move |_, _, cx| {
                let _ = desktop.update(cx, |app, _| {
                    app.request(ClientMessage::ContinueInWorktree { session_id: session_id.clone(), view_root: view_root.clone() });
                });
            }))
        }).into_any_element()
    }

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
                .item(recent_menu_item("Widgets in web", "Open the web client", widget, palette)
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

    pub(crate) fn render_title_row(&self, max_width: Pixels, viewport: Pixels, cx: &Context<Self>) -> impl IntoElement {
        use gpui::{InteractiveElement as _, Role};
        div()
            .id("conversation-title")
            .role(Role::Group)
            .aria_label(tr("Current session"))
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
                let roots = session.work_roots.as_deref().unwrap_or_default();
                let active = self.store.view_root(&id);
                let selected = roots.iter().find(|root| Some(root.path.as_str()) == active);
                let branch = selected.map(|root| root.branch.as_deref().unwrap_or(tr("Detached HEAD")))
                    .or(session.branch.as_deref());
                let editing = self.dock_motion.rename.as_ref()
                    .filter(|rename| rename.id == id && rename.spot == RenameSpot::Title)
                    .map(|rename| rename.input.clone());
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .min_w_0()
                    .children((viewport >= px(720.) || editing.is_some()).then(|| SessionTitle {
                        id: id.clone(),
                        name: session.name.clone(),
                        width: max_width,
                        font_size: px(12.),
                        editable: self.can_write(),
                        commander: session.kind == Some(SessionKind::Commander),
                        editing,
                        focus: self.rename_title_focus.clone(),
                        palette: self.palette,
                        desktop: cx.weak_entity(),
                    }))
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
                            .accessibility_label(tr("Session tools"))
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
                    .children(branch.filter(|_| viewport >= px(400.)).map(|branch| {
                        let repo = basename(selected.map_or_else(|| super::folder_path(session), |root| root.path.as_str()));
                        let tooltip = format!("{repo} · {branch}");
                        div()
                            .id("repository-branch")
                            .flex().items_center().gap(px(5.))
                            .max_w(if selected.is_some() { (viewport * 0.39).min(px(360.)) } else { (viewport * 0.22).min(px(320.)) }).min_w_0()
                            .px(px(8.)).py(px(2.)).rounded(px(6.))
                            .bg(self.palette.soft)
                            .text_size(self.text_scale.size(crate::theme::TypeRole::Meta))
                            .text_color(self.palette.muted)
                            .font_family(crate::theme::CODE_FONT)
                            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx))
                            .child(div().min_w_0().truncate().child(repo.to_owned()))
                            .child(div().flex_none().text_color(self.palette.faint)
                                .child(chrome_icon(IconName::GitBranch).size(px(12.))))
                            .child(div().min_w_0().truncate().child(branch.to_owned()))
                    }))
                    .children((!roots.is_empty()).then(|| self.work_root_chip(session, roots, selected, viewport, cx)))
                    .children(session.remote.as_ref().map(|remote| {
                        let p = self.palette;
                        let (label, color, bg) = match remote.state {
                            RemoteStateState::On => (
                                "Remote",
                                p.accent_text,
                                p.appearance.color("--coral-wash").unwrap_or(p.soft),
                            ),
                            RemoteStateState::Error => (
                                "Remote failed",
                                p.red,
                                p.appearance.color("--redT").unwrap_or(p.soft),
                            ),
                            _ => ("Connecting…", p.muted, p.soft),
                        };
                        let label = tr(label);
                        let bounds = self.dock_motion.remote_bounds.clone();
                        let opening = !matches!(remote.state, RemoteStateState::On | RemoteStateState::Error);
                        div().id("remote-control-trigger").relative().flex_none()
                        .aria_expanded(self.dock_motion.menu_open(&ChromeMenu::Remote))
                        .child(Button::new("remote-control").cursor_pointer()
                            .when_some(self.dock_motion.chrome_trigger(&ChromeMenu::Remote), |button, focus| button.track_focus(focus))
                            .ghost()
                            .xsmall()
                            .h(px(22.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .bg(bg)
                            .text_color(color)
                            .text_size(px(12.))
                            .child(RemoteActivity {
                                body: chrome_icon(IconName::Smartphone).size(px(12.)).into_any_element(),
                                animate: opening && !self.lite_mode(),
                            })
                            .child(label)
                            .tooltip(tr("Remote Control"))
                            .accessibility_label(format!("{}, {label}", tr("Remote Control")))
                            .on_click(cx.listener(|app, event: &gpui::ClickEvent, window, cx| {
                                app.toggle_chrome_menu(ChromeMenu::Remote, event.position(), window, cx);
                            })))
                        .child(gpui::canvas(move |measured, _, _| bounds.set(Some(measured)),
                            |_, _, _, _| {}).absolute().inset_0())
                    }))
                    // Web App.tsx: LinkChip follows the branch chip and RemoteChip.
                    .children(self.render_link_chip(cx))
            }))
    }

    pub(super) fn render_remote_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let session = self.store.selected()?;
        let remote = session.remote.as_ref()?;
        let session_id = &session.id;
        let p = self.palette;
        let failed = remote.state == RemoteStateState::Error;
        let connecting = !failed && remote.state != RemoteStateState::On;
        let (heading, dot) = if failed {
            ("Remote Control stopped", p.red)
        } else if connecting {
            ("Connecting to claude.ai…", p.appearance.color("--decor").unwrap_or(p.muted))
        } else {
            ("Remote Control is on", p.appearance.color("--green").unwrap_or(p.accent))
        };
        let action = |label, on| {
            let session_id = session_id.clone();
            Button::new(label).cursor_pointer().ghost().small().h(px(28.)).rounded(px(7.))
                .label(tr(label)).disabled(!self.can_write())
                .on_click(cx.listener(move |app, _, window, cx| {
                    if app.can_write() && app.request(ClientMessage::RemoteControl { session_id: session_id.clone(), on }) && !on {
                        app.close_chrome_menu(window, cx);
                    }
                }))
        };
        Some(div().flex().flex_col().gap(px(8.))
            .child(div().id("remote-status").role(Role::Status).flex().items_center().gap(px(8.))
                .child(RemoteActivity {
                    body: div().size(px(7.)).rounded_full().bg(dot).into_any_element(),
                    animate: connecting && !self.lite_mode(),
                })
                .child(div().font_weight(gpui::FontWeight::BOLD).child(tr(heading))))
            .children(failed.then(|| {
                div().text_size(px(13.)).whitespace_normal().text_color(p.red)
                    .child(remote.error.clone().unwrap_or_else(|| tr("The connection to claude.ai failed.").to_owned()))
            }))
            .children(remote.url.as_ref().map(|url| {
                let copy = url.clone();
                let tooltip = url.clone();
                div().flex().items_center().gap(px(4.)).h(px(32.)).pl(px(10.)).pr(px(4.))
                    .rounded(px(8.)).bg(p.soft)
                    .child(div().id("remote-address").flex_1().min_w_0().truncate()
                        .font_family(crate::theme::CODE_FONT).text_size(px(12.))
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx))
                        .child(url.trim_start_matches("https://").to_owned()))
                    .child(Button::new("copy-remote-address").cursor_pointer().ghost().small().size(px(26.))
                        .icon(IconName::Copy).tooltip(tr("Copy link")).accessibility_label(tr("Copy link"))
                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))))
            }))
            .child(div().flex().justify_end().gap(px(6.))
                .child(action(if failed { "Dismiss" } else { "Turn off" }, false))
                .children(failed.then(|| action("Try again", true).bg(p.fill).text_color(p.on_fill)))
                .children(remote.url.as_ref().filter(|_| !failed).map(|url| {
                    let url = url.clone();
                    Button::new("open-remote").cursor_pointer().ghost().small().h(px(28.)).rounded(px(7.))
                        .bg(p.fill).text_color(p.on_fill).label(tr("Open"))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            cx.open_url(&url);
                            app.close_chrome_menu(window, cx);
                        }))
                })))
            .into_any_element())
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
        // Web SessionMenu `useArm`: the first click turns the row red and asks again; the second acts. `guard` false acts at once.
        let red_tint = self.palette.appearance.color("--redT").unwrap_or(self.palette.red.opacity(0.12));
        let red_text = self.palette.appearance.color("--coralD").unwrap_or(self.palette.red);
        let armed = |key: &str, guard: bool, (label, armed_label): (&'static str, &'static str), icon, side,
                     (detail, armed_detail): (&'static str, &'static str), message: ClientMessage| {
            let key = format!("{key}:{id}");
            let on = self.dock_motion.menu_armed.as_deref() == Some(key.as_str());
            self.chrome_menu_item(
                label.into(),
                tr(if on { armed_label } else { label }).into(),
                icon,
                Some(if on { armed_detail } else { detail }),
                side,
                enabled,
                on.then_some((red_tint, red_text)),
                cx,
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                if guard && app.dock_motion.menu_armed.as_deref() != Some(key.as_str()) {
                    app.arm_menu_row(key.clone(), cx);
                    return;
                }
                app.dock_motion.menu_armed = None;
                app.close_chrome_menu(window, cx);
                if app.stress.is_none() && app.request(message.clone())
                    && let ClientMessage::Close { session_id } = &message
                {
                    app.dock_motion.last_closed = Some(session_id.clone());
                }
                cx.notify();
            }))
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
            .child(armed(
                "close",
                busy,
                ("Close", "Stop and close?"),
                IconName::Close,
                Some("alt W"),
                ("Stops it here; the history stays", "Click again. Its turn and agents stop"),
                ClientMessage::Close { session_id: id.clone() },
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
                "Widgets in web",
                IconName::PanelRight,
                "Open the web client",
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
            .child(self.chrome_menu_row("Link with someone", IconName::ExternalLink, None, None, enabled, cx, {
                let id = id.clone();
                move |app, window, cx| app.open_link(id.clone(), window, cx)
            }))
            .when(!self.store.links.contains_key(id), |menu| menu.children(
                self.store.roster.iter().filter(|source| source.id != *id).filter_map(|source| {
                    let Some(crate::protocol::LinkState::Case3 { peer, .. }) = self.store.links.get(&source.id) else {
                        return None;
                    };
                    let from = source.id.clone();
                    let session_id = id.clone();
                    Some(self.chrome_menu_item(
                        format!("link-move-{from}").into(), tr("Move link here").into(), IconName::ExternalLink,
                        None, Some(&peer.name), enabled, None, cx,
                    ).on_click(cx.listener(move |app, _, window, cx| {
                        app.close_chrome_menu(window, cx);
                        app.request(ClientMessage::LinkMove { session_id: session_id.clone(), from: from.clone() });
                    })))
                }),
            ))
            .children(session.parent.as_ref().map(|parent| {
                let parent_id = parent.id.clone();
                self.chrome_menu_text_row(
                    trf("Branched from {name}", &[("name", &parent.name)]),
                    IconName::GitBranch,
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
                    .child(armed(
                        "group",
                        true,
                        ("Delete group", "Delete the group?"),
                        IconName::Trash,
                        None,
                        ("Removes the group and its shared summary", "Click again. Its sessions keep running"),
                        ClientMessage::GroupDelete {
                            group_id: group.id.clone(),
                        },
                    ))
            }))
            .children(session.branches.iter().flatten().map(|branch| {
                let branch_id = branch.id.clone();
                self.chrome_menu_text_row(
                    branch.name.clone(),
                    IconName::GitBranch,
                    enabled,
                    cx,
                    move |app, window, cx| app.open_session(branch_id.clone(), window, cx),
                )
            }))
            .child(armed(
                "archive",
                busy,
                ("Archive", "Stop and archive?"),
                IconName::Archive,
                None,
                ("Closes it and hides it from the list", "Click again. Its turn and agents stop"),
                ClientMessage::Archive {
                    id: id.clone(),
                    archived: true,
                },
            ))
            .child(self.menu_separator().my(px(6.)))
            .child(armed(
                "delete",
                true,
                ("Delete", "Delete forever?"),
                IconName::Trash,
                None,
                (
                    if session.worktree.is_some() {
                        "Removes the transcript for good; its worktree stays"
                    } else {
                        "Removes the transcript for good"
                    },
                    "Click again. It also disappears from claude --resume",
                ),
                ClientMessage::Delete {
                    id: id.clone(),
                    worktree: None,
                },
            ))
            .when(session.worktree.is_some(), |menu| {
                menu.child(armed(
                    "wt",
                    true,
                    ("Delete with its worktree", "Delete it and its worktree?"),
                    IconName::Trash,
                    None,
                    ("Also removes the worktree folder; its git branch stays", "Click again. Kept if it has uncommitted changes"),
                    ClientMessage::Delete {
                        id: id.clone(),
                        worktree: Some(crate::protocol::LiteralBool),
                    },
                ))
            })
            .into_any_element()
    }

    // Like the web, this is the session palette's transfer mode (`panels/switcher.rs`), not a separate dialog.
    pub(crate) fn take_to_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_handoff_palette(id, window, cx);
    }

    fn read_shared_summary(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.request(ClientMessage::GroupRead { session_id: id.clone() }) {
            return;
        }
        let desktop = cx.weak_entity();
        let p = self.palette;
        window.open_dialog(cx, move |dialog, window, cx| {
            use crate::theme::dialog as kit;
            let body = desktop.upgrade().map(|desktop| {
                let app = desktop.read(cx);
                let group = app.store.roster.iter().find(|session| session.id == id)
                    .and_then(|session| session.group.as_ref())
                    .and_then(|link| app.store.groups.iter().find(|group| group.id == link.id));
                match app.store.group_summaries.get(&id) {
                    None => tr("Loading shared summary…").to_owned(),
                    Some(text) if text.trim().is_empty() => tr("The shared summary is empty.").to_owned(),
                    Some(text) => text.lines().map(|line| {
                        let member = line.strip_prefix('[').and_then(|line| line.split_once("] "));
                        if let (Some(group), Some((id, note))) = (group, member) {
                            let name = std::iter::once(&group.main).chain(&group.children)
                                .find(|member| member.id == id || member.saved_id.as_deref() == Some(id))
                                .map_or(tr("Former session"), |member| member.name.as_str());
                            format!("{name}: {note}")
                        } else {
                            line.to_owned()
                        }
                    }).collect::<Vec<_>>().join("\n"),
                }
            }).unwrap_or_default();
            kit::compact_frame(dialog, 760., p, window)
                .child(kit::titled_body(tr("Shared group summary"), p)
                    .child(div().id("dock-group-summary").role(Role::Document).aria_label(tr("Shared group summary"))
                        .max_h((window.viewport_size().height - px(160.)).max(px(100.)))
                        .overflow_y_scroll().whitespace_normal().child(body)))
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
            let count = |n: f64, one: &'static str, many: &'static str| match n as u64 {
                0 => String::new(),
                n => trf(if n == 1 { one } else { many }, &[("n", &n)]),
            };
            let session_rows = work.iter().flat_map(|work| &work.sessions).map(|session| {
                let line = [
                    if session.turn { tr("reply in progress").to_owned() } else { String::new() },
                    count(session.agents, "{n} agent", "{n} agents"),
                    count(session.codex, "{n} Codex agent", "{n} Codex agents"),
                    count(session.procs, "{n} background command", "{n} background commands"),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                (session.name.clone(), line)
            });
            let run_rows = work.iter().flat_map(|work| &work.runs).map(|run| {
                (run.label.clone(), trf("Project command · {folder}", &[("folder", &basename(&run.folder))]))
            });
            // Detached project commands outlive the server's SIGTERM, so an owned quit stops only sessions.
            let (stops, keeps): (Vec<_>, Vec<_>) = if owned == Some(true) {
                (session_rows.collect(), run_rows.collect())
            } else {
                (Vec::new(), session_rows.chain(run_rows).collect())
            };
            let note = |text: &'static str| div().text_size(px(14.)).line_height(px(21.)).text_color(p.ink).child(tr(text));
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
                                .child(tr("Quit tarcsweb?")),
                        )
                        .child(
                            div()
                                .mt(px(-8.))
                                .text_size(px(13.))
                                .line_height(px(18.85))
                                .text_color(p.muted)
                                .child(tr(hint)),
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
                                    crate::theme::dialog::secondary_button("quit-cancel", tr("Cancel"), p)
                                        .track_focus(&cancel_focus)
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    crate::theme::dialog::primary_button("quit-confirm", tr("Quit tarcsweb"), p, cx)
                                        .track_focus(&quit_focus)
                                        .kit_disabled(!can_quit)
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

    /// Renames in place like the web `setEditing`: on the dock tab in the top layout, else on its Rail or sidebar row.
    pub(crate) fn rename_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let spot = if self.dock_layout(window.viewport_size().width) == super::DockLayout::Top {
            RenameSpot::Tab
        } else {
            RenameSpot::Row
        };
        self.start_inline_rename(id, spot, window, cx);
    }

    pub(crate) fn start_inline_rename(&mut self, id: String, spot: RenameSpot, window: &mut Window, cx: &mut Context<Self>) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let Some(original) = self.store.roster.iter().find(|session| session.id == id).map(|session| session.name.clone()) else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(original.clone())
            .validate(|title, _| title.encode_utf16().count() <= 80));
        let events = cx.subscribe_in(&input, window, |_, input, event: &InputEvent, window, cx| {
            let enter = matches!(event, InputEvent::PressEnter { .. });
            if enter || matches!(event, InputEvent::Blur) {
                // Deferred: finishing drops this subscription.
                let (input, desktop) = (input.clone(), cx.weak_entity());
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| app.finish_inline_rename(&input, true, enter, window, cx));
                });
            } else if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.dock_motion.rename = Some(InlineRename { id, spot, original, input, _events: events });
        cx.notify();
    }

    /// Enter and blur save, Esc cancels; `refocus` returns focus to the tab or title it edited.
    pub(crate) fn finish_inline_rename(
        &mut self,
        input: &Entity<InputState>,
        save: bool,
        refocus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dock_motion.rename.as_ref().is_none_or(|rename| rename.input.entity_id() != input.entity_id()) {
            return;
        }
        let Some(rename) = self.dock_motion.rename.take() else { return };
        let title = input.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ")
            .chars().take(80).collect::<String>();
        if save && !title.is_empty() && title != rename.original && self.stress.is_none() {
            self.request(ClientMessage::Rename { id: rename.id.clone(), title });
        }
        if refocus {
            let focus = match rename.spot {
                RenameSpot::Title => Some(self.rename_title_focus.clone()),
                RenameSpot::Tab => self.dock_tab_focus.get(&rename.id).cloned(),
                RenameSpot::Row => None,
            };
            if let Some(focus) = focus {
                focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    // Web `useArm(3000)`: the armed row falls back after three seconds.
    fn arm_menu_row(&mut self, key: String, cx: &mut Context<Self>) {
        self.dock_motion.menu_armed = Some(key.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            let _ = this.update(cx, |app, cx| {
                if app.dock_motion.menu_armed.as_ref() == Some(&key) {
                    app.dock_motion.menu_armed = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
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

    pub(super) fn close_tab_direct(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.stress.is_some() || !self.store.connected() {
            return;
        }
        let busy = self.store.roster.iter().find(|session| session.id == id)
            .is_some_and(|session| matches!(session.state, DockState::Working | DockState::Waiting) || session.background);
        if busy && self.dock_motion.tab_close_armed.as_deref() != Some(id) {
            self.dock_motion.tab_close_armed = Some(id.to_owned());
            self.dock_motion.tab_close_timer = Some(cx.spawn(async move |desktop, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                let _ = desktop.update(cx, |app, cx| {
                    app.dock_motion.tab_close_armed = None;
                    cx.notify();
                });
            }));
        } else {
            self.dock_motion.tab_close_armed = None;
            self.dock_motion.tab_close_timer = None;
            if self.request(ClientMessage::Close { session_id: id.to_owned() }) {
                self.dock_motion.last_closed = Some(id.to_owned());
            }
        }
        cx.notify();
    }

    pub(crate) fn confirm_session_change(
        &self,
        title: &'static str,
        description: &'static str,
        message: ClientMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The web ConfirmDialog names its action and paints it red when it stops or removes something.
        let (action, danger) = match &message {
            ClientMessage::Close { .. } => ("Stop and close", true),
            ClientMessage::Delete { .. } | ClientMessage::GroupDelete { .. } => ("Delete", true),
            ClientMessage::Archive { .. } => ("Archive", false),
            ClientMessage::RunRemove { .. } => ("Remove", true),
            ClientMessage::RunFreePort { .. } => ("Take over", true),
            ClientMessage::RunStart { .. } => ("Run", true),
            _ => ("Confirm", false),
        };
        let desktop = cx.weak_entity();
        crate::theme::dialog::confirm(window, cx, self.palette, tr(title), Some(tr(description).into()), tr(action), danger, move |_, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if app.stress.is_none() {
                    app.request(message.clone());
                }
                cx.notify();
            });
        });
    }
}
