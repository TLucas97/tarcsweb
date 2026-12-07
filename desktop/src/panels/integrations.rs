use crate::i18n::{tr, trf};
use crate::{
    protocol::{
        ClientMessage, DiffDetail, DiffLineValueField1, FolderMenuView, ServerMessage,
        TerminalHooksView,
    },
    shell::Desktop,
    theme::CODE_FONT,
};
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement, StatefulInteractiveElement as _,
    Styled, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};

use super::settings::{
    SettingsDialog,
    panes::{card, hint, skeleton, tilde},
};

#[derive(Default)]
pub(super) struct Integrations {
    hooks: Option<TerminalHooksView>,
    folder: Option<FolderMenuView>,
    terminal_preview: Option<TerminalPreview>,
    terminal_requested: Option<bool>,
    pending: Option<String>,
    result: Option<String>,
}

struct TerminalPreview {
    on: bool,
    diff: Option<DiffDetail>,
    base: String,
    error: Option<String>,
}

impl Integrations {
    pub(super) fn hook_path(&self) -> Option<&str> {
        self.hooks.as_ref().map(|hooks| hooks.path.as_str())
    }

    pub(super) fn folder_installed(&self) -> Option<bool> {
        self.folder.as_ref().map(|menu| menu.installed)
    }

    pub(super) fn clear_preview(&mut self) {
        self.terminal_preview = None;
        self.terminal_requested = None;
        self.result = None;
    }

    pub fn observe(&mut self, message: &ServerMessage) {
        match message {
            ServerMessage::TerminalHooks { hooks, reply } => {
                self.hooks = Some(hooks.clone());
                if let Some(reply) = reply
                    && self.pending.as_ref() == Some(&reply.req)
                {
                    self.pending = None;
                    self.result = reply.error.clone().or_else(|| {
                        reply
                            .backup
                            .as_ref()
                            .map(|path| trf("Backup saved: {path}", &[("path", &path)]))
                    });
                    if reply.error.is_none() {
                        self.terminal_preview = None;
                    }
                }
            }
            ServerMessage::TerminalHooksPreview {
                on,
                diff,
                base,
                error,
            } if self.terminal_requested == Some(*on) => {
                self.terminal_requested = None;
                self.terminal_preview = Some(TerminalPreview {
                    on: *on,
                    diff: diff.clone(),
                    base: base.clone(),
                    error: error.clone(),
                });
            }
            ServerMessage::FolderMenu { menu, reply } => {
                self.folder = Some(menu.clone());
                if let Some(reply) = reply
                    && self.pending.as_ref() == Some(&reply.req)
                {
                    self.pending = None;
                    self.result = reply.error.clone();
                }
            }
            _ => {}
        }
    }
}

impl Desktop {
    fn apply_integration(
        &mut self,
        message: ClientMessage,
        req: String,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.stress.is_some() || self.panel_ui.integrations.pending.is_some() {
            return false;
        }
        let sent = self.request(message);
        if sent {
            self.panel_ui.integrations.pending = Some(req);
            self.panel_ui.integrations.result = None;
        }
        cx.notify();
        sent
    }
}

impl SettingsDialog {
    pub(super) fn terminal_integration(&self, app: &Desktop) -> impl IntoElement {
        let state = &app.panel_ui.integrations;
        let p = app.palette;
        let desktop = self.desktop.downgrade();
        let enabled = app.store.connected() && app.stress.is_none() && state.pending.is_none();
        card(app)
            .when(state.hooks.is_none(), |card| card.child(skeleton(app, 260., 22.)))
            .children(state.hooks.as_ref().map(|hooks| {
                let previewing = state.terminal_preview.is_some() || state.terminal_requested.is_some();
                div().flex().flex_col().gap(px(12.))
                    .child(self.appearance_switch(app, "Connect terminal sessions",
                        tr("Adds hooks to Claude Code's settings.json. An ask waits up to 2 minutes for you here; then the terminal asks as usual."),
                        state.terminal_preview.as_ref().map(|preview| preview.on)
                            .or(state.terminal_requested).unwrap_or(hooks.installed),
                        enabled && hooks.error.is_none() && !previewing, |app, on, cx| {
                            app.panel_ui.integrations.result = None;
                            if app.request(ClientMessage::TerminalHooksPreview { on }) {
                                app.panel_ui.integrations.terminal_requested = Some(on);
                            }
                            cx.notify();
                        }))
                    .when(hooks.partial && !previewing, |card| card.child(hint(app,
                        tr("Some of the hooks are missing. Turn this off and on again to restore them."))))
                    .children(hooks.error.as_ref().map(|error| hint(app, error.clone()).text_color(p.red)))
            }))
            .children(state.terminal_preview.as_ref().map(|preview| {
                let cancel = desktop.clone();
                let apply = desktop.clone();
                let on = preview.on;
                let base = preview.base.clone();
                let can_apply = preview.error.is_none();
                let changes = preview.diff.is_some();
                div().flex().flex_col().gap(px(6.)).p(px(8.)).rounded(px(8.)).bg(p.soft)
                    .children(preview.error.iter().cloned().map(|error| div().text_color(p.red).child(error)))
                    .children(preview.diff.as_ref().map(|diff| {
                        div().flex().flex_col().gap(px(8.))
                        .child(hint(app, trf(if on {
                            "This adds these lines in {path}. A backup is saved next to it first."
                        } else {
                            "This removes these lines in {path}. A backup is saved next to it first."
                        }, &[("path", &tilde(app, &diff.path))])))
                        .child(div().font_family(CODE_FONT).text_size(px(12.)).child(format!("+{} −{}", diff.add, diff.rm)))
                        .child(div().id("terminal-hooks-diff").max_h(px(235.)).overflow_y_scroll()
                            .font_family(CODE_FONT).text_size(px(12.))
                            .children(diff.lines.iter().map(|(kind, text)| {
                                let (mark, color) = match kind {
                                    DiffLineValueField1::Add => ("+", p.appearance.color("--green").unwrap_or(p.ink)),
                                    DiffLineValueField1::Remove => ("−", p.red),
                                    _ => (" ", p.muted),
                                };
                                div().text_color(color).child(format!("{mark} {text}"))
                            }))
                            .when(diff.more > 0., |diff_view| diff_view.child(trf("… {more} more lines", &[("more", &diff.more)]))))
                    }))
                    .when(!changes && can_apply, |row| row.child(hint(app, tr("settings.json already matches. Nothing to write."))))
                    .child(div().flex().gap(px(6.))
                        .child(Button::new("cancel-terminal-preview").cursor_pointer().small().ghost().label(tr("Cancel"))
                            .on_click(move |_, _, cx| {
                                let _ = cancel.update(cx, |app, cx| {
                                    app.panel_ui.integrations.terminal_preview = None;
                                    cx.notify();
                                });
                            }))
                        .when(can_apply, |row| row.child(
                            Button::new("apply-terminal-preview").cursor_pointer().small().primary()
                                .label(if !changes { tr("Done") } else if on { tr("Add hooks") } else { tr("Remove hooks") })
                                .disabled(!enabled)
                                .on_click(move |_, _, cx| {
                                    let _ = apply.update(cx, |app, cx| {
                                        let req = format!("gpui-{:016x}", rand::random::<u64>());
                                        app.apply_integration(ClientMessage::TerminalHooksSet { on, base: base.clone(), req: req.clone() }, req, cx);
                                    });
                                }),
                        )))
            }))
            .children(state.result.iter().cloned().map(|text| div().text_color(p.muted).child(text)))
    }

