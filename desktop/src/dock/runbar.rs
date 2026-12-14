use crate::{
    i18n::{tr, trf},
    protocol::{
        ClientMessage, ClientMessageRunSuggestion, LiteralBool, RunEdit, RunFolder, RunKind,
        RunPhase, ServerMessage,
    },
    shell::Desktop,
    theme::{CODE_FONT, GAP, TypeRole, dialog as kit},
    theme::focus_overlay::{FocusMode, FocusOverlay, open_focus},
};
use gpui::{
    Anchor, Animation, AnimationExt, AnyElement, AppContext, ClipboardItem, Context, Focusable, InteractiveElement, IntoElement,
    ParentElement, Role, ScrollHandle, StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div,
    font, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::InputState,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::time::{Duration, Instant};

use super::led::{Led, LedPattern};

pub(crate) const PILL_WIDTH: f32 = 212.;
const PILL_HEIGHT: f32 = 54.;
const CARD_GAP: f32 = 8.;
const CARET_TURN: Duration = Duration::from_millis(200);
pub(crate) const PILL_CLEARANCE: f32 = PILL_HEIGHT + CARD_GAP;

#[derive(Default)]
pub(crate) struct RunBar {
    watched: Option<String>,
    folder: Option<RunFolder>,
    log: Option<(String, String)>,
    log_scroll: ScrollHandle,
    pending_full_log: Option<(String, String)>,
    subscribed: bool,
    pub(crate) open: bool,
    caret_turn: Option<(Instant, f32)>,
    edit_open: bool,
    pill_focus: Option<gpui::FocusHandle>,
}

impl RunBar {
    fn caret_progress(&self) -> f32 {
        let target = f32::from(self.open);
        self.caret_turn.map_or(target, |(start, from)| {
            let time = (start.elapsed().as_secs_f32() / CARET_TURN.as_secs_f32()).min(1.);
            from + (target - from) * super::css_out(time)
        })
    }

    fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.caret_turn = Some((Instant::now(), self.caret_progress()));
            self.open = open;
        }
    }

    pub(crate) fn disconnected(&mut self) {
        self.subscribed = false;
        self.folder = None;
        self.edit_open = false;
        self.log = None;
        self.pending_full_log = None;
    }

    pub(crate) fn observe(&mut self, message: &ServerMessage) {
        match message {
            ServerMessage::RunFolder { folder }
                if self.watched.as_ref() == Some(&folder.folder) =>
            {
                self.folder = Some(folder.clone());
            }
            ServerMessage::RunStats { folder, stats } if self.watched.as_ref() == Some(folder) => {
                if let Some(current) = &mut self.folder {
                    for run in &mut current.runs {
                        if let Some(stat) = stats.iter().find(|stat| stat.id == run.id) {
                            run.ports.clone_from(&stat.ports);
                            run.mb = stat.mb;
                        }
                    }
                }
            }
            ServerMessage::RunLog { folder, id, text } if self.watched.as_ref() == Some(folder) => {
                if let Some((open, output)) = &mut self.log
                    && open == id
                {
                    if self.log_scroll.offset().y + self.log_scroll.max_offset().y <= px(2.) {
                        self.log_scroll.scroll_to_bottom();
                    }
                    output.clone_from(text);
                }
            }
            _ => {}
        }
    }
}

impl Desktop {
    pub(crate) fn watch_project_commands(&mut self) {
        let folder = self
            .store
            .selected()
            .filter(|_| self.stress.is_none())
            .map(|s| s.cwd.clone());
        if folder != self.panel_ui.runbar.watched {
            self.panel_ui.runbar = RunBar {
                watched: folder.clone(),
                ..RunBar::default()
            };
        }
        if self.store.connected() && !self.panel_ui.runbar.subscribed {
            self.panel_ui.runbar.subscribed = self.request(ClientMessage::RunWatch {
                folder: folder.clone(),
            });
            if let (Some(folder), Some((id, _))) = (folder, &self.panel_ui.runbar.log) {
                self.request(ClientMessage::RunLog {
                    folder,
                    id: Some(id.clone()),
                });
            }
        }
    }

