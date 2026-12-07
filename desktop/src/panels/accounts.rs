use crate::i18n::{tr, trf};
use crate::{
    protocol::{ClientMessage, CodexLoginFlow, CodexLoginStateState, LoginStateState},
    shell::Desktop,
    theme::{CODE_FONT, dialog as kit},
};
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Role, StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputState},
};

use super::settings::{
    SettingsDialog,
    panes::{card, hint, skeleton},
};

impl Desktop {
    pub(crate) fn show_account_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_ui.settings_pane.set(super::settings::Pane::Account);
        self.open_settings(window, cx);
    }

    pub(crate) fn render_connect_gate(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let claude = self.panel_ui.connect.as_ref()?;
        let codex = self.panel_ui.codex.as_ref()?;
        if claude.logged_in || codex.signed_in || self.stress.is_some() || !self.store.connected()
            || self.panel_ui.opencode.as_ref().is_some_and(|status| status.connected)
        {
            return None;
        }
        let p = self.palette;
        let checking = self.panel_ui.checking_claude || self.panel_ui.checking_codex;
        let connected = self.store.connected();
        let provider = |title: &'static str, cli: &'static str, installed: bool, command: &'static str, sign_in: ClientMessage| {
            div().flex().flex_col().gap(px(8.))
                .child(div().px(px(4.)).text_color(p.muted).text_size(px(13.))
                    .font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                .child(div().flex().flex_col().rounded(px(13.)).p(px(4.)).bg(p.surface).border_1().border_color(p.line)
                    .child(self.connect_step(1, cli, installed, if installed {
                        div().text_size(px(13.)).text_color(p.muted).child(tr("Installed")).into_any_element()
                    } else {
                        div().flex().items_center().gap(px(8.)).pl(px(11.)).pr(px(4.)).py(px(4.))
                            .mt(px(4.)).rounded(px(8.)).bg(p.soft)
                            .child(div().id((ElementId::from("install-command"), gpui::SharedString::from(title)))
                                .min_w_0().flex_1().whitespace_nowrap().overflow_x_scroll()
                                .text_size(px(14.)).font_family(CODE_FONT).child(command))
                            .child(Button::new((ElementId::from("copy-command"), gpui::SharedString::from(title))).cursor_pointer().ghost().small()
                                .icon(gpui_kit_assets::IconName::Copy).tooltip(tr("Copy command")).accessibility_label(tr("Copy command"))
                                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()))))
                            .into_any_element()
                    }))
                    .child(div().border_t_1().border_color(p.soft).child(self.connect_step(2, tr("Sign in"), false,
                        if installed {
                            Button::new((ElementId::from("provider-sign-in"), gpui::SharedString::from(title))).cursor_pointer().small().primary()
                                .label(tr("Sign in")).disabled(!connected)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if app.store.connected() {
                                        app.request(sign_in.clone());
                                        app.panel_ui.settings_pane.set(super::settings::Pane::Account);
                                        app.open_settings(window, cx);
                                    }
                                }))
                                .into_any_element()
                        } else {
                            div().text_size(px(13.)).text_color(p.muted).child(tr("Not signed in")).into_any_element()
                        },
                    ))))
        };
        let error = claude.error.as_ref().or(codex.error.as_ref());
        Some(div().id("connect-account").role(Role::Group).aria_label(tr("Connect an account"))
            .absolute().inset_0().occlude().overflow_y_scroll().bg(p.bg)
            .flex().flex_col().items_center().px(px(16.)).py(px(32.))
            .child(div().w_full().max_w(px(520.)).flex_none().my_auto().flex().flex_col().gap(px(20.))
                .child(div().id("connect-account-title").role(Role::Heading)
                    .text_size(px(22.)).line_height(px(29.)).font_weight(gpui::FontWeight::SEMIBOLD).child(tr("Connect an account")))
                .child(provider("Claude", tr("Install the claude CLI"), claude.cli.is_some(),
                    "curl -fsSL https://claude.ai/install.sh | bash", ClientMessage::LoginStart))
                .child(provider("Codex", tr("Install the codex CLI"), codex.installed,
                    "npm install -g @openai/codex", ClientMessage::CodexLoginStart { flow: CodexLoginFlow::Browser }))
                .child(div().flex().flex_wrap().items_center().gap(px(12.))
                    .child(Button::new("check-accounts").cursor_pointer().small().outline().h(px(30.))
                        .loading(checking).disabled(checking || !connected)
                        .label(if checking { tr("Checking…") } else { tr("Check again") })
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.panel_ui.checking_claude = app.request(ClientMessage::ConnectCheck);
                            app.panel_ui.checking_codex = app.request(ClientMessage::CodexCheck);
                            cx.notify();
                        })))
                    .children(error.map(|error| div().id("check-accounts-result").role(Role::Status)
                        .text_size(px(13.)).text_color(p.red).child(trf("Couldn't check: {error}", &[("error", error)]))))))
            .into_any_element())
    }

    fn connect_step(&self, number: usize, title: &'static str, done: bool, detail: AnyElement) -> impl IntoElement {
        let p = self.palette;
        div().flex().gap(px(12.)).p(px(12.))
            .child(div().flex_none().size(px(22.)).rounded_full().flex().items_center().justify_center()
                .border_1().border_color(if done { gpui::transparent_black() } else { p.line })
                .text_size(px(11.)).text_color(p.muted)
                .when(done, |step| step.bg(p.appearance.color("--greenT").unwrap_or(p.soft))
                    .text_color(p.appearance.color("--green").unwrap_or(p.accent))
                    .child(crate::dock::chrome_icon(gpui_kit_assets::IconName::Check).size(px(12.))))
                .children((!done).then(|| number.to_string())))
            .child(div().flex_1().min_w_0().flex().flex_col().items_start().gap(px(3.))
                .child(div().line_height(px(22.)).text_size(px(15.)).font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if done { p.muted } else { p.ink }).child(title))
                .child(div().w_full().min_w_0().child(detail)))
    }
}

