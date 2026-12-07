use crate::i18n::{tr, trf};
use super::*;
use crate::protocol::{
    BrowserDefault, ClaimChecker, CodexSpeed, Effort, Mode, Provider, Settings,
    SettingsViewRecapRenderer, VisualBuild,
};
use crate::theme::dialog as kit;
use gpui::{Div, FontWeight};
use gpui_component::Selectable as _;

impl Pane {
    pub(super) fn subtitle(self) -> Option<&'static str> {
        Some(match self {
            Self::Appearance => tr("How tarcsweb looks on this desktop."),
            Self::Account => tr("The Claude, Codex and OpenCode accounts used on this computer."),
            Self::Language => {
                tr("The app's language, recaps read aloud, voice input, and the voice of calls.")
            }
            Self::NewSessions => {
                tr("What a new session starts with. Each tab can still change its own.")
            }
            Self::Context => tr("When a long session hands off and compacts, and who watches it."),
            Self::Notifications => {
                tr("Sounds and desktop notices in this app, and pushes to your phone through ntfy.")
            }
            Self::Terminal => {
                tr("Follow claude sessions you run in a terminal, and answer their permission asks here.")
            }
            Self::FolderMenu => {
                tr("Right-click a folder in your file manager to start a session there, or continue the last one.")
            }
            Self::Tour => tr("Short clips that show what you can do here."),
            Self::General => tr("How tarcsweb opens and behaves on this computer."),
            Self::Usage => tr("Context, cost and plan limits for the open session."),
        })
    }
}

pub(in crate::panels) fn card(app: &Desktop) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(app.palette.line)
        .bg(app.palette.surface)
}

pub(in crate::panels) fn hint(app: &Desktop, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(setting_meta_size())
        .line_height(px(19.))
        .max_w_full()
        .whitespace_normal()
        .text_color(app.palette.muted)
        .child(text.into())
}

pub(in crate::panels) fn skeleton(app: &Desktop, width: f32, height: f32) -> Div {
    div()
        .w(px(width))
        .h(px(height))
        .rounded(px(6.))
        .bg(app.palette.soft)
}

pub(in crate::panels) fn tilde(app: &Desktop, path: &str) -> String {
    if !app.store.home.is_empty()
        && let Some(tail) = path.strip_prefix(&app.store.home)
        && (tail.is_empty() || tail.starts_with('/'))
    {
        return format!("~{tail}");
    }
    path.to_owned()
}

fn field(app: &Desktop, label: impl Into<SharedString>, help: impl Into<SharedString>) -> Div {
    let help = help.into();
    div().w_full().flex().flex_col().gap(px(9.)).child(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(10.))
            .gap_y(px(2.))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .child(label.into()),
            )
            .when(!help.is_empty(), |row| row.child(hint(app, help))),
    )
}

fn segmented<T: PartialEq + Clone + 'static>(
    app: &Desktop,
    id: &'static str,
    current: &T,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    enabled: bool,
    action: impl Fn(T, &mut Window, &mut gpui::App) + Clone + 'static,
) -> Div {
    let p = app.palette;
    div()
        .flex()
        .self_start()
        .flex_wrap()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(10.))
        .bg(p.soft)
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(index, (value, label))| {
                    let action = action.clone();
                    let selected = &value == current;
                    let label = label.into();
                    Button::new((id, index)).cursor_pointer()
                        .ghost()
                        .h(px(30.))
                        .px(px(12.))
                        .rounded(px(7.))
                        .text_color(if selected { p.ink } else { p.muted })
                        // `selected` skips the ghost hover, so the active pill stays under the pointer like the web.
                        .selected(selected)
                        .when(selected, |button| {
                            button.bg(p.surface).border_1().border_color(p.line)
                        })
                        .accessibility_label(label.clone())
                        .child(div().text_size(px(15.)).child(label))
                        .disabled(!enabled)
                        .on_click(move |_, window, cx| action(value.clone(), window, cx))
                }),
        )
}