    pub(crate) fn open_project_log(
        &mut self,
        folder: String,
        id: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panel_ui.runbar.pending_full_log.as_ref().is_some_and(|pending| pending.0 == folder && pending.1 == id) {
            return;
        }
        self.panel_ui.runbar.pending_full_log = None;
        let title = self.panel_ui.runbar.folder.as_ref()
            .and_then(|folder| folder.commands.iter().find(|command| command.id == id))
            .map_or_else(|| tr("Command log").to_owned(), |command| trf("{name} log", &[("name", &command.label)]));
        if let Some(trigger) = self.panel_ui.runbar.pill_focus.as_ref()
            && !crate::shell::modal_open(window, cx)
        {
            trigger.focus(window, cx);
        }
        self.close_project_commands();
        let text = gpui::SharedString::from(text);
        let copy = text.clone();
        let p = self.palette;
        let overlay = FocusOverlay::new(title, p, FocusMode::MonoText, move |_, _, _| {
            div()
                .id("command-log-text")
                .role(Role::Log)
                .aria_label(tr("Command output"))
                .whitespace_normal()
                .child(text.clone())
        }).actions(move |_, _| {
            let copy = copy.clone();
            kit::secondary_button("copy-command-log", tr("Copy log"), p).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()));
            })
        });
        open_focus(overlay, window, cx);
        cx.notify();
    }

    fn rename_project_command(
        &mut self,
        folder: String,
        id: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(label));
        let first = std::cell::Cell::new(true);
        let desktop = cx.weak_entity();
        let p = self.palette;
        // Returns whether the rename was sent, so the dialog closes only then.
        let save = std::rc::Rc::new({
            let input = input.clone();
            move |cx: &mut gpui::App| {
                let value = input.read(cx).value();
                let label = value.trim();
                !label.is_empty()
                    && desktop
                        .update(cx, |app, _| {
                            app.can_write()
                                && app.request(ClientMessage::RunEdit {
                                    folder: folder.clone(),
                                    id: id.clone(),
                                    edit: RunEdit {
                                        label: Some(label.to_owned()),
                                        hidden: None,
                                        pinned: None,
                                    },
                                })
                        })
                        .unwrap_or(false)
            }
        });
        let cancel_focus = cx.focus_handle();
        // Same compact pattern as `rename_session`.
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (on_ok, on_save) = (save.clone(), save.clone());
            let cancel = cancel_focus.clone();
            kit::compact_frame(dialog, 460., p, window, cx)
                .on_ok(move |_, window, cx| cancel.is_focused(window) || on_ok(cx))
                .child(
                    kit::compact_body(tr("Rename command"), None, p)
                        .child(kit::field(&input, tr("Command name"), false, p, window, cx))
                        .child(
                            kit::actions()
                                .child(
                                    kit::secondary_button("rename-command-cancel", tr("Cancel"), p)
                                        .track_focus(&cancel_focus)
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(kit::primary_button("rename-command-save", tr("Save"), p, cx).on_click(
                                    move |_, window, cx| {
                                        if on_save(cx) {
                                            window.close_dialog(cx);
                                        }
                                    },
                                )),
                        ),
                )
        });
    }

    pub(crate) fn render_project_commands(
        &self,
        window: &Window,
        composer_height: gpui::Pixels,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let selected = self
            .store
            .selected()?;
        let p = self.palette;
        let viewport = window.viewport_size();
        let compact = viewport.width < px(1024.);
        let narrow = viewport.width < px(720.);
        let pill_width = px(if narrow { 32. } else if compact { 44. } else { PILL_WIDTH });
        let pill_height = px(if narrow { 32. } else { PILL_HEIGHT });
        let bottom = if narrow { composer_height + px(2. * GAP) } else { px(GAP) };
        let card_width = px(400.).min((viewport.width - px(2. * GAP)).max(px(0.)));
        let card_height = if narrow {
            viewport.height - composer_height - px(120.)
        } else {
            viewport.height - px(PILL_CLEARANCE + 3. * GAP)
        };
        let name = super::basename(&selected.cwd).to_owned();
        let runbar = &self.panel_ui.runbar;
        let open = runbar.open;
        let animated = window.is_visible() && window.is_window_active() && !cx.reduce_motion() && !self.lite_mode();
        let angle = if animated && !compact {
            if runbar.caret_turn.is_some_and(|(start, _)| start.elapsed() < CARET_TURN) {
                window.request_animation_frame();
            }
            runbar.caret_progress() * std::f32::consts::PI
        } else {
            f32::from(open) * std::f32::consts::PI
        };
        let folder = runbar.folder.as_ref();
        let runs = folder.into_iter().flat_map(|folder| {
            folder.runs.iter().filter_map(|run| {
                folder
                    .commands
                    .iter()
                    .find(|cmd| cmd.id == run.id)
                    .map(|cmd| (run, cmd))
            })
        });
        let failed = runs.clone().find(|(r, _)| r.phase == RunPhase::Failed);
        let blocked = runs.clone().find_map(|(r, _)| {
            (r.phase == RunPhase::Blocked)
                .then_some(r.holder.as_ref())
                .flatten()
        });
        let starting = runs.clone().find(|(r, _)| r.phase == RunPhase::Starting);
        let running: Vec<_> = runs
            .filter(|(r, c)| r.phase == RunPhase::Running && c.kind != RunKind::Action)
            .collect();
        let (color, led, status) = if let Some((r, c)) = failed {
            let status = if c.kind == RunKind::Prod {
                tr(if r.step.is_some_and(|(step, _)| step == 2.) {
                    "Start failed"
                } else {
                    "Build failed"
                })
                .to_owned()
            } else {
                trf("{name} failed", &[("name", &c.label)])
            };
            (p.red, Some(LedPattern::Fault), status)
        } else if let Some(holder) = blocked {
            (p.red, Some(LedPattern::Fault), trf("Port :{port} is busy", &[("port", &holder.port)]))
        } else if let Some((r, c)) = starting {
            let status = match c.kind {
                RunKind::Prod if r.step.is_some_and(|(step, total)| step < total) => {
                    tr("Building…").to_owned()
                }
                RunKind::Prod => tr("Starting production…").to_owned(),
                RunKind::Action => trf("Running {name}…", &[("name", &c.label)]),
                _ => trf("Starting {name}…", &[("name", &c.label)]),
            };
            (p.accent, Some(LedPattern::Run), status)
        } else if !running.is_empty() {
            let count = trf("{n} running", &[("n", &running.len())]);
            let status = running
                .iter()
                .find_map(|(r, c)| {
                    (c.web == Some(true))
                        .then(|| {
                            r.ports
                                .first()
                                .map(|port| format!("{} :{port} · {count}", c.label))
                        })
                        .flatten()
                })
                .unwrap_or(count);
            (
                p.appearance.color("--green").unwrap_or(p.accent),
                None,
                status,
            )
        } else {
            (
                p.line2,
                None,
                folder
                    .map_or("", |f| {
                        tr(if f.commands.iter().any(|c| c.hidden != Some(true)) {
                            "Nothing running"
                        } else {
                            "No commands found"
                        })
                    })
                    .to_owned(),
            )
        };
        let tooltip = if status.is_empty() { name.clone() } else { format!("{name} · {status}") };
        Some(
            div()
                .id("project-commands")
                .absolute()
                .right(px(if narrow { 6. } else { GAP }))
                .bottom(bottom)
                .when(open, |overlay| overlay.top(px(2. * GAP)))
                .flex()
                .flex_col()
                .items_end()
                .justify_end()
                .child(
                    div()
                        .id("project-commands-content")
                        .flex()
                        .flex_col()
                        .items_end()
                        .min_h_0()
                        .gap(px(CARD_GAP))
                        .when(open, |content| {
                            content
                                .on_mouse_down_out(cx.listener(|app, _, window, cx| {
                                    if app.panel_ui.runbar.edit_open {
                                        // The Edit menu sits outside the card and handles dismissal first.
                                        let desktop = cx.weak_entity();
                                        window.on_next_frame(move |_, cx| {
                                            let _ = desktop.update(cx, |app, cx| {
                                                if !app.panel_ui.runbar.edit_open {
                                                    app.close_project_commands();
                                                    cx.notify();
                                                }
                                            });
                                        });
                                    } else {
                                        app.close_project_commands();
                                        cx.notify();
                                    }
                                }))
                                .child({
                                    let card = self.render_project_card(&name, card_height, cx)
                                        .w(card_width)
                                        .when(narrow, |card| card.mr(px(GAP - 6.)));
                                    if cx.reduce_motion() || self.lite_mode() || !window.is_visible() {
                                        card.into_any_element()
                                    } else {
                                        card.with_animation(
                                            "project-command-card-enter",
                                            Animation::new(std::time::Duration::from_millis(180)),
                                            move |card, progress| {
                                                let (opacity, travel) = super::popover::popover_progress(progress);
                                                let shift = 1. - travel;
                                                // translateY(4px) scale(.98) from the bottom-right corner.
                                                card.opacity(opacity)
                                                    .relative().top(px(4. * shift)).w(card_width * (1. - 0.02 * shift))
                                            },
                                        ).into_any_element()
                                    }
                                })
                        })
                        .child(
                            div()
                                .id("project-commands-pill")
                                .role(Role::Button)
                                .focusable()
                                .when_some(runbar.pill_focus.as_ref(), |pill, focus| pill.track_focus(focus))
                                .tab_stop(true)
                                .aria_expanded(open)
                                .aria_label(if status.is_empty() {
                                    trf("Project commands for {name}", &[("name", &name)])
                                } else {
                                    trf("Project commands for {name}: {status}", &[("name", &name), ("status", &status)])
                                })
                                .tooltip(move |window, cx| {
                                    crate::theme::Tip::new(tooltip.clone()).build(window, cx)
                                })
                                .w(pill_width)
                                .h(pill_height)
                                .flex_none()
                                .when(narrow, |pill| pill.rounded_full())
                                .when(!narrow, |pill| pill.rounded(px(12.)))
                                .when(compact, |pill| pill.justify_center())
                                .when(!compact, |pill| pill.pl(px(14.)).pr(px(12.)))
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.line2)
                                .when(open, |pill| pill.shadow(vec![super::coral_halo(p)]))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .cursor_pointer()
                                .hover(|pill| pill.bg(p.appearance.color("--surface2").unwrap_or(p.hover)))
                                .active(|pill| pill.bg(p.hover))
                                .child(div().flex_none().w(px(14.)).flex().justify_center()
                                    .child(if let Some(pattern) = led {
                                        Led::new("runbar-status", pattern, color, p.faint.opacity(0.4),
                                            pattern == LedPattern::Run && animated && self.store.connected()).into_any_element()
                                    } else {
                                        div().size(px(8.)).rounded_full().bg(color)
                                            .when(!running.is_empty(), |dot| dot.shadow(vec![gpui::BoxShadow {
                                                color: p.appearance.color("--greenT").unwrap_or(color.opacity(0.15)),
                                                offset: gpui::point(px(0.), px(0.)),
                                                blur_radius: px(0.),
                                                spread_radius: px(3.),
                                                inset: false,
                                            }]))
                                            .into_any_element()
                                    }))
                                .children((!compact).then(|| {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_size(px(14.))
                                                .line_height(px(14. * 1.3))
                                                .truncate()
                                                .child(name),
                                        )
                                        .when(!status.is_empty(), |label| {
                                            label.child(
                                                div()
                                                    .text_color(p.muted)
                                                    .text_size(px(13.))
                                                    .line_height(px(13. * 1.3))
                                                    .truncate()
                                                    .child(status),
                                            )
                                        })
                                }))
                                .children((!compact).then(|| div().flex_none().flex().items_center().text_color(p.muted)
                                    .child(super::chrome_icon(IconName::ChevronDown).size(px(12.))
                                        .transform(gpui::Transformation::rotate(gpui::radians(angle))))))
                                .on_click(cx.listener(|app, _, window, cx| {
                                    if app.panel_ui.runbar.open {
                                        app.close_project_commands();
                                    } else {
                                        app.open_project_commands(window, cx);
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn open_project_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_chrome_menu(window, cx);
        self.dismiss_composer_overlay(cx);
        self.close_heads_up_stack(cx);
        self.close_conversation_find(window, cx);
        let focus = self.panel_ui.runbar.pill_focus.get_or_insert_with(|| cx.focus_handle());
        focus.focus(window, cx);
        self.panel_ui.runbar.set_open(true);
        cx.notify();
    }

    pub(crate) fn close_project_commands(&mut self) {
        let runbar = &mut self.panel_ui.runbar;
        runbar.set_open(false);
        runbar.edit_open = false;
        if runbar.log.take().is_some()
            && let Some(folder) = runbar.watched.clone()
        {
            self.request(ClientMessage::RunLog { folder, id: None });
        }
    }

    fn render_project_card(&self, name: &str, height: gpui::Pixels, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        let runbar = &self.panel_ui.runbar;
        let writable = self.can_write();
        let body_size = self.text_scale.size(TypeRole::Body);
        let meta_size = self.text_scale.size(TypeRole::Meta);
        let caption_size = self.text_scale.size(TypeRole::Caption);
        let accent_fill = p.appearance.color("--accent-solid").unwrap_or(p.accent);
        let action_style = |accent| {
            ButtonCustomVariant::new(cx)
                .color(if accent { accent_fill } else { p.soft })
                .foreground(if accent {
                    p.appearance.color("--on-accent").unwrap_or(p.surface)
                } else {
                    p.ink
                })
                .hover(if accent { p.accent } else { p.hover })
                .active(if accent { p.accent } else { p.hover })
        };
        let folder = runbar.folder.as_ref();
        let mut card = div()
            .id("project-command-card")
            .occlude()
            .min_h_0()
            .max_h(height.max(px(0.)))
            .flex_shrink(1.)
            .overflow_y_scroll()
            .p(px(8.))
            .text_size(body_size)
            // Web `.pop` is the surface in every theme, so the soft chips inside it stand out.
            .bg(p.surface)
            .border_1()
            .border_color(p.line)
            .rounded(px(12.))
            .shadow_md();
        let Some(folder) = folder else {
            return card.child(
                div()
                    .p(px(6.))
                    .text_color(p.muted)
                    .child(tr("Reading the project files…")),
            );
        };
        let path = &folder.folder;
        let send = |msg: ClientMessage| {
            cx.listener(move |app, _, _, cx| {
                if app.can_write() {
                    app.request(msg.clone());
                    cx.notify();
                }
            })
        };
        let mut commands: Vec<_> = folder
            .commands
            .iter()
            .filter(|c| c.hidden != Some(true))
            .collect();
        commands.sort_by_key(|c| c.pinned != Some(true));
        let branch = self.store.selected().and_then(|s| s.branch.as_deref());
        let metadata = branch
            .into_iter()
            .chain(folder.pm.as_deref())
            .collect::<Vec<_>>()
            .join(" · ");
        let can_start_all = commands.iter().any(|c| c.kind == RunKind::Service);
        let all_started = commands
            .iter()
            .filter(|c| c.kind == RunKind::Service)
            .all(|c| {
                folder.runs.iter().any(|r| {
                    r.id == c.id && matches!(r.phase, RunPhase::Starting | RunPhase::Running)
                })
            });
        let desktop = cx.weak_entity();
        let edit_desktop = desktop.clone();
        let snapshot = folder.clone();
        card =
            card.child(
                // Web `.rb-hd` padding 6px over the card's 6px top; this card pads 8px.
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(6.))
                    .pt(px(4.))
                    .pb(px(6.))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(CODE_FONT)
                            .text_size(meta_size)
                            .text_color(p.muted)
                            .child(metadata),
                    )
                    .child(
                        // Web `.rb-hd .hu-act`: a 32px soft chip with 6px corners.
                        Button::new("run-edit").cursor_pointer()
                            .small()
                            .custom(action_style(false))
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .bg(p.soft)
                            .text_size(meta_size)
                            .label(tr("Edit"))
                            .disabled(!writable)
                            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, window, _| {
                                let viewport = window.viewport_size();
                                let width = px(320.).min(viewport.width - px(24.));
                                let mut menu = menu.min_w(width).max_w(width).scrollable(true)
                                    .max_h(px(420.).min(viewport.height * 0.6));
                                let mut commands: Vec<_> = snapshot.commands.iter().collect();
                                commands.sort_by_key(|c| c.pinned != Some(true));
                                for c in commands {
                                    let enabled = c.hidden != Some(true);
                                    let pinned = c.pinned == Some(true);
                                    let owner = desktop.clone();
                                    let visibility = ClientMessage::RunEdit {
                                        folder: snapshot.folder.clone(),
                                        id: c.id.clone(),
                                        edit: RunEdit {
                                            label: None,
                                            hidden: Some(enabled),
                                            pinned: None,
                                        },
                                    };
                                    menu =
                                        menu.item(
                                            PopupMenuItem::new(format!(
                                                "{} {}",
                                                tr(if enabled { "Hide" } else { "Show" }),
                                                c.label
                                            ))
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |app, _| {
                                                    if app.can_write() {
                                                        app.request(visibility.clone());
                                                    }
                                                });
                                            }),
                                        );
                                    let owner = desktop.clone();
                                    let folder = snapshot.folder.clone();
                                    let id = c.id.clone();
                                    let label = c.label.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(trf("Rename {name}", &[("name", &label)])).on_click(
                                            move |_, window, cx| {
                                                let _ = owner.update(cx, |app, cx| {
                                                    app.rename_project_command(
                                                        folder.clone(),
                                                        id.clone(),
                                                        label.clone(),
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            },
                                        ),
                                    );
                                    let owner = desktop.clone();
                                    let remove = ClientMessage::RunRemove {
                                        folder: snapshot.folder.clone(),
                                        id: c.id.clone(),
                                    };
                                    menu = menu.item(
                                        PopupMenuItem::new(trf("Remove {name}", &[("name", &c.label)])).on_click(
                                            move |_, window, cx| {
                                                let _ = owner.update(cx, |app, cx| {
                                                    app.confirm_session_change(
                                            "Remove this command?",
                                            "The command will be removed from this folder.",
                                            remove.clone(), window, cx
                                        )
                                                });
                                            },
                                        ),
                                    );
                                    let owner = desktop.clone();
                                    let pin = ClientMessage::RunEdit {
                                        folder: snapshot.folder.clone(),
                                        id: c.id.clone(),
                                        edit: RunEdit {
                                            label: None,
                                            hidden: None,
                                            pinned: Some(!pinned),
                                        },
                                    };
                                    menu =
                                        menu.item(
                                            PopupMenuItem::new(format!(
                                                "{} {}",
                                                tr(if pinned { "Unpin" } else { "Pin" }),
                                                c.label
                                            ))
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |app, _| {
                                                    if app.can_write() {
                                                        app.request(pin.clone());
                                                    }
                                                });
                                            }),
                                        );
                                }
                                let owner = desktop.clone();
                                let folder = snapshot.folder.clone();
                                let find_label = if snapshot.finding {
                                    "Looking for commands…"
                                } else {
                                    "Find commands"
                                };
                                menu.item(
                                    PopupMenuItem::element(move |_, _| {
                                        div().w((width - px(36.)).max(px(0.))).flex_none()
                                            .flex().flex_col().gap(px(2.)).py(px(9.))
                                            .child(div().text_size(px(15.)).child(tr(find_label)))
                                            .child(div().text_size(px(13.)).line_height(px(17.))
                                                .w_full().text_color(p.muted).whitespace_normal()
                                                .child(tr("A small model reads the project files and suggests what was missed")))
                                    })
                                        .disabled(snapshot.finding)
                                        .on_click(move |_, _, cx| {
                                            let _ = owner.update(cx, |app, _| {
                                                if app.can_write() {
                                                    app.request(ClientMessage::RunFind {
                                                        folder: folder.clone(),
                                                    });
                                                }
                                            });
                                        }),
                                )
                            })
                            .on_open_change(move |open, _, cx| {
                                let _ = edit_desktop.update(cx, |app, _| app.panel_ui.runbar.edit_open = *open);
                            }),
                    )
                    .when(can_start_all, |header| {
                        header.child(
                            Button::new("run-start-all").cursor_pointer()
                                .small()
                                .custom(action_style(false))
                                .h(px(32.))
                                .bg(p.soft)
                                .text_size(meta_size)
                                .label(tr("Start all"))
                                .disabled(!writable || all_started)
                                .on_click(send(ClientMessage::RunStartAll {
                                    folder: path.clone(),
                                })),
                        )
                    }),
            );
        for (kind, title) in [
            (RunKind::Service, "Services"),
            (RunKind::Prod, "Production, local"),
            (RunKind::Action, "Actions"),
        ] {
            let group: Vec<_> = commands.iter().filter(|c| c.kind == kind).collect();
            if group.is_empty() {
                continue;
            }
            card = card.child(
                div()
                    .px(px(6.))
                    .pt(px(8.))
                    .text_size(meta_size)
                    .text_color(p.muted)
                    .child(tr(title)),
            );
            for c in group {
                let run = folder.runs.iter().find(|run| run.id == c.id);
                let failure = run.filter(|run| run.phase == RunPhase::Failed);
                let alive = run.is_some_and(|r| {
                    matches!(
                        r.phase,
                        RunPhase::Starting | RunPhase::Running | RunPhase::Blocked
                    )
                });
                let (color, detail) = match run.map(|r| &r.phase) {
                    Some(RunPhase::Running) => (
                        p.appearance.color("--green").unwrap_or(p.accent),
                        run.map(|r| {
                            r.ports
                                .iter()
                                .map(|port| format!(":{port}"))
                                .chain(r.mb.map(|mb| format!("{mb} MB")))
                                .collect::<Vec<_>>()
                                .join(" · ")
                        })
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| tr("Running").to_owned()),
                    ),
                    Some(RunPhase::Starting) => (
                        p.accent,
                        tr(if run.and_then(|r| r.step).is_some_and(|(s, n)| s < n) {
                            "Building…"
                        } else {
                            "Starting…"
                        })
                        .to_owned(),
                    ),
                    Some(RunPhase::Blocked) => (
                        p.red,
                        run.and_then(|r| r.holder.as_ref()).map_or_else(
                            || tr("Blocked").to_owned(),
                            |h| trf("Port :{port} is used by {name}", &[("port", &h.port), ("name", &h.name)]),
                        ),
                    ),
                    Some(RunPhase::Failed) => (
                        p.red,
                        run.and_then(|r| r.exit.flatten())
                            .map_or_else(|| tr("Failed").to_owned(), |n| trf("Failed · exit {code}", &[("code", &n)])),
                    ),
                    Some(RunPhase::Done) => (p.muted, tr("Exited").to_owned()),
                    _ if c.kind == RunKind::Prod => (p.line2, tr("Builds, then starts").to_owned()),
                    _ => (p.line2, tr("Stopped").to_owned()),
                };
                let start = ClientMessage::RunStart {
                    folder: path.clone(),
                    id: c.id.clone(),
                };
                let stop = ClientMessage::RunStop {
                    folder: path.clone(),
                    id: c.id.clone(),
                };
                let command_id = c.id.clone();
                let full_log = (path.clone(), c.id.clone());
                let takeover = run
                    .filter(|r| r.phase == RunPhase::Blocked)
                    .and_then(|r| r.holder.as_ref())
                    .map(|holder| ClientMessage::RunFreePort {
                        folder: path.clone(),
                        id: c.id.clone(),
                        pid: holder.pid,
                    });
                let log_open = runbar.log.as_ref().is_some_and(|(id, _)| id == &c.id);
                let dev_running = c.kind == RunKind::Prod
                    && (folder.elsewhere > 0.
                        || folder.commands.iter().any(|cmd| {
                            cmd.kind == RunKind::Service
                                && folder.runs.iter().any(|r| {
                                    r.id == cmd.id
                                        && matches!(r.phase, RunPhase::Starting | RunPhase::Running)
                                })
                        }));
                let action = Button::new(format!("run-command-{}", c.id)).cursor_pointer()
                    .small()
                    .ghost()
                    .size(px(30.)).rounded(px(8.))
                    .text_color(if alive { p.red } else { p.appearance.color("--green").unwrap_or(p.accent) })
                    .icon(super::chrome_icon(if alive {
                        IconName::Square
                    } else {
                        IconName::Play
                    }))
                    .accessibility_label(trf(
                        if alive { "Stop {name}" } else { "Start {name}" },
                        &[("name", &c.label)],
                    ))
                    .disabled(!writable);
                card = card.child(
                    div()
                        .id(gpui::SharedString::from(format!("run-row-{}", c.id)))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(6.))
                        .min_h(px(if kind == RunKind::Action { 34. } else { 40. }))
                        .rounded(px(8.))
                        .hover(|row| row.bg(p.soft))
                        .children((kind != RunKind::Action || alive).then(|| div().size(px(8.)).flex_none().rounded_full().bg(color)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().truncate().child(c.label.clone()))
                                .children((kind != RunKind::Action).then(|| {
                                    div()
                                        .truncate()
                                        .text_size(meta_size)
                                        .text_color(if failure.is_some() { p.red } else { p.muted })
                                        .child(detail.clone())
                                })),
                        )
                        .children((kind == RunKind::Action).then(|| {
                            div().max_w(px(150.)).min_w_0().truncate().font_family(CODE_FONT)
                                .text_size(meta_size).text_color(if failure.is_some() { p.red } else { p.muted })
                                .child(if alive || failure.is_some() { detail } else { c.command.clone() })
                        }))
                        .children(
                            run.filter(|r| r.phase == RunPhase::Running && c.web == Some(true))
                                .and_then(|r| r.ports.first())
                                .map(|port| {
                                    Button::new(format!("run-open-{}", c.id)).cursor_pointer()
                                        .small()
                                        .ghost()
                                        .size(px(30.)).rounded(px(8.))
                                        .icon(IconName::ExternalLink)
                                        .accessibility_label(tr("Open service in browser"))
                                        .on_click(send(ClientMessage::RunOpen {
                                            url: format!("http://localhost:{port}/"),
                                        }))
                                }),
                        )
                        .when(run.is_some(), |row| {
                            row.child(
                                Button::new(format!("run-log-{}", c.id)).cursor_pointer()
                                    .small()
                                    .ghost()
                                    .size(px(30.)).rounded(px(8.))
                                    .when(log_open, |button| button.bg(p.soft).text_color(p.ink))
                                    .icon(super::chrome_icon(IconName::TextAlignStart))
                                    .accessibility_label(tr("Toggle command log"))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        let Some(folder) = app.panel_ui.runbar.watched.clone()
                                        else {
                                            return;
                                        };
                                        let id = (!log_open).then(|| command_id.clone());
                                        if app.request(ClientMessage::RunLog {
                                            folder,
                                            id: id.clone(),
                                        }) {
                                            app.panel_ui.runbar.log =
                                                id.map(|id| (id, String::new()));
                                            app.panel_ui.runbar.log_scroll = ScrollHandle::new();
                                            app.panel_ui.runbar.log_scroll.scroll_to_bottom();
                                            cx.notify();
                                        }
                                    })),
                            )
                        })
                        .children(takeover.map(|takeover| {
                            Button::new(format!("run-takeover-{}", c.id)).cursor_pointer()
                                .small()
                                .ghost()
                                .h(px(32.))
                                .label(tr("Take over"))
                                .disabled(!writable)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.confirm_session_change(
                                        "Take over this port?",
                                        "Stop the process using the port and retry the command.",
                                        takeover.clone(),
                                        window,
                                        cx,
                                    )
                                }))
                        }))
                        .child(if (c.destructive || dev_running) && !alive {
                            let text = if c.destructive {
                                "This command can modify project data."
                            } else {
                                "A development server is running. Build anyway?"
                            };
                            action.on_click(cx.listener(move |app, _, window, cx| {
                                app.confirm_session_change(
                                    "Run this command?",
                                    text,
                                    start.clone(),
                                    window,
                                    cx,
                                );
                            }))
                        } else {
                            action.on_click(send(if alive { stop } else { start }))
                        }),
                );
                let tail = runbar.log.as_ref().filter(|(id, _)| id == &c.id).map(|(_, log)| log.as_str());
                let errors = failure.and_then(|run| run.errors.as_deref()).unwrap_or_default();
                if let Some(output) = tail.or((!errors.is_empty()).then_some(errors)) {
                    card = card.child(
                        div()
                            .id(format!("run-output-{}", c.id))
                            .ml(px(26.)).mr(px(6.)).mt(px(2.)).mb(px(6.))
                            .py(px(8.)).px(px(10.))
                            .bg(p.bg)
                            .rounded(px(8.))
                            .max_h(px(168.))
                            .overflow_y_scroll()
                            .when(tail.is_some(), |log| log.track_scroll(&runbar.log_scroll))
                            .text_size(caption_size)
                            .line_height(caption_size * 1.5)
                            .text_color(if tail.is_none() { p.red } else { p.muted })
                            .font_family(CODE_FONT)
                            .child(if output.is_empty() {
                                tr("Waiting for output…").to_owned()
                            } else {
                                output.to_owned()
                            }),
                    );
                }
                if tail.is_some() || failure.is_some() {
                    let attachment = failure.map(|run| {
                        let step = if kind == RunKind::Prod && run.step.is_none_or(|(step, _)| step != 2.) {
                            c.build.as_deref().unwrap_or(&c.command)
                        } else {
                            &c.command
                        };
                        let longest_run = errors.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
                        let fence = "`".repeat(longest_run.max(2) + 1);
                        let exit = run.exit.flatten().map_or_else(|| "?".to_owned(), |exit| exit.to_string());
                        format!("{} failed in {} (exit {exit}).\n\n$ {step}\n{fence}\n{}\n{fence}",
                            c.label, super::basename(&path), errors.trim_end_matches('\n'))
                    });
                    card = card.child(div().ml(px(26.)).mr(px(6.)).mb(px(8.)).flex().items_center().gap(px(6.))
                        .children(attachment.map(|attachment| {
                            Button::new(format!("run-attach-log-{}", c.id)).cursor_pointer()
                                .small().custom(action_style(true)).h(px(32.)).label(tr("Attach to chat")).disabled(!writable)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if app.can_write() {
                                        app.close_project_commands();
                                        app.attach_text(attachment.clone(), window, cx);
                                        cx.notify();
                                    }
                                }))
                        }))
                        .child(
                            Button::new(format!("run-full-log-{}", c.id)).cursor_pointer()
                                .small()
                                .ghost()
                                .h(px(32.))
                                .label(tr("Full log"))
                                .disabled(!writable)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if app.request(ClientMessage::RunFullLog {
                                        folder: full_log.0.clone(),
                                        id: full_log.1.clone(),
                                    }) {
                                        app.panel_ui.runbar.pending_full_log =
                                            Some(full_log.clone());
                                        cx.notify();
                                    }
                                })),
                        )
                        .children((failure.is_some() && !errors.is_empty()).then(|| {
                            let errors = errors.to_owned();
                            Button::new(format!("run-copy-errors-{}", c.id)).cursor_pointer()
                                .small().ghost().icon(IconName::Copy).accessibility_label(tr("Copy error lines"))
                                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(errors.clone())))
                        })));
                }
            }
        }
        if commands.is_empty() {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(8.))
                    // Web `.rb-empty` padding 10px 14px 6px, less this card's 8px side padding.
                    .px(px(6.))
                    .pt(px(10.))
                    .pb(px(6.))
                    .text_color(p.muted)
                    .text_size(meta_size)
                    .child(tr(if folder.finding {
                        "Looking for commands…"
                    } else if folder.commands.is_empty() {
                        "No commands found in this folder."
                    } else {
                        "Every command is hidden. Show them from Edit."
                    }))
                    .when(folder.commands.is_empty() && !folder.finding, |row| {
                        row.child(
                            Button::new("run-find").cursor_pointer()
                                .small()
                                .custom(action_style(true))
                                .bg(accent_fill)
                                .h(px(32.))
                                .px(px(10.))
                                .rounded(px(6.))
                                .text_size(meta_size)
                                .label(tr("Find commands"))
                                .disabled(!writable)
                                .on_click(send(ClientMessage::RunFind {
                                    folder: path.clone(),
                                })),
                        )
                    }),
            );
        }
        card.children(folder.suggestions.iter().map(|s| {
            let accept = ClientMessageRunSuggestion::Case2 {
                folder: path.clone(),
                id: s.id.clone(),
                accept: LiteralBool::<true>,
                command: s.command.clone(),
                cwd: s.cwd.clone(),
            };
            let dismiss = ClientMessageRunSuggestion::Case1 {
                folder: path.clone(),
                id: s.id.clone(),
                accept: LiteralBool::<false>,
            };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mt(px(8.))
                .p(px(6.))
                .pl(px(12.))
                .rounded(px(9.))
                .border_1()
                .border_dashed()
                .border_color(p.line2)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .line_height(px(18.))
                                .child(s.label.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_size(meta_size)
                                .line_height(px(16.))
                                .text_color(p.muted)
                                .child({
                                    let mut text = String::new();
                                    let runs = s
                                        .why
                                        .split('`')
                                        .enumerate()
                                        .map(|(index, part)| {
                                            text.push_str(part);
                                            TextRun {
                                                len: part.len(),
                                                font: if index % 2 == 0 {
                                                    font(self.panel_ui.preferences.app_font())
                                                } else {
                                                    font(CODE_FONT)
                                                },
                                                color: p.muted,
                                                background_color: None,
                                                underline: None,
                                                strikethrough: None,
                                            }
                                        })
                                        .collect();
                                    StyledText::new(text).with_runs(runs)
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(caption_size)
                                .line_height(px(16.))
                                .font_family(CODE_FONT)
                                .child(format!(
                                    "{}{}{}",
                                    s.build
                                        .as_ref()
                                        .map_or(String::new(), |build| format!("{build} && ")),
                                    s.command,
                                    if s.cwd.is_empty() {
                                        String::new()
                                    } else {
                                        trf("  (in {path})", &[("path", &s.cwd)])
                                    }
                                )),
                        )
                        .when(s.destructive, |body| {
                            body.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.red)
                                    .child(tr("Deletes data")),
                            )
                        }),
                )
                .child(
                    Button::new(format!("run-add-suggestion-{}", s.id)).cursor_pointer()
                        .small()
                        .custom(action_style(false))
                        .h(px(32.))
                        .bg(p.soft)
                        .rounded(px(6.))
                        .text_size(meta_size)
                        .label(tr("Add"))
                        .disabled(!writable)
                        .on_click(send(ClientMessage::RunSuggestion(accept))),
                )
                .child(
                    Button::new(format!("run-dismiss-suggestion-{}", s.id)).cursor_pointer()
                        .small()
                        .ghost()
                        .icon(IconName::Close)
                        .text_color(p.muted.opacity(0.75))
                        .accessibility_label(trf("Dismiss {name}", &[("name", &s.label)]))
                        .disabled(!writable)
                        .on_click(send(ClientMessage::RunSuggestion(dismiss))),
                )
        }))
        .children(
            folder
                .find_error
                .as_ref()
                .map(|error| div().text_color(p.red).child(error.clone())),
        )
    }
}