impl SettingsDialog {
    pub(super) fn accounts(&self, app: &Desktop, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let desktop = self.desktop.downgrade();
        let enabled = app.store.connected() && app.stress.is_none();
        let claude = app.panel_ui.connect.as_ref();
        let codex = app.panel_ui.codex.as_ref();
        let opencode = app.panel_ui.opencode.as_ref();
        let claude_login = app.panel_ui.login.as_ref();
        let codex_login = app.panel_ui.codex_login.as_ref();
        let p = app.palette;

        let mut claude_card = card(app).child(match claude {
            None => account_loading(app),
            Some(status) if status.logged_in => signed_in(
                app,
                "Claude",
                status.email.as_deref(),
                status.plan.as_deref(),
                self.sign_out_button(
                    "Claude",
                    enabled
                        && claude_login.is_none_or(|login| login.state == LoginStateState::Idle),
                    cx,
                ),
            ),
            Some(_) => account_status(
                app,
                tr("Not signed in"),
                account_action(
                    tr("Check again"),
                    ClientMessage::ConnectCheck,
                    desktop.clone(),
                    enabled,
                )
                .ghost(),
            ),
        });
        if claude.is_some_and(|s| !s.logged_in && s.cli.is_some()) {
            if claude_login.is_some_and(|state| {
                matches!(
                    state.state,
                    LoginStateState::Waiting | LoginStateState::Verifying
                )
            }) {
                let verifying =
                    claude_login.is_some_and(|state| state.state == LoginStateState::Verifying);
                let code = self.login_code.clone();
                let invalid = claude_login.is_some_and(|login| login.error.is_some());
                let code_label = tr("Claude sign-in code");
                let input = if verifying {
                    // The kit field has no disabled option.
                    div()
                        .h(px(34.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .bg(p.soft)
                        .border_1()
                        .border_color(if invalid { p.red } else { p.soft.opacity(0.) })
                        .flex()
                        .items_center()
                        .child(
                            Input::new(&code)
                                .appearance(false)
                                .disabled(true)
                                .p_0()
                                .w_full()
                                .text_size(px(14.))
                                .aria_label(code_label),
                        )
                } else {
                    kit::field(&code, code_label, invalid, p, window, cx)
                };
                let submit = desktop.clone();
                claude_card = claude_card
                    .children(
                        claude_login
                            .and_then(|login| login.url.as_deref())
                            .and_then(|url| sign_in_link("claude-login-url", url)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().font_family(CODE_FONT).child(input))
                            .child(
                                Button::new("submit-claude-code").cursor_pointer()
                                    .small()
                                    .primary()
                                    .label(if verifying { tr("Checking…") } else { tr("Continue") })
                                    .disabled(!enabled || verifying)
                                    .on_click(move |_, window, cx| {
                                        let value = code.read(cx).value().trim().to_owned();
                                        if value.is_empty() {
                                            return;
                                        }
                                        let sent = submit
                                            .update(cx, |app, cx| {
                                                let sent = app.stress.is_none()
                                                    && app.request(ClientMessage::LoginCode {
                                                        code: value,
                                                    });
                                                cx.notify();
                                                sent
                                            })
                                            .unwrap_or(false);
                                        if sent {
                                            code.update(cx, |state, cx| {
                                                state.set_value("", window, cx)
                                            });
                                        }
                                    }),
                            ),
                    )
                    .child(account_action(
                        tr("Cancel Claude sign-in"),
                        ClientMessage::LoginCancel,
                        desktop.clone(),
                        enabled,
                    ));
            } else {
                let starting =
                    claude_login.is_some_and(|state| state.state == LoginStateState::Starting);
                claude_card = claude_card
                    .child(account_action(
                        if starting {
                            tr("Opening sign-in…")
                        } else {
                            tr("Sign in with Claude")
                        },
                        ClientMessage::LoginStart,
                        desktop.clone(),
                        enabled && !starting,
                    ))
                    .when(starting, |card| {
                        card.child(account_action(
                            tr("Cancel Claude sign-in"),
                            ClientMessage::LoginCancel,
                            desktop.clone(),
                            enabled,
                        ))
                    });
            }
        }
        claude_card = claude_card.children(
            claude_login
                .and_then(|login| login.error.clone())
                .or_else(|| claude.and_then(|status| status.error.clone()))
                .map(|error| div().text_color(p.red).child(error)),
        );

        let mut codex_card = card(app).child(match codex {
            None => account_loading(app),
            Some(status) if status.signed_in => signed_in(
                app,
                "Codex",
                status.email.as_deref(),
                status.plan.as_deref(),
                self.sign_out_button(
                    "Codex",
                    enabled
                        && codex_login
                            .is_none_or(|login| login.state == CodexLoginStateState::Idle),
                    cx,
                ),
            ),
            Some(status) => account_status(
                app,
                if status.installed {
                    tr("Not signed in")
                } else {
                    tr("Not installed")
                },
                account_action(
                    tr("Check again"),
                    ClientMessage::CodexCheck,
                    desktop.clone(),
                    enabled,
                )
                .ghost(),
            ),
        });
        if codex.is_some_and(|s| !s.signed_in && s.installed) {
            let waiting =
                codex_login.is_some_and(|state| state.state == CodexLoginStateState::Waiting);
            let starting =
                codex_login.is_some_and(|state| state.state == CodexLoginStateState::Starting);
            codex_card = codex_card
                .when(waiting, |card| {
                    card.children(
                        codex_login
                            .and_then(|state| state.code.clone())
                            .map(|code| div().font_family(crate::theme::CODE_FONT).child(code)),
                    )
                    .children(
                        codex_login
                            .and_then(|state| state.url.as_deref())
                            .and_then(|url| sign_in_link("codex-login-url", url)),
                    )
                })
                .when(starting || waiting, |card| {
                    card.child(account_action(
                        tr("Cancel Codex sign-in"),
                        ClientMessage::CodexLoginCancel,
                        desktop.clone(),
                        enabled,
                    ))
                })
                .when(!starting && !waiting, |card| {
                    card.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(account_action(
                                tr("Sign in with ChatGPT"),
                                ClientMessage::CodexLoginStart {
                                    flow: CodexLoginFlow::Browser,
                                },
                                desktop.clone(),
                                enabled,
                            ))
                            .child(account_action(
                                tr("Use a code instead"),
                                ClientMessage::CodexLoginStart {
                                    flow: CodexLoginFlow::Device,
                                },
                                desktop.clone(),
                                enabled,
                            )),
                    )
                });
        }
        codex_card = codex_card.children(
            codex_login
                .and_then(|login| login.error.clone())
                .or_else(|| codex.and_then(|status| status.error.clone()))
                .map(|error| div().text_color(p.red).child(error)),
        );

        if let Some(status) = codex {
            if !status.installed {
                codex_card = codex_card
                    .child(hint(
                        app,
                        tr("Install the codex CLI in a terminal, then check again."),
                    ))
                    .child(copy_command(app, "npm install -g @openai/codex"));
            } else {
                codex_card = codex_card.children(status.limits.iter().flat_map(|limit| {
                    [&limit.primary, &limit.secondary].into_iter().flatten()
                }).map(|limit| {
                    let name = match limit.window_mins {
                        None => tr("Usage").to_owned(),
                        Some(minutes) if minutes >= 10_080. => tr("Weekly").to_owned(),
                        Some(minutes) if minutes >= 1440. => trf("{n}-day", &[("n", &format!("{:.0}", minutes / 1440.))]),
                        Some(minutes) => trf("{n}-hour", &[("n", &format!("{:.0}", minutes / 60.))]),
                    };
                    let reset = limit.resets_at.and_then(reset_date)
                        .map_or_else(String::new, |date| trf(", resets {time}", &[("time", &date)]));
                    let used = format!("{:.0}", limit.used_percent);
                    let summary = trf("{window} limit: {used}% used", &[("window", &name), ("used", &used)]);
                    hint(app, format!("{summary}{reset}"))
                })).when(!status.version_ok, |card| card.child(hint(app, trf(
                    "codex-cli {version} is untested here. tarcsweb is built for {tested}.x, so some features may not work.",
                    &[("version", &status.version.as_deref().unwrap_or(tr("(unknown version)"))), ("tested", &status.tested_version)]))));
            }
        }

        let mut opencode_card = card(app);
        if let Some(status) = opencode {
            let connected = status
                .integrations
                .iter()
                .filter(|i| i.connected)
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>();
            let needs_auth = status
                .integrations
                .iter()
                .filter(|i| !i.connected && i.needs_auth.is_some())
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>();
            let label = if !status.installed {
                tr("Not installed").to_owned()
            } else if connected.is_empty() {
                tr("No provider connected").to_owned()
            } else {
                trf("Connected to {providers}", &[("providers", &connected.join(", "))])
            };
            opencode_card = opencode_card.child(account_status(
                app,
                label,
                account_action(
                    tr("Check again"),
                    ClientMessage::OpencodeCheck,
                    desktop,
                    enabled,
                )
                .ghost(),
            ));
            if status.installed {
                opencode_card = opencode_card
                    .child(hint(
                        app,
                        trf(
                            if status.models == 1. { "opencode {version} · {n} model available" } else { "opencode {version} · {n} models available" },
                            &[("version", &status.version.as_deref().unwrap_or(tr("(unknown version)"))), ("n", &status.models)],
                        ),
                    ))
                    .when(!status.version_ok, |card| {
                        card.child(hint(
                            app,
                            tr("tarcsweb needs OpenCode 2.x. Update opencode, then check again."),
                        ))
                    })
                    .when(!needs_auth.is_empty(), |card| {
                        card.child(hint(
                            app,
                            trf("Needs sign-in again: {providers}", &[("providers", &needs_auth.join(", "))]),
                        ))
                    })
                    .when(connected.is_empty() || !needs_auth.is_empty(), |card| {
                        card.child(hint(
                            app,
                            tr("Run this in a terminal to connect a provider, then check again."),
                        ))
                        .child(copy_command(app, "opencode auth login"))
                    })
                    .children(status.error.clone().map(|error| {
                        hint(app, trf("Couldn't check: {error}", &[("error", &error)])).text_color(p.red)
                    }));
            } else {
                opencode_card = opencode_card.child(hint(
                    app,
                    tr("Install the opencode CLI, version 2 or later, then check again."),
                ));
            }
        } else {
            opencode_card = opencode_card.child(account_loading(app));
        }
        match self.sign_out_account {
            Some("Claude") if claude.is_some_and(|s| s.logged_in) => {
                claude_card = claude_card.child(self.sign_out_confirmation(
                    app,
                    "Claude",
                    "claude",
                    ClientMessage::Logout,
                    cx,
                ));
            }
            Some("Codex") if codex.is_some_and(|s| s.signed_in) => {
                codex_card = codex_card.child(self.sign_out_confirmation(
                    app,
                    "Codex",
                    "codex",
                    ClientMessage::CodexLogout,
                    cx,
                ));
            }
            _ => {}
        }
        if let Some(accounts) = app.panel_ui.accounts.as_ref() {
            claude_card = self.claude_accounts(app, accounts, window, cx);
        }
        div().flex().flex_col().gap(px(18.)).children(
            [
                ("Claude", claude_card),
                ("Codex", codex_card),
                ("OpenCode", opencode_card),
            ]
            .into_iter()
            .map(|(label, card)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        hint(app, label)
                            .pl(px(2.))
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(card)
            }),
        )
    }

