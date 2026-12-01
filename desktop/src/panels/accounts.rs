use crate::{
    protocol::{ClientMessage, CodexLoginFlow, CodexLoginStateState, LoginStateState},
    shell::Desktop,
};
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Styled,
    WeakEntity, Window, div, prelude::FluentBuilder, px,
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

impl SettingsDialog {
    pub(super) fn accounts(&self, app: &Desktop, cx: &Context<Self>) -> impl IntoElement {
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
                "Not signed in",
                account_action(
                    "Check again",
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
                            .child(
                                div().flex_1().child(
                                    Input::new(&code)
                                        .aria_label("Claude sign-in code")
                                        .disabled(verifying),
                                ),
                            )
                            .child(
                                Button::new("submit-claude-code").cursor_pointer()
                                    .small()
                                    .primary()
                                    .label(if verifying { "Checking…" } else { "Continue" })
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
                        "Cancel Claude sign-in",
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
                            "Opening sign-in…"
                        } else {
                            "Sign in with Claude"
                        },
                        ClientMessage::LoginStart,
                        desktop.clone(),
                        enabled && !starting,
                    ))
                    .when(starting, |card| {
                        card.child(account_action(
                            "Cancel Claude sign-in",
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
                    "Not signed in"
                } else {
                    "Not installed"
                },
                account_action(
                    "Check again",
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
                        "Cancel Codex sign-in",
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
                                "Sign in with ChatGPT",
                                ClientMessage::CodexLoginStart {
                                    flow: CodexLoginFlow::Browser,
                                },
                                desktop.clone(),
                                enabled,
                            ))
                            .child(account_action(
                                "Use a code instead",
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
                        "Install the codex CLI in a terminal, then check again.",
                    ))
                    .child(copy_command(app, "npm install -g @openai/codex"));
            } else {
                codex_card = codex_card.children(status.limits.iter().flat_map(|limit| {
                    [&limit.primary, &limit.secondary].into_iter().flatten()
                }).map(|limit| {
                    let name = match limit.window_mins {
                        None => "Usage".to_owned(),
                        Some(minutes) if minutes >= 10_080. => "Weekly".to_owned(),
                        Some(minutes) if minutes >= 1440. => format!("{:.0}-day", minutes / 1440.),
                        Some(minutes) => format!("{:.0}-hour", minutes / 60.),
                    };
                    let reset = limit.resets_at.and_then(reset_date)
                        .map_or_else(String::new, |date| format!(", resets {date}"));
                    hint(app, format!("{name} limit: {:.0}% used{reset}", limit.used_percent))
                })).when(!status.version_ok, |card| card.child(hint(app, format!(
                    "codex-cli {} is untested here. tarcsweb is built for {}.x, so some features may not work.",
                    status.version.as_deref().unwrap_or("(unknown version)"), status.tested_version))));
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
                "Not installed".to_owned()
            } else if connected.is_empty() {
                "No provider connected".to_owned()
            } else {
                format!("Connected to {}", connected.join(", "))
            };
            opencode_card = opencode_card.child(account_status(
                app,
                label,
                account_action(
                    "Check again",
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
                        format!(
                            "opencode {} · {} model{} available",
                            status.version.as_deref().unwrap_or("(unknown version)"),
                            status.models,
                            if status.models == 1. { "" } else { "s" }
                        ),
                    ))
                    .when(!status.version_ok, |card| {
                        card.child(hint(
                            app,
                            "tarcsweb needs OpenCode 2.x. Update opencode, then check again.",
                        ))
                    })
                    .when(!needs_auth.is_empty(), |card| {
                        card.child(hint(
                            app,
                            format!("Needs sign-in again: {}", needs_auth.join(", ")),
                        ))
                    })
                    .when(connected.is_empty() || !needs_auth.is_empty(), |card| {
                        card.child(hint(
                            app,
                            "Run this in a terminal to connect a provider, then check again.",
                        ))
                        .child(copy_command(app, "opencode auth login"))
                    })
                    .children(status.error.clone().map(|error| {
                        hint(app, format!("Couldn't check: {error}")).text_color(p.red)
                    }));
            } else {
                opencode_card = opencode_card.child(hint(
                    app,
                    "Install the opencode CLI, version 2 or later, then check again.",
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
                .child(div().text_size(px(13.)).child("Sign out"))
                .accessibility_label(format!("Sign out of {provider}"))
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
                    .child(format!("Sign out of {provider} on this computer?"))
                    .child(hint(app, format!("This also signs out the {cli} CLI."))),
            )
            .child(
                Button::new("confirm-sign-out").cursor_pointer()
                    .danger()
                    .h(px(30.))
                    .label("Sign out")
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
                            .label("Cancel")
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
                        .child(email.unwrap_or("Signed in").to_owned()),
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
                    .child(div().text_size(px(13.)).child("Copy"))
                    .accessibility_label("Copy command")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.to_owned()))
                    }),
            ),
    )
}

#[cfg(unix)]
fn reset_date(timestamp: f64) -> Option<String> {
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
            .label("Open sign-in page")
            .on_click(move |_, _, cx| cx.open_url(&url)),
    )
}

pub(super) fn login_code(window: &mut Window, cx: &mut Context<Desktop>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder("Paste the sign-in code"))
}