fn menu(
    app: &Desktop,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    options: Vec<(String, String)>,
    current: &str,
    enabled: bool,
    voice_preview: Option<WeakEntity<Desktop>>,
    action: impl Fn(&str, &mut gpui::App) + Clone + 'static,
) -> impl IntoElement {
    let current = current.to_owned();
    let close_preview = voice_preview.clone();
    Button::new(id).cursor_pointer()
        .outline()
        .bg(app.palette.surface)
        .border_color(app.palette.line)
        .w_full()
        .max_w_full()
        .h(px(38.))
        .rounded(px(10.))
        .justify_between()
        .text_size(px(15.))
        .dropdown_caret(true)
        .label(label.into())
        .disabled(!enabled)
        .dropdown_menu(move |parent, _, _| {
            options.iter().fold(parent, |parent, (value, label)| {
                let selected = value == &current;
                let value = value.clone();
                let action = action.clone();
                let item = if let Some(preview) = &voice_preview {
                    let desktop = preview.clone();
                    let voice = (!value.is_empty()).then(|| value.clone());
                    let label = label.clone();
                    PopupMenuItem::element(move |_, cx| {
                        let (enabled, active) = desktop.upgrade().map_or((false, false), |app| {
                            let app = app.read(cx);
                            (
                                app.call_preview_available(),
                                app.previewing_call_voice(voice.as_deref()),
                            )
                        });
                        let playback = desktop.clone();
                        let voice = voice.clone();
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(label.clone())
                            .child(
                                Button::new("voice-preview").cursor_pointer()
                                    .ghost()
                                    .size(px(24.))
                                    .icon(if active {
                                        IconName::Square
                                    } else {
                                        IconName::Play
                                    })
                                    .accessibility_label(trf(
                                        if active { "Stop {voice} preview" } else { "Play {voice} preview" },
                                        &[("voice", &label)],
                                    ))
                                    .disabled(!enabled)
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let _ = playback.update(cx, |app, cx| {
                                            app.preview_call_voice(voice.clone(), cx)
                                        });
                                    }),
                            )
                    })
                } else {
                    PopupMenuItem::new(label.clone())
                };
                parent.item(
                    item.checked(selected)
                        .on_click(move |_, _, cx| action(&value, cx)),
                )
            })
        })
        .on_open_change(move |open, _, cx| {
            if !open && let Some(desktop) = &close_preview {
                let _ = desktop.update(cx, |app, cx| app.cancel_call_voice_preview(cx));
            }
        })
}

impl SettingsDialog {
    fn claim_checkers(&self, app: &Desktop, rows: Option<&[ClaimChecker]>, enabled: bool) -> Div {
        let panel = card(app).child(field(
            app,
            tr("Claim checkers"),
            tr("Choose up to four models to check Claude replies."),
        ));
        let Some(rows) = rows else {
            return panel.child(skeleton(app, 240., 36.));
        };
        let claude = model_choices(app, &Provider::Claude);
        let codex = model_choices(app, &Provider::Codex);
        let available = |provider: &Provider, index: usize| -> Vec<&ModelChoice> {
            let models = match provider {
                Provider::Claude
                    if app
                        .panel_ui
                        .connect
                        .as_ref()
                        .is_none_or(|state| state.logged_in) =>
                {
                    &claude
                }
                Provider::Codex
                    if app
                        .panel_ui
                        .codex
                        .as_ref()
                        .is_some_and(|state| state.signed_in) =>
                {
                    &codex
                }
                _ => return Vec::new(),
            };
            models
                .iter()
                .filter(|model| {
                    !rows.iter().enumerate().any(|(i, row)| {
                        i != index && &row.provider == provider && model.matches(&row.model)
                    })
                })
                .collect()
        };
        let desktop = self.desktop.downgrade();
        let save = move |rows: Vec<ClaimChecker>, cx: &mut gpui::App| {
            let _ = desktop.update(cx, |app, cx| {
                app.set_server_setting("claimCheckers", json!(rows), cx)
            });
        };
        let panel = panel.children(rows.iter().enumerate().map(|(i, row)| {
            let models = available(&row.provider, i);
            let current = models.iter().find(|m| m.matches(&row.model));
            let model_label = current.map_or(row.model.as_str(), |m| &m.name);
            let current_id = current.map_or(row.model.as_str(), |m| &m.id);
            let mut model_options: Vec<_> = models
                .iter()
                .map(|m| (m.id.clone(), m.name.clone()))
                .collect();
            if current.is_none() {
                model_options.insert(0, (row.model.clone(), row.model.clone()));
            }
            let providers: Vec<_> = [Provider::Claude, Provider::Codex]
                .into_iter()
                .filter_map(|provider| {
                    let first = available(&provider, i).first()?.id.clone();
                    Some((
                        provider_label(&provider).to_owned(),
                        ClaimChecker {
                            provider,
                            model: first,
                        },
                    ))
                })
                .collect();
            card(app)
                .child(
                    field(app, trf("Checker {n} provider", &[("n", &(i + 1))]), "").child(menu(
                        app,
                        ("checker-provider", i),
                        provider_label(&row.provider),
                        providers
                            .iter()
                            .map(|(name, _)| (name.clone(), name.clone()))
                            .collect(),
                        provider_label(&row.provider),
                        enabled && !providers.is_empty(),
                        None,
                        {
                            let rows = rows.to_vec();
                            let save = save.clone();
                            move |provider, cx| {
                                if provider == provider_label(&rows[i].provider) {
                                    return;
                                }
                                if let Some((_, checker)) =
                                    providers.iter().find(|(name, _)| name == provider)
                                {
                                    let mut next = rows.clone();
                                    next[i] = checker.clone();
                                    save(next, cx);
                                }
                            }
                        },
                    )),
                )
                .child(
                    field(app, trf("Checker {n} model", &[("n", &(i + 1))]), "").child(menu(
                        app,
                        ("checker-model", i),
                        model_label,
                        model_options,
                        current_id,
                        enabled && !models.is_empty(),
                        None,
                        {
                            let rows = rows.to_vec();
                            let save = save.clone();
                            move |model, cx| {
                                let mut next = rows.clone();
                                next[i].model = model.to_owned();
                                save(next, cx);
                            }
                        },
                    )),
                )
                .child(
                    div().child(
                        Button::new(("remove-checker", i)).cursor_pointer()
                            .primary()
                            .h(px(34.))
                            .label(tr("Remove"))
                            .accessibility_label(trf("Remove checker {n}", &[("n", &(i + 1))]))
                            .disabled(!enabled || rows.len() <= 1)
                            .on_click({
                                let rows = rows.to_vec();
                                let save = save.clone();
                                move |_, _, cx| {
                                    let mut next = rows.clone();
                                    next.remove(i);
                                    save(next, cx);
                                }
                            }),
                    ),
                )
        }));
        let add = [Provider::Claude, Provider::Codex]
            .into_iter()
            .find_map(|provider| {
                let first = available(&provider, usize::MAX).first()?.id.clone();
                Some(ClaimChecker {
                    provider,
                    model: first,
                })
            });
        panel.when(rows.len() < 4, |panel| {
            panel.child(
                div().child(
                    Button::new("add-claim-checker").cursor_pointer()
                        .primary()
                        .h(px(34.))
                        .label(tr("Add checker"))
                        .disabled(!enabled || add.is_none())
                        .on_click({
                            let rows = rows.to_vec();
                            move |_, _, cx| {
                                if let Some(checker) = &add {
                                    let mut next = rows.clone();
                                    next.push(checker.clone());
                                    save(next, cx);
                                }
                            }
                        }),
                ),
            )
        })
    }