    fn sign_out_button(
        &self,
        provider: &'static str,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Option<Button> {
        if self.sign_out_account == Some(provider) {
            return None;
        }
        let view = cx.weak_entity();
        Some(
            Button::new(format!("sign-out-{provider}")).cursor_pointer()
                .ghost()
                .small()
                .text_color(self.desktop.read(cx).palette.muted)
                .child(div().text_size(px(13.)).child(tr("Sign out")))
                .accessibility_label(trf("Sign out of {provider}", &[("provider", &provider)]))
                .disabled(!enabled)
                .on_click(move |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.sign_out_account = Some(provider);
                        view.sign_out_cancel.focus(window, cx);
                        cx.notify();
                    });
                }),
        )
    }

    fn sign_out_confirmation(
        &self,
        app: &Desktop,
        provider: &'static str,
        cli: &'static str,
        message: ClientMessage,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let view = cx.weak_entity();
        let cancel = view.clone();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(app
                .palette
                .appearance
                .color("--redT")
                .unwrap_or(app.palette.red.opacity(0.12)))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_size(px(14.))
                    .child(trf("Sign out of {product} on this computer?", &[("product", &provider)]))
                    .child(hint(app, trf("This also signs out the {cli} CLI.", &[("cli", &cli)]))),
            )
            .child(
                Button::new("confirm-sign-out").cursor_pointer()
                    .danger()
                    .h(px(30.))
                    .label(tr("Sign out"))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.desktop.update(cx, |app, _| {
                                if app.stress.is_none() {
                                    app.request(message.clone());
                                }
                            });
                            view.sign_out_account = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .id("cancel-sign-out-focus")
                    .track_focus(&self.sign_out_cancel)
                    .child(
                        Button::new("cancel-sign-out").cursor_pointer()
                            .ghost()
                            .h(px(30.))
                            .label(tr("Cancel"))
                            .on_click(move |_, _, cx| {
                                let _ = cancel.update(cx, |view, cx| {
                                    view.sign_out_account = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
    }
}

fn account_loading(app: &Desktop) -> gpui::Div {
    div()
        .h(px(28.))
        .flex()
        .items_center()
        .justify_between()
        .child(skeleton(app, 236., 14.))
        .child(skeleton(app, 64., 24.))
}

fn account_status(app: &Desktop, text: impl Into<gpui::SharedString>, action: Button) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(hint(app, text).text_size(px(14.)))
        .child(
            action
                .h(px(24.))
                .text_color(app.palette.muted)
                .font_weight(gpui::FontWeight::NORMAL),
        )
}

fn signed_in(
    app: &Desktop,
    _product: &str,
    email: Option<&str>,
    plan: Option<&str>,
    action: Option<Button>,
) -> gpui::Div {
    div()
        .min_h(px(28.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(8.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(15.))
                        .child(email.unwrap_or(tr("Signed in")).to_owned()),
                )
                .children(plan.map(|plan| {
                    div()
                        .h(px(20.))
                        .line_height(px(20.))
                        .px(px(7.))
                        .rounded_full()
                        .bg(app.palette.soft)
                        .text_size(px(12.))
                        .text_color(app.palette.muted)
                        .child(plan.to_owned())
                })),
        )
        .children(action.map(|action| action.h(px(24.)).flex_none()))
}

fn copy_command(app: &Desktop, command: &'static str) -> gpui::Div {
    div().flex().items_start().child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(3.))
            .py(px(3.))
            .rounded(px(8.))
            .bg(app.palette.soft)
            .child(
                div()
                    .font_family(crate::theme::CODE_FONT)
                    .text_size(px(14.))
                    .child(command),
            )
            .child(
                Button::new(command).cursor_pointer()
                    .small()
                    .ghost()
                    .text_color(app.palette.muted)
                    .icon(crate::dock::chrome_icon(gpui_kit_assets::IconName::Copy))
                    .child(div().text_size(px(13.)).child(tr("Copy")))
                    .accessibility_label(tr("Copy command"))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.to_owned()))
                    }),
            ),
    )
}

