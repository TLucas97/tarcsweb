use super::settings::effort_name;
use crate::{
    dock::{basename, chrome_icon, folder_path},
    i18n::tr,
    panels::pairing::{can_control, pair_icon},
    protocol::{ClientMessage, pairing::{PairOpen, PairOpenOptions}},
    shell::Desktop,
    theme::{TypeRole, dialog as kit},
};
use gpui::{
    Anchor, Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    popover::{Popover, PopoverState},
    switch::Switch,
};
use gpui_kit_assets::IconName;

impl Desktop {
    pub(super) fn composer_linked_session(&self, cx: &Context<Self>) -> Option<Popover> {
        let _ = self.store.selected().filter(|session| can_control(session))?;
        Some(self.linked_session_popover(
            "composer-linked-popover",
            Button::new("composer-linked").ghost().cursor_pointer().flex_none()
                .size(gpui::px(28.)).p_0().rounded(px(7.)).text_color(self.palette.muted)
                .child(pair_icon()).accessibility_label(tr("New linked session"))
                .tooltip(tr("New linked session")),
            None,
            Anchor::BottomLeft,
            cx,
        ))
    }

    pub(crate) fn linked_session_popover(
        &self,
        id: impl Into<ElementId>,
        trigger: Button,
        draft: Option<(&str, &PairOpen)>,
        anchor: Anchor,
        cx: &Context<Self>,
    ) -> Popover {
        Self::linked_popup(id, trigger, draft, anchor, cx.weak_entity())
    }

    pub(crate) fn linked_popup(
        id: impl Into<ElementId>,
        trigger: Button,
        draft: Option<(&str, &PairOpen)>,
        anchor: Anchor,
        desktop: WeakEntity<Self>,
    ) -> Popover {
        let draft = draft.map(|(id, open)| (id.to_owned(), open.clone()));
        let opening = desktop.clone();
        Popover::new(id).trigger(trigger).anchor(anchor).offset(px(6.))
            .on_open_change(move |open, _, cx| {
                if *open {
                    let _ = opening.update(cx, |app, _| {
                        if let Some(session) = app.store.selected() {
                            app.load_model_catalog(session.provider.clone());
                        }
                    });
                }
            })
            .content(move |_, window, cx| {
                let Some(app) = desktop.upgrade() else { return div().into_any_element(); };
                let view = app.read(cx);
                let Some(session) = view.store.selected().filter(|session| can_control(session)) else {
                    return div().into_any_element();
                };
                let (model, effort, _) = view.displayed_composer_model()
                    .unwrap_or((&session.model, &session.effort, false));
                let (draft_id, open) = match &draft {
                    Some((id, open)) => (Some(id.clone()), PairOpenOptions {
                        folder: open.folder.clone(), model: open.model.clone(),
                        effort: open.effort.clone(), worktree: open.worktree, account: open.account.clone(),
                    }),
                    None => (None, PairOpenOptions {
                        folder: folder_path(session).to_owned(), model: model.to_owned(),
                        effort: effort_name(effort).to_owned(), worktree: false, account: None,
                    }),
                };
                let id = session.id.clone();
                let popup = cx.weak_entity();
                let key = SharedString::from(format!("linked-session:{id}:{}", draft_id.as_deref().unwrap_or_default()));
                window.use_keyed_state(key, cx, |_, cx| {
                    cx.observe(&app, |_, _, cx| cx.notify()).detach();
                    LinkedSessionForm { desktop: desktop.clone(), popup, session: id, draft_id, open, choice: None }
                }).into_any_element()
            })
    }
}

struct LinkedSessionForm {
    desktop: WeakEntity<Desktop>,
    popup: WeakEntity<PopoverState>,
    session: String,
    draft_id: Option<String>,
    open: PairOpenOptions,
    choice: Option<Choice>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Folder,
    Model,
    Account,
}

impl LinkedSessionForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sent = self.desktop.update(cx, |app, cx| {
            if !app.can_write() || !app.is_selected(&self.session)
                || !app.store.selected().is_some_and(can_control)
            {
                return false;
            }
            let mut open = self.open.clone();
            if app.store.accounts.iter().any(|account| account.id != "main") {
                open.account = Some(app.linked_account_id(&open.folder, open.account.as_deref()).to_owned());
            }
            if let Some(id) = &self.draft_id {
                return app.retarget_pair_draft(&self.session, id, None, Some(open));
            }
            let text = app.composer.read(cx).value().to_string();
            if !app.request(ClientMessage::PairOpenRequest {
                session_id: self.session.clone(), open, text,
            }) {
                return false;
            }
            app.composer.update(cx, |editor, cx| editor.set_value("", window, cx));
            app.sync_composer_edit_text(cx);
            app.flush_composer_draft(cx);
            cx.notify();
            true
        }).unwrap_or(false);
        if sent {
            let _ = self.popup.update(cx, |popup, cx| popup.dismiss(window, cx));
        }
    }
}