    pub(super) fn tour(&self, app: &Desktop) -> Div {
        const ESSENTIALS: &[(&str, &str, &str)] = &[
            (
                "start",
                "Start a session",
                "Pick a folder, then talk to Claude or Codex.",
            ),
            (
                "palette",
                "Find anything",
                "Ctrl+K finds any session by folder, title or what was said in it.",
            ),
            (
                "stretch",
                "Short replies that grow",
                "Click an underlined phrase to read more, right where it is.",
            ),
            (
                "diffs",
                "Every edit is a diff",
                "Each turn that edits files leaves a card. Click it for the full diff.",
            ),
            (
                "cards",
                "Visuals and questions",
                "Replies draw charts and checklists. Decisions arrive as one card to answer.",
            ),
            (
                "agents",
                "Agents at work",
                "Every subagent reports its progress here, and you can stop any of them.",
            ),
        ];
        const MORE: &[(&str, &str, &str)] = &[
            (
                "codex",
                "Codex tabs",
                "Pick a Codex model and the tab runs on Codex, with the same panels.",
            ),
            (
                "skills",
                "Skills library",
                "Browse every skill and attach one to your next message.",
            ),
            (
                "widgets",
                "Session widgets",
                "Float up to three sessions over the window and reply from them.",
            ),
            (
                "voice",
                "Voice and Listen",
                "Hold Space to talk. Listen reads a short recap of a reply aloud.",
            ),
            (
                "tab-menu",
                "The tab menu",
                "Right-click a tab to rename, reload, continue on your phone or open it as a widget.",
            ),
            (
                "replays",
                "Replays and Explain",
                "Page through a replay of a change, or select any text and ask for an explanation.",
            ),
            (
                "settings",
                "Settings worth knowing",
                "Reply style, when long sessions compact, and phone notifications.",
            ),
        ];
        div().flex().flex_col().gap(px(18.)).children(
            [(tr("The essentials"), ESSENTIALS), (tr("More"), MORE)]
                .into_iter()
                .enumerate()
                .map(|(group, (label, clips))| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(9.))
                        .child(div().text_size(px(15.)).child(label))
                        .child(card(app).p(px(4.)).gap_0().children(clips.iter().enumerate().map(
                            |(row, &(id, title, blurb))| {
                                let url = app.web_url().map(|url| format!("{url}/tour/{id}.webm"));
                                let index = if group == 0 { row } else { ESSENTIALS.len() + row };
                                let focus = self.tour_focus.clone();
                                Button::new(format!("tour-{id}")).cursor_pointer()
                                    .ghost()
                                    .w_full()
                                    .h(px(58.))
                                    .px(px(10.))
                                    .justify_start()
                                    .disabled(url.is_none())
                                    .track_focus(&self.tour_focus[index])
                                    .child(self.in_view(&self.tour_focus[index]))
                                    .accessibility_label(tr(title))
                                    .child(
                                        div().flex_1().min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.))
                                            .child(
                                                Pane::Tour.icon().size(px(16.)).text_color(app.palette.muted),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .gap(px(1.))
                                                    .items_start()
                                                    .child(
                                                        div()
                                                            .text_size(px(14.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(tr(title)),
                                                    )
                                                    .child(hint(app, tr(blurb))),
                                            ),
                                    )
                                    .on_key_down(move |event, window, cx| {
                                        let next = match event.keystroke.key.as_str() {
                                            "up" | "left" => (index + focus.len() - 1) % focus.len(),
                                            "down" | "right" => (index + 1) % focus.len(),
                                            _ => return,
                                        };
                                        focus[next].focus(window, cx);
                                        cx.stop_propagation();
                                    })
                                    .on_click(move |_, _, cx| {
                                        if let Some(url) = &url {
                                            cx.open_url(url);
                                        }
                                    })
                            },
                        )))
                }),
        )
    }

    pub(super) fn start_tour(&self, app: &Desktop) -> Button {
        let url = app.web_url().map(|url| format!("{url}/tour/start.webm"));
        Button::new("start-tour").cursor_pointer()
            .primary()
            .h(px(34.))
            .px(px(14.))
            .bg(app.palette.fill)
            .text_color(app.palette.on_fill)
            .label(tr("Start tour"))
            .disabled(url.is_none())
            .on_click(move |_, _, cx| {
                if let Some(url) = &url {
                    cx.open_url(url);
                }
            })
    }

    pub(super) fn footer(&self, app: &Desktop) -> Div {
        let (label, detail) = match self.pane {
            Pane::Appearance => (Some(tr("Saved on this desktop only")), None),
            Pane::Tour => (Some(tr("Arrow keys move between clips")), None),
            Pane::FolderMenu => (Some(tr("Needs tarcsweb running when you click")), None),
            Pane::Account => app.panel_ui.connect.as_ref().map_or((None, None), |status| {
                let version = status.cli.as_ref().and_then(|cli| cli.version.as_deref());
                (Some(tr("Shared with the claude CLI")), version.map(|version| format!("· claude {version}")))
            }),
            Pane::Terminal => app
                .panel_ui
                .integrations
                .hook_path()
                .map_or((None, None), |path| (Some(tr("Hooks live in")), Some(tilde(app, path)))),
            _ => app
                .store
                .settings
                .as_ref()
                .map_or((None, None), |s| (Some(tr("Saved to")), Some(tilde(app, &s.path)))),
        };
        div()
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(27.))
            .border_t_1()
            .border_color(app.palette.soft)
            .text_size(setting_meta_size())
            .text_color(app.palette.muted)
            .child(match label {
                Some(label) => div().min_w_0().flex().items_baseline().gap(px(4.))
                    .child(div().flex_none().child(label))
                    .children(detail.map(|detail| div().min_w_0().truncate().font_family(CODE_FONT).child(detail))),
                None => skeleton(app, 260., 12.),
            })
    }

    fn setting_segments(
        &self,
        app: &Desktop,
        key: &'static str,
        current: Value,
        choices: Vec<(String, Value)>,
        enabled: bool,
    ) -> Div {
        let desktop = self.desktop.downgrade();
        segmented(
            app,
            key,
            &current,
            choices.into_iter().map(|(label, value)| (value, label)),
            enabled,
            move |value, _, cx| {
                let _ = desktop.update(cx, |app, cx| app.set_server_setting(key, value, cx));
            },
        )
    }

    pub(super) fn language(&self, app: &Desktop, enabled: bool) -> Div {
        let settings = app.store.settings.as_ref();
        let desktop = self.desktop.downgrade();
        let recap = settings.and_then(|s| s.recap_renderer.as_ref())
            == Some(&SettingsViewRecapRenderer::Codex);
        let voice_picker = |key: &'static str, for_recap| {
            let options = voice_options(app)
                .into_iter()
                .map(|(label, value)| (value.as_str().unwrap_or_default().to_owned(), label))
                .collect();
            let desktop = desktop.clone();
            let value = settings
                .and_then(|s| {
                    if for_recap {
                        s.recap_voice.as_ref()
                    } else {
                        s.call_voice.as_ref()
                    }
                })
                .and_then(|voice| voice.as_deref())
                .unwrap_or_default();
            div().w(px(240.)).max_w_full().child(menu(
                app,
                key,
                voice_label(active_voice(settings, for_recap)),
                options,
                value,
                enabled,
                Some(desktop.clone()),
                move |value, cx| {
                    let value = if value.is_empty() {
                        Value::Null
                    } else {
                        json!(value)
                    };
                    let _ = desktop.update(cx, |app, cx| app.set_server_setting(key, value, cx));
                },
            ))
        };
        div().flex().flex_col().gap(px(18.))
            .child(field(app, tr("Language"), "")
                .child(self.setting_segments(app, "language", json!(settings.map_or(&ConfigLanguage::En, |s| &s.language)),
                    choices(&[(tr("English"), "en"), ("Português (Brasil)", "pt-BR")]), enabled)))
            .child(field(app, tr("Voice call"), tr("The voice Codex speaks in on a voice call. Applies to the next call."))
                .child(voice_picker("callVoice", false)))
            .child(field(app, tr("Recap voice"), tr("The voice used by Listen on replies and replays. Local voice is the default and fallback."))
                .child(self.setting_segments(app, "recapRenderer", json!(if recap { "codex" } else { "kokoro" }),
                    choices(&[(tr("Local"), "kokoro"), ("Codex", "codex")]), enabled)))
            .when(recap, |pane| pane.child(field(app, tr("Codex recap voice"),
                tr("Uses your signed-in Codex account. Separate from the voice of calls.")).child(voice_picker("recapVoice", true))))
            .child(card(app).child(self.appearance_switch(app, tr("Listen button on replies"),
                if app.lite_mode() { tr("Off in Lite") } else { tr("Reads a summary of the reply.") },
                app.store.voice_on, enabled && !app.lite_mode(),
                |app, on, _| { app.request(ClientMessage::VoiceSet { on }); })))

    }

    pub(super) fn context_settings(&self, app: &Desktop, enabled: bool) -> Div {
        let s = app.store.settings.as_ref();
        let at = s.and_then(|s| s.handoff_at);
        let token_label = |n: f64| {
            if n >= 1_000_000. {
                format!("{}M", (n / 100_000.).round() / 10.)
            } else {
                format!("{:.0}k", n / 1000.)
            }
        };
        let mut sizes = vec![200_000., 350_000., 500_000., 750_000.];
        if let Some(at) = at
            && !sizes.contains(&at)
        {
            sizes.push(at);
            sizes.sort_by(f64::total_cmp);
        }
        let mut options: Vec<_> = sizes
            .into_iter()
            .map(|n| (token_label(n), json!(n as u64)))
            .collect();
        options.push((tr("Off").into(), json!(false)));
        let summary = at.map_or_else(
            || tr("No handoff. Claude Code's own auto-compact runs when the context is nearly full.").into(),
            |at| trf("When a turn ends past {count} tokens, Claude writes a handoff note and the session compacts with it. Models with a smaller context window use their own auto-compact.", &[("count", &token_label(at))]),
        );
        let toggle = |label, key, copy, on| {
            self.appearance_switch(app, label, copy, on, enabled, move |app, on, cx| {
                app.set_server_setting(key, json!(on), cx)
            })
        };
        let code = s.and_then(|s| s.code_mode).unwrap_or(false);
        div().flex().flex_col().gap(px(18.))
            .child(card(app).child(toggle(tr("Clean up inactive session groups"), "groupAutoCleanup",
                tr("Remove group summaries after 30 days of inactivity. A notice appears after 23 days. Conversations and worktrees are kept."), s.is_none_or(|s| s.group_auto_cleanup))))
            .child(field(app, tr("Handoff and compact at"), summary).child(self.setting_segments(app,
                "handoffAt", at.map_or(json!(false), |n| json!(n as u64)), options, enabled)))
            .child(card(app)
                .child(toggle(tr("Hand off idle sessions"), "idleHandoff",
                    tr("Applies to Claude sessions over 200k tokens with a 1-hour prompt cache. The handoff runs shortly before the cache expires and uses some of your plan's usage."),
                    s.and_then(|s| s.idle_handoff).unwrap_or(true)))
                .child(toggle("Code Mode", "codeMode",
                    tr("Claude writes one JavaScript program that runs several shell, read and search calls in a single step, so fewer rounds re-read the conversation. Every call inside still goes through your hooks and permission rules. Grep and Glob are off. In Bypass, Bash only starts background processes; in other modes, commands that need your approval run through Bash as usual. Applies to new sessions, or after Reload on a tab."), code))
                .when(code, |c| c.child(toggle(tr("Let hooks swap commands in Code Mode"), "codeHookRewrites",
                    tr("Some hooks run a different command in place of the one Claude wrote, for example to shorten its output. Inside Code Mode programs that can change the output a program reads. Turn this off to run commands as written there; hooks can still block them, and Bash outside Code Mode is not affected."),
                    s.and_then(|s| s.code_hook_rewrites).unwrap_or(true))))
                .child(toggle(tr("Show Claude's reasoning"), "showReasoning",
                    tr("Show Claude’s reasoning summaries in the conversation. Claude starts or stops requesting summaries in new sessions or after Reload on a tab."),
                    s.and_then(|s| s.show_reasoning).unwrap_or(true)))
                .child(toggle(tr("Tutor"), "tutor", "", s.and_then(|s| s.tutor).unwrap_or(true))))
            .child(card(app)
                .child(toggle(tr("Side notes (You should know)"), "youShouldKnow",
                    tr("A side agent reads the session and adds heads-up notes about things you or Claude might miss. It uses your plan's usage. Applies to new sessions, or after Reload on a tab."), s.is_none_or(|s| s.you_should_know)))
                .child(toggle(tr("Suspicion alerts after each reply"), "claimAutoCheck",
                    tr("Flag Claude claims that appear unsupported. Confirm runs the checkers. Alerts are off in Lite."), s.and_then(|s| s.claim_auto_check.or(s.claim_check)).unwrap_or(false))))
            .child(self.claim_checkers(app, s.and_then(|s| s.claim_checkers.as_deref()), enabled))
    }
}

