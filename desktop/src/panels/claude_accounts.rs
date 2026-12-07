// The Claude accounts in Settings › Account: rows that open in place, and the form that adds one.
use crate::i18n::{tr, trf};
use crate::{
    protocol::{ClaudeAccountPatch, ClaudeAccountView, ClaudeSharing, ClientMessage, LoginState, LoginStateState},
    shell::Desktop,
    theme::{CODE_FONT, dialog::{self as kit, KitDisabled as _}},
};
use gpui::{
    AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};

use super::settings::{SettingsDialog, panes::{hint, tilde}};

const FOLDER: &str = "M1.8 4.2c0-.7.5-1.2 1.2-1.2h3l1.5 1.6h5.5c.7 0 1.2.5 1.2 1.2v6.2c0 .7-.5 1.2-1.2 1.2H3c-.7 0-1.2-.5-1.2-1.2z";
const PLUS: &str = "M7 2.5v9M2.5 7h9";
const CROSS: &str = "M3 3l8 8M11 3l-8 8";
const CHECK: &str = "M2.5 6.2l2.3 2.3 4.7-5";
pub(crate) const PERSON: &str = "M7 6.6a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8zM2.6 12.2c.5-2.4 2.2-3.8 4.4-3.8s3.9 1.4 4.4 3.8";

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    SignOut,
    Remove,
}

#[derive(Default)]
struct Draft {
    folders: Vec<String>,
    error: Option<&'static str>,
    // The ids that existed on submit, so the new account is the one not among them.
    known: Option<Vec<String>>,
}

pub(super) struct AccountsUi {
    open: Option<String>,
    // The account whose name the field holds.
    named: Option<String>,
    name: Entity<InputState>,
    code: Entity<InputState>,
    draft: Option<Draft>,
    draft_name: Entity<InputState>,
    ask: Option<Ask>,
    error: Option<&'static str>,
    capture_open: bool,
}

// Main keeps its stock name until the user changes it, so that one follows the language.
pub(crate) fn account_name(id: &str, name: &str) -> String {
    if id == "main" && name == "Personal" { tr("Personal").to_owned() } else { name.to_owned() }
}

fn signing(login: Option<&LoginState>) -> bool {
    login.is_some_and(|login| {
        matches!(login.state, LoginStateState::Starting | LoginStateState::Waiting | LoginStateState::Verifying)
    })
}