impl Render for LinkedSessionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(desktop) = self.desktop.upgrade() else { return div(); };
        let app = desktop.read(cx);
        let Some(session) = app.store.selected().filter(|session| session.id == self.session) else { return div(); };
        let p = app.palette;
        let meta = app.text_scale.size(TypeRole::Meta);
        let mut folders = vec![folder_path(session).to_owned()];
        for row in &app.store.roster {
            let path = folder_path(row);
            if !folders.iter().any(|folder| folder == path) {
                folders.push(path.to_owned());
            }
        }
        if !folders.contains(&self.open.folder) {
            folders.push(self.open.folder.clone());
        }
        let folder = self.open.folder.clone();
        let model = self.open.model.clone();
        let effort = self.open.effort.clone();
        let owner = app.linked_account_id(&folder, None);
        let active_account = app.linked_account_id(&folder, self.open.account.as_deref());
        let accounts: Vec<_> = std::iter::once("main")
            .chain(app.store.accounts.iter().filter(|account| account.id != "main").map(|account| account.id.as_str()))
            .collect();
        let (catalog, loading) = app.model_catalog(&session.provider, "");
        let mut models: Vec<_> = catalog.map(|item| {
            let id = if item.matches(&model) { model.clone() } else { item.id.clone() };
            let efforts = app.model_efforts(&session.provider, &item.id)
                .iter().map(|effort| effort_name(effort).to_owned()).collect::<Vec<_>>();
            (id, item.name.clone(), efforts)
        }).collect();
        if !models.iter().any(|(id, _, _)| id == &model) {
            models.insert(0, (model.clone(), super::label_model(&model), vec![effort.clone()]));
        }
        let chip = |id, field, label: String, choice| {
            let open = self.choice == Some(choice);
            Button::new(id).ghost().cursor_pointer()
                .h(px(26.)).max_w(px(205.)).px(px(7.)).rounded(px(6.))
                .border_1().border_color(p.line).text_size(meta).text_color(p.ink)
                .accessibility_label(format!("{}, {label}", tr(field)))
                .child(div().min_w_0().truncate().child(label))
                .child(chrome_icon(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(px(11.)))
                .on_click(cx.listener(move |form, _, _, cx| {
                    form.choice = (!open).then_some(choice);
                    cx.notify();
                }))
        };
        let row = |label| div().flex().items_center().justify_between().gap(px(8.))
            .child(div().text_color(p.muted).text_size(meta).child(tr(label)));
        let options = |id| div().id(id).max_h(px(156.)).overflow_y_scroll()
            .p(px(4.)).rounded(px(6.)).border_1().border_color(p.line);
        let option = |id, label: String, checked| Button::new(id).ghost().cursor_pointer()
            .w_full().justify_start().h(px(27.)).px(px(6.)).text_size(meta).text_color(p.ink)
            .label(label).toggled(checked)
            .when(checked, |button| button.bg(p.soft).child(chrome_icon(IconName::Check).size(px(11.))));
        let label = if self.draft_id.is_some() { "Change destination" } else { "Open with the draft" };
        div().w(px(296.)).flex().flex_col().gap(px(8.))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(tr("New linked session")))
            .child(row("Folder").child(chip("linked-folder", "Folder", basename(&folder).to_owned(), Choice::Folder)
                .tooltip(folder.clone())))
            .when(self.choice == Some(Choice::Folder), |popup| popup.child(
                options("linked-folder-options").children(folders.into_iter().enumerate().map(|(index, path)| {
                    option(("linked-folder-option", index), path.clone(), path == folder)
                        .on_click(cx.listener(move |form, _, _, cx| {
                            form.open.folder.clone_from(&path);
                            form.choice = None;
                            cx.notify();
                        }))
                })),
            ))
            .child(row("Model").child(chip(
                "linked-model", "Model", format!("{} · {effort}", super::label_model(&model)), Choice::Model,
            )))
            .when(self.choice == Some(Choice::Model), |popup| {
                let entries = models.into_iter().flat_map(|(id, title, efforts)| {
                    efforts.into_iter().map(move |level| (id.clone(), format!("{title} · {level}"), level))
                });
                popup.child(options("linked-model-options")
                    .children(entries.enumerate().map(|(index, (id, label, level))| {
                        option(("linked-model-option", index), label, id == model && level == effort)
                            .on_click(cx.listener(move |form, _, _, cx| {
                                form.open.model.clone_from(&id);
                                form.open.effort.clone_from(&level);
                                form.choice = None;
                                cx.notify();
                            }))
                    }))
                    .children(loading.map(|note| div().p(px(6.)).text_color(p.muted).text_size(meta).child(note))))
            })
            .when(accounts.len() > 1, |popup| {
                popup.child(row("Account").child(chip(
                    "linked-account", "Account", app.linked_account_label(active_account).to_owned(), Choice::Account,
                )))
                .when(self.choice == Some(Choice::Account), |popup| popup.child(
                    options("linked-account-options").children(accounts.into_iter().enumerate().map(|(index, id)| {
                        let account = (id != owner).then(|| id.to_owned());
                        option(("linked-account-option", index), app.linked_account_label(id).to_owned(), id == active_account)
                            .on_click(cx.listener(move |form, _, _, cx| {
                                form.open.account.clone_from(&account);
                                form.choice = None;
                                cx.notify();
                            }))
                    })),
                ))
            })
            .child(row("Own worktree").child(Switch::new("linked-worktree")
                .small().color(p.accent).accessibility_label(tr("Own worktree"))
                .checked(self.open.worktree).on_change(cx.listener(|form, on, _, cx| {
                    form.open.worktree = *on;
                    cx.notify();
                }))))
            .child(kit::actions().child(kit::primary_button("linked-session-submit", tr(label), p, cx)
                .disabled(!app.can_write())
                .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)))))
    }
}