fn provider_label(provider: &Provider) -> &str {
    match provider {
        Provider::Claude => "Claude",
        Provider::Codex => "Codex",
        Provider::Opencode => "OpenCode",
        Provider::Unknown(name) => name,
    }
}

fn model_provider(app: &Desktop, model: &str) -> Provider {
    if model.starts_with("opencode:") {
        Provider::Opencode
    } else if model.starts_with("claude-")
        || matches!(
            model.split('[').next().unwrap_or(model),
            "default" | "opus" | "sonnet" | "haiku" | "fable"
        )
        || app
            .panel_ui
            .claude_models
            .iter()
            .any(|entry| entry.id == model || entry.alias == model)
    {
        Provider::Claude
    } else {
        Provider::Codex
    }
}

struct ModelChoice {
    id: String,
    alias: String,
    name: String,
    desc: String,
    efforts: Vec<Effort>,
    default_effort: Effort,
}

impl ModelChoice {
    fn matches(&self, id: &str) -> bool {
        self.id == id || self.alias == id
    }
}

fn model_choices(app: &Desktop, provider: &Provider) -> Vec<ModelChoice> {
    let effort_names = |names: &[String]| {
        names
            .iter()
            .filter_map(|s| serde_json::from_value(json!(s)).ok())
            .collect()
    };
    match provider {
        Provider::Claude => app
            .panel_ui
            .claude_models
            .iter()
            .map(|m| ModelChoice {
                id: m.id.clone(),
                alias: m.alias.clone(),
                name: m.name.clone(),
                desc: m.description.lines().next().unwrap_or_default().to_owned(),
                efforts: m.efforts.clone(),
                default_effort: if m.efforts.contains(&Effort::High) {
                    Effort::High
                } else {
                    m.efforts.first().cloned().unwrap_or(Effort::High)
                },
            })
            .collect(),
        Provider::Codex => app
            .panel_ui
            .codex_models
            .iter()
            .map(|m| ModelChoice {
                id: m.id.clone(),
                alias: m.model.clone(),
                name: m.name.clone(),
                desc: m.description.clone(),
                efforts: effort_names(&m.efforts),
                default_effort: serde_json::from_value(json!(m.default_effort))
                    .unwrap_or(Effort::Medium),
            })
            .collect(),
        Provider::Opencode => app
            .panel_ui
            .opencode_models
            .iter()
            .map(|m| ModelChoice {
                id: m.id.clone(),
                alias: m.id.clone(),
                name: m.name.clone(),
                desc: m.provider_name.clone(),
                efforts: effort_names(&m.efforts),
                default_effort: m
                    .default_effort
                    .as_ref()
                    .and_then(|effort| serde_json::from_value(json!(effort)).ok())
                    .unwrap_or(Effort::Medium),
            })
            .collect(),
        _ => Vec::new(),
    }
}