    pub(super) fn folder_integration(&self, app: &Desktop, cx: &Context<Self>) -> impl IntoElement {
        let p = app.palette;
        let state = &app.panel_ui.integrations;
        let Some(menu) = &state.folder else {
            return card(app).child(skeleton(app, 260., 22.));
        };
        let wanted = self.folder_wanted.filter(|on| *on != menu.installed);
        let enabled = app.store.connected() && app.stress.is_none() && state.pending.is_none();
        let view = cx.weak_entity();
        let on = !menu.installed;
        let copy = if menu.platform.is_some() {
            trf(
                "Adds “New tarcsweb session here” and “Continue last tarcsweb session here” to {where}.",
                &[("where", &menu.r#where)],
            )
        } else {
            tr("Not available on this desktop. It works in Dolphin, GNOME Files, Windows Explorer (with tarcsweb in WSL) and Finder.").to_owned()
        };
        let toggle = self.appearance_switch(
            app,
            "Add to the folder menu",
            copy,
            wanted.unwrap_or(menu.installed),
            enabled && menu.platform.is_some() && menu.error.is_none() && wanted.is_none(),
            {
                let view = view.clone();
                move |app, _, cx| {
                    app.panel_ui.integrations.result = None;
                    cx.defer({
                        let view = view.clone();
                        move |cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.folder_wanted = Some(on);
                                cx.notify();
                            });
                        }
                    });
                }
            },
        );
        card(app).child(toggle)
            .children(menu.note.as_ref().map(|note| hint(app, note.clone())))
            .when(menu.partial && wanted.is_none(), |card| card.child(hint(app,
                tr("Some items are missing or out of date. Turn this off and on again to restore them."))))
            .children(menu.error.as_ref().map(|error| hint(app, error.clone()).text_color(p.red)))
            .children(wanted.map(|on| {
                let desktop = self.desktop.downgrade();
                div().flex().flex_col().gap(px(8.)).p(px(10.)).rounded(px(10.)).bg(p.soft)
                    .child(hint(app, if on { tr("This creates:") } else { tr("This removes, where tarcsweb made them:") }))
                    .child(div().font_family(CODE_FONT).text_size(px(13.)).p(px(8.)).rounded(px(8.))
                        .bg(p.surface).children(menu.entries.iter().map(|path| {
                            let color = if on { p.appearance.color("--green").unwrap_or(p.ink) } else { p.red };
                            div().text_color(color).child(format!("{} {}", if on { "+" } else { "−" }, tilde(app, path)))
                        })))
                    .child(div().flex().gap(px(8.))
                        .child(Button::new("apply-folder-menu").cursor_pointer().primary().h(px(34.))
                            .label(if on { tr("Add items") } else { tr("Remove items") }).disabled(!enabled)
                            .on_click(move |_, _, cx| {
                                let _ = desktop.update(cx, |app, cx| {
                                    let req = format!("gpui-{:016x}", rand::random::<u64>());
                                    app.apply_integration(ClientMessage::FolderMenuSet { on, req: req.clone() }, req, cx);
                                });
                            }))
                        .child(Button::new("cancel-folder-menu").cursor_pointer().ghost().h(px(34.)).label(tr("Cancel")).disabled(!enabled)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.folder_wanted = None;
                                    cx.notify();
                                });
                            })))
            }))
            .children(state.result.as_ref().map(|result| hint(app, result.clone()).text_color(p.red)))
    }
}