impl AccountsUi {
    pub(super) fn new(open: Option<String>, window: &mut Window, cx: &mut Context<SettingsDialog>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let code = cx.new(|cx| InputState::new(window, cx));
        let draft_name = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Work")));
        cx.subscribe_in(&name, window, |view, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                view.rename_account(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&code, window, |view, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.submit_account_code(window, cx);
            }
            view.accounts_ui.error = None;
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&draft_name, window, |view, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => view.submit_account(window, cx),
            InputEvent::Change => {
                if let Some(draft) = &mut view.accounts_ui.draft {
                    draft.error = None;
                }
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let capture = std::env::var("TARCSWEB_GPUI_OPEN").ok();
        let draft = (capture.as_deref() == Some("settings:account:add")).then(Draft::default);
        Self { open, named: None, name, code, draft, draft_name, ask: None, error: None, capture_open: capture.as_deref() == Some("settings:account:open") }
    }

    pub(super) fn reset(&mut self) {
        (self.open, self.named, self.draft, self.ask, self.error) = (None, None, None, None, None);
    }
}

impl SettingsDialog {
    // Runs before each paint: picks up an account the server just made, and fills the open row's name.
    pub(super) fn sync_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.desktop.read(cx);
        let Some(accounts) = app.panel_ui.accounts.as_ref() else { return };
        if std::mem::take(&mut self.accounts_ui.capture_open) {
            self.accounts_ui.open = accounts.get(1).map(|account| account.id.clone());
        }
        let made = self.accounts_ui.draft.as_ref().and_then(|draft| draft.known.as_ref()).and_then(|known| {
            accounts.iter().find(|account| !known.contains(&account.id)).map(|account| account.id.clone())
        });
        let target = made.as_ref().or(self.accounts_ui.open.as_ref());
        let name = target
            .and_then(|id| accounts.iter().find(|account| &account.id == id))
            .map(|account| (account.id.clone(), account_name(&account.id, &account.name)));
        if let Some(id) = made {
            self.accounts_ui.draft = None;
            self.accounts_ui.open = Some(id.clone());
            let view = cx.weak_entity();
            window.defer(cx, move |_, cx| {
                let _ = view.update(cx, |view, cx| view.account_request(ClientMessage::ClaudeAccountLoginStart { account_id: id }, cx));
            });
        }
        if let Some((id, name)) = name
            && self.accounts_ui.named.as_ref() != Some(&id)
        {
            self.accounts_ui.named = Some(id);
            self.accounts_ui.name.update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }

    fn account_request(&mut self, message: ClientMessage, cx: &mut Context<Self>) -> bool {
        self.desktop.update(cx, |app, cx| {
            cx.notify();
            app.stress.is_none() && app.request(message)
        })
    }

    fn edit_account(&mut self, account_id: String, patch: ClaudeAccountPatch, cx: &mut Context<Self>) {
        self.account_request(ClientMessage::ClaudeAccountEdit { account_id, patch }, cx);
    }

    fn rename_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.accounts_ui.named.clone() else { return };
        let app = self.desktop.read(cx);
        let Some(account) = app.panel_ui.accounts.iter().flatten().find(|account| account.id == id) else { return };
        let current = account_name(&account.id, &account.name);
        let next = self.accounts_ui.name.read(cx).value().trim().to_owned();
        if next.is_empty() {
            self.accounts_ui.name.update(cx, |input, cx| input.set_value(current, window, cx));
        } else if next != current {
            self.edit_account(id, ClaudeAccountPatch { name: Some(next.chars().take(100).collect()), ..Default::default() }, cx);
        }
    }

    fn submit_account_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.desktop.read(cx);
        // One sign-in form shows at a time: the open row's, else the first account still signing in.
        let Some(account_id) = self.signing_account(app) else { return };
        if app.panel_ui.account_logins.get(&account_id).is_none_or(|login| login.state != LoginStateState::Waiting) {
            return;
        }
        let code = self.accounts_ui.code.read(cx).value().trim().to_owned();
        if code.is_empty() {
            self.accounts_ui.error = Some("Paste the code first");
            cx.notify();
        } else if self.account_request(ClientMessage::ClaudeAccountLoginCode { account_id, code }, cx) {
            self.accounts_ui.code.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn signing_account(&self, app: &Desktop) -> Option<String> {
        let busy = |id: &String| signing(app.panel_ui.account_logins.get(id));
        self.accounts_ui.open.clone().filter(busy).or_else(|| {
            app.panel_ui.accounts.iter().flatten().map(|account| account.id.clone()).find(busy)
        })
    }

    fn submit_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.accounts_ui.draft_name.read(cx).value().trim().chars().take(100).collect::<String>();
        let known = self.desktop.read(cx).panel_ui.accounts.iter().flatten().map(|account| account.id.clone()).collect();
        let Some(draft) = &mut self.accounts_ui.draft else { return };
        if draft.known.is_some() {
            return;
        }
        cx.notify();
        if name.is_empty() {
            draft.error = Some("Enter a name");
            self.accounts_ui.draft_name.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        if draft.folders.is_empty() {
            draft.error = Some("Add a folder");
            return;
        }
        draft.known = Some(known);
        let folders = draft.folders.clone();
        self.account_request(ClientMessage::ClaudeAccountCreate { name, folders }, cx);
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(6)).await;
            let _ = view.update(cx, |view, cx| {
                if let Some(draft) = &mut view.accounts_ui.draft && draft.known.take().is_some() {
                    draft.error = Some("The account was not added. Check the folder and try again.");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // owner is None for the account being added.
    fn set_account_folders(&mut self, owner: Option<String>, change: impl FnOnce(&mut Vec<String>), cx: &mut Context<Self>) {
        if let Some(id) = owner {
            let app = self.desktop.read(cx);
            let Some(account) = app.panel_ui.accounts.iter().flatten().find(|account| account.id == id) else { return };
            let mut folders = account.folders.clone();
            change(&mut folders);
            self.edit_account(id, ClaudeAccountPatch { folders: Some(folders), ..Default::default() }, cx);
        } else if let Some(draft) = &mut self.accounts_ui.draft {
            change(&mut draft.folders);
            draft.error = None;
            cx.notify();
        }
    }

    fn pick_account_folder(&mut self, owner: Option<String>, window: &Window, cx: &mut Context<Self>) {
        let chooser = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Add folder").into()),
        });
        cx.spawn_in(window, async move |weak, cx| {
            let Ok(result) = chooser.await else { return };
            let _ = cx.update(|_, cx| {
                let _ = weak.update(cx, |view, cx| match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first().and_then(|path| path.to_str()).map(str::to_owned) {
                            view.set_account_folders(owner, |folders| if !folders.contains(&path) { folders.push(path) }, cx);
                        }
                    }
                    Err(_) => view.desktop.update(cx, |app, cx| {
                        app.store.notice = Some(tr("The folder picker could not open.").into());
                        cx.notify();
                    }),
                    Ok(None) => {}
                });
            });
        })
        .detach();
    }

    pub(super) fn claude_accounts(&self, app: &Desktop, accounts: &[ClaudeAccountView], window: &Window, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let enabled = app.store.connected() && app.stress.is_none();
        let main = accounts.first().map(|account| account_name(&account.id, &account.name)).unwrap_or_default();
        let mut list = div().flex().flex_col().rounded(px(12.)).border_1().border_color(p.line).bg(p.surface).overflow_hidden();
        let form_for = self.signing_account(app);
        for (index, account) in accounts.iter().enumerate() {
            let login = app.panel_ui.account_logins.get(&account.id);
            let busy = signing(login);
            let open = busy || self.accounts_ui.open.as_ref() == Some(&account.id);
            let idle_error = login.filter(|_| !busy).and_then(|login| login.error.clone());
            list = list.child(
                div().flex().flex_col()
                    .when(index > 0, |item| item.border_t_1().border_color(p.line))
                    .child(self.account_head(app, account, open, busy, enabled, cx))
                    .when(busy && form_for.as_ref() == Some(&account.id), |item| {
                        item.children(login.map(|login| self.account_login(app, account, login, enabled, window, cx)))
                    })
                    .when(open && !busy, |item| item.child(self.account_body(app, account, &main, enabled, window, cx)))
                    .children(idle_error.map(|error| {
                        div().id(SharedString::from(format!("account-error-{}", account.id))).role(Role::Status)
                            .px(px(16.)).pb(px(12.)).text_size(px(13.)).text_color(p.red).child(error)
                    })),
            );
        }
        list.child(div().border_t_1().border_color(p.line).child(match &self.accounts_ui.draft {
            Some(draft) => self.account_draft(app, draft, enabled, window, cx).into_any_element(),
            None => Button::new("account-add").cursor_pointer().ghost().w_full().h(px(50.)).px(px(16.)).rounded(px(0.))
                .disabled(!enabled)
                .child(div().w_full().flex().items_center().gap(px(10.)).text_size(px(14.)).text_color(p.muted)
                    .child(crate::dock::path_icon(14, PLUS).size(px(14.)))
                    .child(tr("Add account")))
                .accessibility_label(tr("Add account"))
                .on_click(cx.listener(|view, _, window, cx| {
                    view.accounts_ui.reset();
                    view.accounts_ui.draft = Some(Draft::default());
                    view.accounts_ui.draft_name.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                        input.focus(window, cx);
                    });
                    cx.notify();
                }))
                .into_any_element(),
        }))
    }

    fn account_head(&self, app: &Desktop, account: &ClaudeAccountView, open: bool, busy: bool, enabled: bool, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let name = account_name(&account.id, &account.name);
        let about = match account.folders.as_slice() {
            [first, rest @ ..] => {
                let more = if rest.is_empty() { String::new() } else { format!(" +{}", rest.len()) };
                format!("{}{more}", tilde(app, first))
            }
            [] if account.logged_in == Some(false) => tr("Signed out").to_owned(),
            [] => who(account),
        };
        let id = account.id.clone();
        let sign_in = account.id.clone();
        div().flex().items_center()
            .child(div().flex_1().min_w_0().child(
                div().id(SharedString::from(format!("account-{}", account.id))).role(Role::Button)
                    .aria_label(name.clone()).aria_description(about.clone()).aria_expanded(open)
                    .focusable().tab_stop(true).cursor_pointer()
                    .w_full().h(px(62.)).px(px(16.)).flex().items_center()
                    .hover(|row| row.bg(p.ink.opacity(0.03))).focus_visible(|row| row.bg(p.soft))
                    .child(div().w_full().min_w_0().flex().items_center().gap(px(12.))
                        .child(div().flex_1().min_w_0().flex().flex_col().items_start().gap(px(1.))
                            .child(div().max_w_full().truncate().text_size(px(15.)).line_height(px(21.)).text_color(p.ink)
                                .font_weight(gpui::FontWeight::MEDIUM).child(name))
                            .child(div().max_w_full().min_w_0().flex().items_center().gap(px(6.)).text_size(px(13.)).line_height(px(19.)).text_color(p.muted)
                                .font_weight(gpui::FontWeight::NORMAL)
                                .when(!account.folders.is_empty(), |row| row.child(crate::dock::path_icon(16, FOLDER).size(px(13.))))
                                .child(div().min_w_0().truncate().child(about))))
                        .child(crate::dock::path_icon(12, if open { "M3 7.5 6 4.5l3 3" } else { "M3 4.5 6 7.5l3-3" }).size(px(12.)).text_color(p.muted)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let same = view.accounts_ui.open.as_ref() == Some(&id);
                        view.accounts_ui.reset();
                        view.accounts_ui.open = (!same).then(|| id.clone());
                        cx.notify();
                    })),
            ))
            .when(account.logged_in == Some(false) && !busy, |head| {
                head.child(div().pr(px(16.)).child(
                    kit::primary_button(SharedString::from(format!("account-sign-in-{}", account.id)), tr("Sign in"), p, cx)
                        .h(px(30.)).px(px(12.)).kit_disabled(!enabled)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.account_request(ClientMessage::ClaudeAccountLoginStart { account_id: sign_in.clone() }, cx);
                        })),
                ))
            })
    }

    fn account_login(&self, app: &Desktop, account: &ClaudeAccountView, login: &LoginState, enabled: bool, window: &Window, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let starting = login.state == LoginStateState::Starting;
        let verifying = login.state == LoginStateState::Verifying;
        let name = account_name(&account.id, &account.name);
        let error = self.accounts_ui.error.map(|error| tr(error).to_owned()).or_else(|| login.error.clone());
        let cancel = account.id.clone();
        let label = tr("Code from the sign-in page");
        let code = &self.accounts_ui.code;
        body().gap(px(12.))
            .child(div().flex().items_center().justify_between().gap(px(10.))
                .child(div().min_w_0().truncate().text_size(px(15.)).font_weight(gpui::FontWeight::MEDIUM)
                    .child(if starting { tr("Opening sign-in…").to_owned() } else { trf("Sign in to {name}", &[("name", &name)]) }))
                .child(quiet_button("account-login-cancel", tr("Cancel"), p.muted).disabled(!enabled)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.account_request(ClientMessage::ClaudeAccountLoginCancel { account_id: cancel.clone() }, cx);
                    }))))
            .when(!starting, |form| {
                form.children(login.url.clone().filter(|url| url.starts_with("https://")).map(|url| {
                    div().flex().child(Button::new("account-login-url").cursor_pointer().small().link()
                        .label(tr("Open sign-in page")).on_click(move |_, _, cx| cx.open_url(&url)))
                }))
                .child(kit::labeled(label, div().flex().items_center().gap(px(8.))
                    .child(div().flex_1().min_w_0().font_family(CODE_FONT).child(if verifying {
                        // The kit field has no disabled option.
                        div().h(px(34.)).px(px(10.)).rounded(px(8.)).bg(p.soft).flex().items_center()
                            .child(Input::new(code).appearance(false).disabled(true).p_0().w_full().text_size(px(14.)).aria_label(label))
                    } else {
                        kit::field(code, label, error.is_some(), p, window, cx)
                    }))
                    .child(kit::primary_button("account-login-code", if verifying { tr("Checking…") } else { tr("Continue") }, p, cx)
                        .min_w(px(112.)).kit_disabled(!enabled || verifying)
                        .on_click(cx.listener(|view, _, window, cx| view.submit_account_code(window, cx)))), p))
            })
            .children(error.map(|error| alert("account-login-error", error, p.red)))
    }

    fn account_body(&self, app: &Desktop, account: &ClaudeAccountView, main: &str, enabled: bool, window: &Window, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let extra = account.id != "main";
        let name = account_name(&account.id, &account.name);
        let id = account.id.clone();
        let sharing = &account.sharing;
        let shared: [(&'static str, bool, fn(&mut ClaudeSharing)); 5] = [
            ("Instructions", sharing.instructions, |s| s.instructions = !s.instructions),
            ("Skills", sharing.skills, |s| s.skills = !s.skills),
            ("Agents", sharing.agents_commands, |s| s.agents_commands = !s.agents_commands),
            ("Hooks", sharing.hooks, |s| s.hooks = !s.hooks),
            ("Tools", sharing.mcp, |s| s.mcp = !s.mcp),
        ];
        let pills = shared.map(|(label, on, flip)| {
            let id = account.id.clone();
            let mut next = sharing.clone();
            flip(&mut next);
            let edge = if on { p.appearance.color("--coral-soft").unwrap_or(p.accent) } else { p.line };
            div().id(SharedString::from(format!("account-share-{label}"))).role(Role::Button)
                .aria_label(tr(label))
                .aria_toggled(if on { gpui::accesskit::Toggled::True } else { gpui::accesskit::Toggled::False })
                .focusable().tab_stop(true).when(enabled, |pill| pill.cursor_pointer())
                .h(px(32.)).px(px(11.)).rounded_full().border_1().border_color(edge)
                .flex().items_center().gap(px(7.)).text_size(px(14.))
                .text_color(if on { p.accent_text } else { p.muted })
                .when(on, |pill| pill.bg(p.appearance.color("--coral-wash").unwrap_or(p.selection)))
                .when(!on, |pill| pill.hover(|pill| pill.bg(p.soft)))
                .focus_visible(|pill| pill.border_color(p.accent))
                .child(crate::dock::path_icon(12, CHECK).size(px(12.)).when(!on, |icon| icon.text_color(p.muted.opacity(0.35))))
                .child(tr(label))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_account(id.clone(), ClaudeAccountPatch { sharing: Some(next.clone()), ..Default::default() }, cx);
                }))
        });
        let stay = id.clone();
        body().gap(px(18.))
            .child(kit::labeled(tr("Name"), kit::field(&self.accounts_ui.name, tr("Name"), false, p, window, cx), p))
            .when(extra, |body| {
                body.child(self.account_folders(app, Some(id.clone()), &account.folders, enabled, cx))
                    .child(self.appearance_switch(app, "Ask before leaving these folders", "", account.stay_inside, enabled, move |app, on, cx| {
                        app.request(ClientMessage::ClaudeAccountEdit {
                            account_id: stay.clone(),
                            patch: ClaudeAccountPatch { stay_inside: Some(on), ..Default::default() },
                        });
                        cx.notify();
                    }))
                    .child(kit::labeled(trf("Shared from {name}", &[("name", &main)]), div().flex().flex_wrap().gap(px(6.)).children(pills), p))
            })
            .child(div().flex().flex_col().gap(px(7.))
                .when(account.logged_in == Some(true), |foot| foot.child(hint(app, who(account))))
                .child(match self.accounts_ui.ask {
                    Some(ask) => self.account_ask(app, ask, account.id.clone(), &name, cx),
                    None => div().flex().items_center().gap(px(6.)).ml(px(-10.))
                        .when(account.logged_in == Some(true), |row| {
                            row.child(quiet_button("account-sign-out", tr("Sign out"), p.muted).disabled(!enabled)
                                .on_click(cx.listener(|view, _, window, cx| view.ask_account(Ask::SignOut, window, cx))))
                        })
                        .when(extra, |row| {
                            row.child(quiet_button("account-remove", tr("Remove account"), p.red).disabled(!enabled)
                                .on_click(cx.listener(|view, _, window, cx| view.ask_account(Ask::Remove, window, cx))))
                        }),
                })
                .children(self.accounts_ui.error.map(|error| alert("account-error", tr(error).to_owned(), p.red))))
    }

    fn ask_account(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        self.accounts_ui.ask = Some(ask);
        self.accounts_ui.error = None;
        self.sign_out_cancel.focus(window, cx);
        cx.notify();
    }

    fn account_ask(&self, app: &Desktop, ask: Ask, account_id: String, name: &str, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let (question, action) = match ask {
            Ask::SignOut => (trf("Sign out of “{name}”?", &[("name", &name)]), tr("Sign out")),
            Ask::Remove => (trf("Remove “{name}”?", &[("name", &name)]), tr("Remove account")),
        };
        div().flex().items_center().gap(px(10.)).p(px(10.)).rounded(px(10.))
            .bg(p.appearance.color("--redT").unwrap_or(p.red.opacity(0.12)))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).text_size(px(14.)).child(question)
                .when(ask == Ask::SignOut && account_id == "main", |text| {
                    text.child(hint(app, trf("This also signs out the {cli} CLI.", &[("cli", &"claude")])))
                }))
            .child(kit::danger_button("account-ask-ok", action, p, cx).h(px(30.)).px(px(12.))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.accounts_ui.ask = None;
                    let in_use = view.desktop.read(cx).store.roster.iter().any(|row| row.account_id.as_ref() == Some(&account_id));
                    match ask {
                        Ask::SignOut => {
                            view.account_request(ClientMessage::ClaudeAccountLogout { account_id: account_id.clone() }, cx);
                        }
                        Ask::Remove if in_use => view.accounts_ui.error = Some("Close this account’s sessions before removing it."),
                        Ask::Remove => {
                            view.accounts_ui.reset();
                            view.account_request(ClientMessage::ClaudeAccountRemove { account_id: account_id.clone() }, cx);
                        }
                    }
                    cx.notify();
                })))
            .child(div().id("account-ask-cancel-focus").track_focus(&self.sign_out_cancel).child(
                quiet_button("account-ask-cancel", tr("Cancel"), p.muted)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.accounts_ui.ask = None;
                        cx.notify();
                    })),
            ))
    }

    fn account_folders(&self, app: &Desktop, owner: Option<String>, folders: &[String], enabled: bool, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let pick = owner.clone();
        let rows = folders.iter().map(|folder| {
            let (owner, path, shown) = (owner.clone(), folder.clone(), tilde(app, folder));
            div().h(px(36.)).pl(px(11.)).pr(px(4.)).flex().items_center().gap(px(8.)).border_b_1().border_color(p.line)
                .child(crate::dock::path_icon(16, FOLDER).size(px(14.)).text_color(p.muted))
                .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).child(shown.clone()))
                .child(Button::new(SharedString::from(format!("account-folder-{folder}"))).cursor_pointer().ghost().size(px(28.)).p_0()
                    .disabled(!enabled)
                    .tooltip(tr("Remove")).accessibility_label(trf("Remove {name}", &[("name", &shown)]))
                    .child(crate::dock::path_icon(14, CROSS).size(px(12.)).text_color(p.muted))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.set_account_folders(owner.clone(), |folders| folders.retain(|folder| folder != &path), cx);
                    })))
        });
        kit::labeled(tr("Folders"), div().flex().flex_col().rounded(px(8.)).bg(p.soft).overflow_hidden().children(rows)
            .child(Button::new("account-folder-add").cursor_pointer().ghost().w_full().h(px(36.)).px(px(11.)).rounded(px(0.))
                .disabled(!enabled).accessibility_label(tr("Add folder"))
                .child(div().w_full().flex().items_center().gap(px(8.)).text_size(px(14.)).text_color(p.muted)
                    .font_weight(gpui::FontWeight::NORMAL)
                    .child(crate::dock::path_icon(14, PLUS).size(px(14.)))
                    .child(tr("Add folder")))
                .on_click(cx.listener(move |view, _, window, cx| view.pick_account_folder(pick.clone(), window, cx)))), p)
    }

    fn account_draft(&self, app: &Desktop, draft: &Draft, enabled: bool, window: &Window, cx: &Context<Self>) -> Div {
        let p = app.palette;
        let adding = draft.known.is_some();
        let no_name = draft.error == Some("Enter a name");
        let error = draft.error.map(|error| alert("account-draft-error", tr(error).to_owned(), p.red));
        let (name_error, error) = if no_name { (error, None) } else { (None, error) };
        body().pt(px(16.)).gap(px(18.))
            .child(div().flex().flex_col().gap(px(7.))
                .child(kit::labeled(tr("Name"), kit::field(&self.accounts_ui.draft_name, tr("Name"), no_name, p, window, cx), p))
                .children(name_error))
            .child(div().flex().flex_col().gap(px(7.))
                .child(self.account_folders(app, None, &draft.folders, enabled && !adding, cx))
                .children(error))
            .child(kit::actions()
                .child(kit::secondary_button("account-draft-cancel", tr("Cancel"), p)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.accounts_ui.draft = None;
                        cx.notify();
                    })))
                .child(kit::primary_button("account-draft-ok", if adding { tr("Opening…") } else { tr("Sign in with Claude") }, p, cx)
                    .min_w(px(158.)).kit_disabled(!enabled || adding)
                    .on_click(cx.listener(|view, _, window, cx| view.submit_account(window, cx)))))
    }
}

fn who(account: &ClaudeAccountView) -> String {
    let parts = [account.email.as_deref(), account.plan.as_deref()].into_iter().flatten().collect::<Vec<_>>();
    if parts.is_empty() && account.logged_in == Some(true) { tr("Signed in").to_owned() } else { parts.join(" · ") }
}

fn body() -> Div {
    div().flex().flex_col().px(px(16.)).pt(px(4.)).pb(px(16.))
}

fn quiet_button(id: &'static str, label: &'static str, color: gpui::Hsla) -> Button {
    Button::new(id).cursor_pointer().ghost().h(px(30.)).px(px(10.)).text_color(color)
        .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::NORMAL).child(label))
        .accessibility_label(label)
}

fn alert(id: &'static str, text: String, color: gpui::Hsla) -> impl IntoElement {
    div().id(id).role(Role::Alert).text_size(px(13.)).text_color(color).child(text)
}