impl Desktop {
    fn set_provider_defaults(
        &mut self,
        provider: &Provider,
        next: Settings,
        cx: &mut Context<Self>,
    ) {
        let field = serde_json::to_value(provider).unwrap_or_default();
        let Some(field) = field.as_str() else { return };
        let mut patch = json!({ "providerDefaults": { (field): &next } });
        if self
            .store
            .settings
            .as_ref()
            .and_then(|s| s.defaults.as_ref())
            .is_some_and(|d| model_provider(self, &d.model) == *provider)
        {
            patch["defaults"] = json!(next);
        }
        self.save_settings_patch(patch, cx);
    }
}

impl SettingsDialog {
    pub(super) fn new_sessions(&self, app: &Desktop, enabled: bool, cx: &Context<Self>) -> Div {
        let provider = &self.provider;
        let state = app.store.settings.as_ref();
        let defaults = state.and_then(|s| {
            s.provider_defaults
                .as_ref()
                .and_then(|d| d.get(provider))
                .or_else(|| {
                    s.defaults
                        .as_ref()
                        .filter(|d| model_provider(app, &d.model) == *provider)
                })
        });
        let dialog = cx.weak_entity();
        let desktop = self.desktop.downgrade();
        let provider_options = [Provider::Claude, Provider::Codex, Provider::Opencode];
        let mut pane =
            div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(field(app, tr("Provider"), "").child(segmented(
                    app,
                    "settings-provider",
                    provider,
                    provider_options.into_iter().map(|p| {
                        let label = provider_label(&p).to_owned();
                        (p, label)
                    }),
                    true,
                    move |provider, _, cx| {
                        let request = match provider {
                            Provider::Codex => ClientMessage::CodexModels,
                            Provider::Opencode => ClientMessage::OpencodeModels,
                            _ => ClientMessage::ClaudeModels,
                        };
                        let _ = dialog.update(cx, |view, cx| {
                            view.provider = provider;
                            view.desktop.update(cx, |app, _| {
                                app.request(request);
                            });
                            cx.notify();
                        });
                    },
                )));
        if let Some(defaults) = defaults {
            let catalog = std::rc::Rc::new(model_choices(app, provider));
            let current = catalog.iter().find(|m| m.matches(&defaults.model));
            let active_model = current.map_or(defaults.model.as_str(), |m| m.id.as_str());
            let modes = [
                (Mode::Default, "Ask", tr("Asks before edits and commands")),
                (
                    Mode::AcceptEdits,
                    "Accept edits",
                    tr("Edits go through, commands ask"),
                ),
                (Mode::Plan, "Plan", tr("Reads and plans, changes nothing")),
                (Mode::Auto, "Auto", tr("A classifier decides each call")),
                (
                    Mode::BypassPermissions,
                    "Bypass",
                    tr("Every new session runs all tools without asking. Each tab can still switch to another mode."),
                ),
            ];
            let palette = app.palette;
            let save = {
                let provider = provider.clone();
                let desktop = desktop.clone();
                move |next, cx: &mut gpui::App| {
                    let _ = desktop
                        .update(cx, |app, cx| app.set_provider_defaults(&provider, next, cx));
                }
            };
            pane = pane.child(field(app, tr("Permission mode"), modes.iter().find(|(mode, _, _)| *mode == defaults.mode)
                .map_or("", |(_, _, hint)| *hint))
                .child(segmented(app, "settings-mode", &defaults.mode, modes.into_iter().map(|(value, label, _)| (value, label)),
                    enabled, { let save = save.clone(); let defaults = defaults.clone();
                    move |mode, window, cx| {
                        if mode == defaults.mode {
                            return;
                        }
                        if mode != Mode::BypassPermissions {
                            return save(Settings { mode, ..defaults.clone() }, cx);
                        }
                        // Bypass runs every tool unasked, so it takes an explicit yes.
                        let (save, defaults) = (save.clone(), defaults.clone());
                        kit::confirm(
                            window, cx, palette,
                            tr("Use Bypass for new sessions?"),
                            Some(tr("Every new session runs all tools without asking. Each tab can still switch to another mode.").into()),
                            tr("Use Bypass"),
                            false,
                            move |_, cx| save(Settings { mode: Mode::BypassPermissions, ..defaults.clone() }, cx),
                        );
                    } })));
            let mut models: Vec<_> = catalog
                .iter()
                .map(|m| (m.id.clone(), m.name.clone()))
                .collect();
            if *provider == Provider::Codex {
                models.insert(0, (String::new(), tr("Provider default").to_owned()));
            }
            if *provider == Provider::Opencode && !models.is_empty() {
                models.insert(0, ("opencode:".to_owned(), tr("Provider default").to_owned()));
            }
            if !models.iter().any(|(id, _)| id == active_model) {
                models.push((active_model.to_owned(), active_model.to_owned()));
            }
            let label = if matches!(active_model, "" | "opencode:") {
                tr("Provider default")
            } else {
                current.map_or_else(
                    || match active_model {
                        "claude-opus-5-5" => "Opus 5.5",
                        "claude-sonnet-5-5" => "Sonnet 5.5",
                        "claude-haiku-5-5" => "Haiku 5.5",
                        "claude-fable-5-2" => "Fable 5.2",
                        other => other,
                    },
                    |m| &m.name,
                )
            };
            let efforts = current
                .map(|model| model.efforts.clone())
                .unwrap_or_else(|| {
                    // The web's fallback lists: Claude has no Ultra, Codex goes up to it.
                    let mut efforts = vec![Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh, Effort::Max];
                    match provider {
                        Provider::Claude => efforts,
                        Provider::Codex => {
                            efforts.push(Effort::Ultra);
                            efforts
                        }
                        _ => Vec::new(),
                    }
                });
            pane = pane.child(
                field(app, tr("Model"), current.map_or("", |m| &m.desc)).child(menu(
                    app,
                    "settings-model",
                    label,
                    models,
                    active_model,
                    enabled,
                    None,
                    {
                        let save = save.clone();
                        let defaults = defaults.clone();
                        let catalog = catalog.clone();
                        move |model, cx| {
                            let mut next = defaults.clone();
                            next.model = model.to_owned();
                            if let Some(choice) = catalog.iter().find(|item| item.id == model)
                                && !choice.efforts.is_empty()
                                && !choice.efforts.contains(&next.effort)
                            {
                                next.effort = choice.default_effort.clone();
                            }
                            save(next, cx);
                        }
                    },
                )),
            );
            if !efforts.is_empty() {
                let effort_hint = match defaults.effort {
                    Effort::Low => tr("Quick answers"),
                    Effort::Medium => tr("Balanced"),
                    Effort::High => tr("Thinks it through"),
                    Effort::Xhigh => tr("Very thorough, slower"),
                    Effort::Max => tr("Everything it has"),
                    Effort::Ultra => tr("Deepest, hands parts to helper agents"),
                    _ => "",
                };
                pane = pane.child(field(app, tr("Effort"), effort_hint).child(segmented(
                    app,
                    "settings-effort",
                    &defaults.effort,
                    efforts.into_iter().map(|effort| {
                        let wire = json!(effort);
                        (effort, wire.as_str().unwrap_or_default().to_owned())
                    }),
                    enabled,
                    {
                        let save = save.clone();
                        let defaults = defaults.clone();
                        move |effort, _, cx| {
                            save(
                                Settings {
                                    effort,
                                    ..defaults.clone()
                                },
                                cx,
                            )
                        }
                    },
                )));
            }
            let fast = |m: &crate::protocol::CodexModel| {
                m.service_tiers
                    .as_ref()
                    .is_some_and(|tiers| tiers.iter().any(|t| t.id == "priority"))
            };
            if *provider == Provider::Codex {
                let available = app
                    .panel_ui
                    .codex_models
                    .iter()
                    .find(|m| {
                        m.id == defaults.model
                            || m.model == defaults.model
                            || (defaults.model.is_empty() && m.is_default)
                    })
                    .is_some_and(fast);
                let current = defaults.speed.as_ref().unwrap_or(&CodexSpeed::Standard);
                let mut options = vec![(CodexSpeed::Standard, tr("Standard"))];
                if available {
                    options.push((CodexSpeed::Fast, tr("Fast")));
                }
                if !available && *current == CodexSpeed::Fast {
                    options.push((CodexSpeed::Fast, tr("Fast unavailable")));
                }
                pane = pane.child(
                    field(
                        app,
                        tr("Speed"),
                        tr("Fast increases usage. Applies to new Codex sessions."),
                    )
                    .child(segmented(
                        app,
                        "settings-speed",
                        current,
                        options,
                        enabled,
                        {
                            let save = save.clone();
                            let defaults = defaults.clone();
                            move |speed, _, cx| {
                                if speed == CodexSpeed::Standard || available {
                                    save(
                                        Settings {
                                            speed: Some(speed),
                                            ..defaults.clone()
                                        },
                                        cx,
                                    );
                                }
                            }
                        },
                    )),
                );
            }
            if *provider != Provider::Opencode
                && app.panel_ui.codex_agent_fast.map_or_else(
                    || app.panel_ui.codex.as_ref().is_some_and(|s| s.installed),
                    |(installed, _)| installed,
                )
            {
                let available = app
                    .panel_ui
                    .codex_agent_fast
                    .is_some_and(|(_, available)| available);
                let current = defaults
                    .codex_agent_speed
                    .as_ref()
                    .unwrap_or(&CodexSpeed::Standard);
                pane = pane.child(
                    field(
                        app,
                        tr("Codex agents speed"),
                        if available {
                            tr("Fast uses more of your Codex plan.")
                        } else if app.panel_ui.codex_agent_fast.is_some() {
                            tr("Fast is unavailable for the default Codex agent model.")
                        } else {
                            tr("Checking Fast availability…")
                        },
                    )
                    .child(segmented(
                        app,
                        "settings-agent-speed",
                        current,
                        [
                            (CodexSpeed::Standard, tr("Standard")),
                            (CodexSpeed::Fast, tr("Fast")),
                        ],
                        enabled,
                        {
                            let defaults = defaults.clone();
                            move |speed, _, cx| {
                                if speed == CodexSpeed::Standard || available {
                                    save(
                                        Settings {
                                            codex_agent_speed: Some(speed),
                                            ..defaults.clone()
                                        },
                                        cx,
                                    );
                                }
                            }
                        },
                    )),
                );
            }
        } else {
            pane = pane.child(if state.is_some() {
                hint(app, tr("Restart tarcsweb to edit these here."))
            } else {
                skeleton(app, 320., 140.)
            });
        }
        if let Some(browser) = state.and_then(|s| s.browser_default.as_ref()) {
            let copy = match browser {
                BrowserDefault::Background => tr("The Browser panel, with no window"),
                BrowserDefault::Chrome => tr("Your Chrome, through Claude in Chrome"),
                _ => tr("The first browser task asks"),
            };
            pane = pane.child(
                field(app, tr("Browser for agents"), copy).child(self.setting_segments(
                    app,
                    "browserDefault",
                    json!(browser),
                    choices(&[
                        (tr("Ask"), "ask"),
                        (tr("Always background"), "background"),
                        (tr("Always my Chrome"), "chrome"),
                    ]),
                    enabled,
                )),
            );
        }
        if let Some(visual) = state.and_then(|s| s.visual_build.as_ref()) {
            let copy = match visual {
                VisualBuild::Here => {
                    tr("Claude builds them in its own turn, so the chat waits. Applies to every session at once.")
                }
                VisualBuild::Background => {
                    tr("A subagent builds them and the chat stays free; they take a bit longer. Applies to every session at once.")
                }
                _ => {
                    tr("Pictures, prototypes and replays ask first. Applies to every session at once.")
                }
            };
            pane = pane.child(
                field(app, tr("Build visuals"), copy).child(self.setting_segments(
                    app,
                    "visualBuild",
                    json!(visual),
                    choices(&[
                        (tr("Ask every time"), "ask"),
                        (tr("In the conversation"), "here"),
                        (tr("In the background"), "background"),
                    ]),
                    enabled,
                )),
            );
        }
        if let Some(commander) = state.and_then(|s| s.commander) {
            pane = pane.child(card(app).child(self.appearance_switch(app, tr("Commander"),
                tr("On: one session that reads your other sessions, sends them messages, opens new ones and gets their reports. It works in its own folder, outside your projects. Off: it stops and closes, and reports from other sessions are ignored until you turn it on. Its conversation stays saved."),
                commander, enabled, |app, on, cx| app.set_server_setting("commander", json!(on), cx))));
        }
        pane
    }
}