#[cfg(unix)]
fn reset_date(timestamp: f64) -> Option<String> {
    if crate::i18n::pt_br() {
        let time = crate::conversation::local_time::clock(timestamp)?;
        let date = crate::conversation::local_time::month_day(timestamp)?;
        return Some(format!("{date}, {time}"));
    }
    let time = (timestamp / 1000.) as libc::time_t;
    let mut calendar = std::mem::MaybeUninit::uninit();
    let mut buffer = [0; 64];
    // The C calls write to fixed-size buffers and report failure explicitly.
    let length = unsafe {
        let calendar = libc::localtime_r(&time, calendar.as_mut_ptr());
        if calendar.is_null() {
            return None;
        }
        libc::strftime(
            buffer.as_mut_ptr(),
            buffer.len(),
            c"%b %e, %H:%M".as_ptr(),
            calendar,
        )
    };
    (length > 0).then(|| {
        buffer[..length]
            .iter()
            .map(|byte| *byte as u8 as char)
            .collect::<String>()
            .replace("  ", " ")
    })
}

#[cfg(not(unix))]
fn reset_date(_: f64) -> Option<String> {
    None
}

fn account_action(
    label: &'static str,
    message: ClientMessage,
    desktop: WeakEntity<Desktop>,
    enabled: bool,
) -> Button {
    Button::new(label).cursor_pointer()
        .small()
        .outline()
        .label(label)
        .disabled(!enabled)
        .on_click(move |_, _, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if app.stress.is_none() {
                    app.request(message.clone());
                }
                cx.notify();
            });
        })
}

fn sign_in_link(id: &'static str, url: &str) -> Option<Button> {
    let url = url.strip_prefix("https://")?;
    let url = format!("https://{url}");
    Some(
        Button::new(id).cursor_pointer()
            .small()
            .link()
            .label(tr("Open sign-in page"))
            .on_click(move |_, _, cx| cx.open_url(&url)),
    )
}

pub(super) fn login_code(window: &mut Window, cx: &mut Context<Desktop>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(tr("Paste the sign-in code")))
}
