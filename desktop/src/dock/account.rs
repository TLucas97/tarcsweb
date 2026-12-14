use super::basename;
use crate::{
    i18n::{tr, trf},
    protocol::{ClaudeAccountView, pairing::OpenAccount},
    shell::Desktop,
    theme::dialog as kit,
};
use gpui::{
    AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled, WeakEntity,
    Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Selectable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
};

impl Desktop {
    fn folder_account(&self, cwd: &str, infer_from_sessions: bool) -> Option<&ClaudeAccountView> {
        let expanded;
        let path = if cwd == "~" {
            self.store.home.as_str()
        } else if let Some(suffix) = cwd.strip_prefix("~/") {
            expanded = format!("{}/{suffix}", self.store.home);
            &expanded
        } else {
            cwd
        };
        let id = self
            .store
            .accounts
            .iter()
            .flat_map(|account| account.folders.iter().map(move |folder| (account, folder)))
            .filter(|(_, folder)| std::path::Path::new(path).starts_with(folder))
            .max_by_key(|(_, folder)| folder.len())
            .map(|(account, _)| account.id.as_str())
            .or_else(|| {
                if !infer_from_sessions {
                    return None;
                }
                self.store
                    .roster
                    .iter()
                    .map(|row| (&row.cwd, row.account_id.as_deref()))
                    .chain(
                        self.store
                            .past
                            .iter()
                            .map(|row| (&row.cwd, row.account_id.as_deref())),
                    )
                    .find_map(|(folder, account)| {
                        account.filter(|id| folder == path && *id != "main")
                    })
            })?;
        self.store
            .accounts
            .iter()
            .find(|account| account.id == id && id != "main")
    }

    pub(crate) fn linked_account_id<'a>(&'a self, folder: &str, account: Option<&'a str>) -> &'a str {
        account.or_else(|| self.folder_account(folder, false).map(|account| account.id.as_str()))
            .unwrap_or("main")
    }

    pub(crate) fn linked_account_label<'a>(&'a self, id: &'a str) -> &'a str {
        let name = self.store.accounts.iter().find(|account| account.id == id)
            .map_or(if id == "main" { "Personal" } else { id }, |account| account.name.as_str());
        crate::panels::pairing::account_label(Some(id), Some(name)).unwrap_or(name)
    }

    pub(crate) fn open_folder(&mut self, cwd: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.stress.is_some() {
            return;
        }
        let Some(owner) = self
            .folder_account(&cwd, true)
            .map(|account| account.name.clone())
        else {
            self.request_open_folder(cwd, None);
            return;
        };
        let main = self
            .store
            .accounts
            .iter()
            .find(|account| account.id == "main")
            .map_or("Personal", |account| account.name.as_str());
        let main = if main == "Personal" {
            tr("Personal")
        } else {
            main
        }
        .to_owned();
        let p = self.palette;
        let desktop = cx.entity().downgrade();
        let view = cx.new(|cx| AccountDialog {
            desktop,
            cwd,
            owner,
            main,
            pick_main: false,
            focus: cx.focus_handle(),
            initial: true,
        });
        window.open_dialog(cx, move |dialog, window, cx| {
            let confirm = view.downgrade();
            kit::compact_frame(dialog, 460., p, window, cx)
                .overlay_closable(false)
                .on_ok(move |_, _, cx| {
                    confirm
                        .update(cx, |view, cx| view.submit(cx))
                        .unwrap_or(false)
                })
                .child(view.clone())
        });
    }
}

struct AccountDialog {
    desktop: WeakEntity<Desktop>,
    cwd: String,
    owner: String,
    main: String,
    pick_main: bool,
    focus: gpui::FocusHandle,
    initial: bool,
}

impl AccountDialog {
    fn submit(&self, cx: &mut gpui::App) -> bool {
        self.desktop
            .update(cx, |app, cx| {
                app.request_open_folder(
                    self.cwd.clone(),
                    self.pick_main.then_some(OpenAccount::Main),
                );
                cx.notify();
            })
            .is_ok()
    }
}

impl Render for AccountDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(desktop) = self.desktop.upgrade() else {
            return div();
        };
        let p = desktop.read(cx).palette;
        if std::mem::take(&mut self.initial) {
            self.focus.focus(window, cx);
        }
        let choices = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(p.soft)
            .children([(false, &self.owner), (true, &self.main)].into_iter().map(
                |(main, name)| {
                    Button::new(("new-session-account", usize::from(main)))
                        .ghost()
                        .cursor_pointer()
                        .h(px(28.))
                        .px(px(12.))
                        .rounded(px(6.))
                        .selected(self.pick_main == main)
                        .label(SharedString::from(name.clone()))
                        .text_color(if self.pick_main == main {
                            p.ink
                        } else {
                            p.muted
                        })
                        .when(self.pick_main == main, |button| button.bg(p.surface))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.pick_main = main;
                            cx.notify();
                        }))
                },
            ));
        kit::compact_body(
            trf(
                "New session in {folder}",
                &[("folder", &basename(&self.cwd))],
            ),
            None,
            p,
        )
        .child(kit::labeled(tr("Account"), div().flex().child(choices), p))
        .child(
            kit::actions()
                .child(div().flex_none().child(kit::cancel_button(tr("Cancel"), p)))
                .child(
                    kit::primary_button("open-new-session", tr("Open"), p, cx)
                        .track_focus(&self.focus)
                        .on_click(cx.listener(|view, _, window, cx| {
                            if view.submit(cx) {
                                window.close_dialog(cx);
                            }
                        })),
                ),
        )
    }
}
