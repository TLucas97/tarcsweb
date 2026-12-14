use crate::i18n::{tr, trf};
use super::*;
use crate::protocol::{
    ClaimChecker, CodexSpeed, Effort, Mode, Provider, Settings,
    SettingsViewRecapRenderer,
};
use crate::theme::dialog as kit;
use gpui::{Div, FontWeight};
use gpui_component::Selectable as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::panels) struct Field {
    pub(in crate::panels) pane: Pane,
    pub(in crate::panels) label: &'static str,
}

// The same constants label rows and route palette results.
macro_rules! fields {
    ($($id:ident: $pane:ident, $label:literal;)*) => {
        impl Field {
            $(pub(in crate::panels) const $id: Self = Self { pane: Pane::$pane, label: $label };)*
            pub(in crate::panels) const ALL: &[Self] = &[$(Self::$id,)*];
        }
    }
}

fields! {
    RELAY: General, "Link relay";
    AWAKE: General, "Keep the computer awake while agents work";
    ENGINE: General, "View engine";
    ASK_ENGINE: General, "Ask which engine to use at startup";
    DESKTOP: Integrations, "Desktop app";
    LITE: General, "Lite mode";
    AGENT_LANGUAGE: General, "Agent language";
    FONT: Text, "App";
    MESSAGES: Text, "Messages";
    CURSOR: Details, "App cursor";
    INPUT: Voice, "Voice input (hold Space)";
    ROBOT: Details, "Robot";
    THEME: Appearance, "Theme";
    SIZE: Text, "Text size";
    BACKGROUND: Appearance, "Background";
    REPLIES: Text, "Replies";
    RIPPLE: Details, "Click ripple";
    LANGUAGE: General, "Interface language";
    CALL: Voice, "Voice call";
    RECAP: Voice, "Recap voice";
    CODEX_RECAP: Voice, "Codex recap voice";
    LISTEN: Voice, "Listen button on replies";
    PROVIDER: NewSessions, "Provider";
    MODEL: NewSessions, "Model";
    MODE: NewSessions, "Permission mode";
    EFFORT: NewSessions, "Effort";
    SPEED: NewSessions, "Speed";
    AGENT_SPEED: NewSessions, "Codex agents speed";
    BROWSER: NewSessions, "Browser for agents";
    VISUAL: NewSessions, "Build visuals";
    CLEANUP: Context, "Clean up inactive session groups";
    HANDOFF: Context, "Handoff and compact at";
    IDLE: Context, "Hand off idle sessions";
    CODE: Context, "Code Mode";
    HOOKS: Context, "Let hooks swap commands in Code Mode";
    REASONING: Helpers, "Show Claude's reasoning";
    TUTOR: Helpers, "Tutor";
    NOTES: Helpers, "Side notes (You should know)";
    ALERTS: Helpers, "Suspicion alerts after each reply";
    CHECKERS: Helpers, "Claim checkers";
    WORK: Sounds, "While agents work";
    WORK_VOLUME: Sounds, "Work sound volume";
    VOICE: Sounds, "Robot voice";
    VOICE_VOLUME: Sounds, "Voice volume";
    EFFECTS: Sounds, "Other sound effects";
    NOTICES: Alerts, "Desktop notifications";
    PHONE: Alerts, "Push to my phone";
    TERMINAL: Integrations, "Connect terminal sessions";
    FOLDER: Integrations, "Add to the folder menu";
}

impl Field {
    pub(in crate::panels) fn words(self) -> &'static str {
        match self {
            Self::LANGUAGE => "language ui",
            Self::AGENT_LANGUAGE => "language reply prompt agent",
            Self::FONT | Self::MESSAGES => tr("Fonts"),
            _ => "",
        }
    }

    pub(in crate::panels) fn available(self, app: &Desktop) -> bool {
        let settings = app.store.settings.as_ref();
        match self {
            Self::VOICE_VOLUME | Self::WORK_VOLUME => !app.lite_mode(),
            Self::HOOKS => settings.is_some_and(|s| s.code_mode == Some(true)),
            Self::CODEX_RECAP => settings.and_then(|s| s.recap_renderer.as_ref()) == Some(&SettingsViewRecapRenderer::Codex),
            Self::ENGINE | Self::ASK_ENGINE => settings.is_none_or(|s| s.engines.is_some()),
            Self::BROWSER => settings.is_none_or(|s| s.browser_default.is_some()),
            Self::VISUAL => settings.is_none_or(|s| s.visual_build.is_some()),
            Self::AGENT_SPEED => app.panel_ui.codex_agent_fast.map_or_else(
                || app.panel_ui.codex.as_ref().is_some_and(|s| s.installed),
                |(installed, _)| installed,
            ),
            _ => true,
        }
    }
}

#[derive(IntoElement)]
pub(super) struct List {
    palette: Palette,
    rows: Vec<AnyElement>,
}

impl List {
    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl ParentElement for List {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

impl RenderOnce for List {
    fn render(self, _: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        let p = self.palette;
        let mut list = div().flex().flex_col().rounded(px(12.)).bg(p.soft).border_1().border_color(p.line);
        for (index, row) in self.rows.into_iter().enumerate() {
            if index > 0 {
                list = list.child(div().flex_none().h(px(1.)).bg(p.line));
            }
            list = list.child(row);
        }
        list
    }
}

pub(super) fn list(app: &Desktop) -> List {
    List { palette: app.palette, rows: Vec::new() }
}

pub(super) fn row() -> Div {
    div().flex().flex_col().min_w_0().min_h(px(52.)).justify_center()
        .px(px(16.)).py(px(13.)).gap(px(12.))
}

#[derive(IntoElement)]
pub(super) struct Help {
    pub palette: Palette,
    pub label: &'static str,
    pub hint: SharedString,
    pub heading: Option<f32>,
}

impl RenderOnce for Help {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let p = self.palette;
        let focus = window.use_keyed_state((gpui::ElementId::from("settings-help"), SharedString::from(self.label)),
            cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone();
        let bounds = window.use_keyed_state((gpui::ElementId::from("settings-help-bounds"), SharedString::from(self.label)),
            cx, |_, _| Rc::new(Cell::new(None::<gpui::Bounds<gpui::Pixels>>))).read(cx).clone();
        let anchor = bounds.get().filter(|_| focus.is_focused(window) && window.last_input_was_keyboard());
        let hint = self.hint;
        let hover = hint.clone();
        let label = self.label;
        div().id(&focus).relative().flex_none()
            .track_focus(&focus).aria_description(hint.clone())
            .focus_visible(|el| el.shadow(SettingsDialog::focus_ring(p)))
            .tooltip_show_delay(std::time::Duration::from_millis(450))
            .tooltip(move |window, cx| crate::theme::Tip::new(hover.clone()).build(window, cx))
            .map(|el| if let Some(size) = self.heading {
                el.role(Role::Heading).aria_label(label).rounded(px(3.))
                    .font_weight(FontWeight::SEMIBOLD).text_size(px(size)).line_height(px(size * 1.35)).child(label)
            } else {
                el.role(Role::Button).aria_label(trf("More about {label}", &[("label", &label)]))
                    .size(px(16.)).rounded_full().border(px(1.3)).border_color(p.faint)
                    .flex().items_center().justify_center().cursor_pointer()
                    .text_color(p.muted).text_size(px(10.5)).line_height(px(13.))
                    .font_weight(FontWeight::SEMIBOLD).child("i")
                    .on_click(move |_, window, cx| {
                        focus.focus(window, cx);
                        cx.stop_propagation();
                    })
            })
            .child(gpui::canvas(move |rect, _, _| bounds.set(Some(rect)), |_, _, _, _| {})
                .absolute().inset_0())
            .when_some(anchor, |el, rect| el.child(
                gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopLeft)
                    .attach(rect, gpui::Anchor::BottomLeft).offset(gpui::point(px(0.), px(8.)))
                    .snap_to_window_with_margin(px(8.)).child(
                        div().id("settings-keyboard-tip").role(Role::Tooltip).bg(p.ink).text_color(p.bg)
                            .text_size(px(13.)).line_height(px(18.)).font_weight(FontWeight::NORMAL)
                            .max_w(px(320.)).whitespace_normal().rounded(px(8.)).px(px(10.)).py(px(7.)).child(hint)
                    )).with_priority(gpui_base::POPUP_PRIORITY + 1)
            ))
    }
}

pub(super) fn caption(p: Palette, label: &'static str, hint: SharedString, line: &str) -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().min_w_0().text_size(px(14.5)).line_height(px(20.)).child(label))
            .when(!hint.is_empty(), |el| el.child(Help { palette: p, label, hint, heading: None })))
        .when(!line.is_empty(), |el| el.child(div().text_size(px(12.5)).line_height(px(17.))
            .text_color(p.muted).child(line.to_owned())))
}

impl SettingsDialog {
    // Account sections share this container with the other settings groups.
    pub(in crate::panels) fn grid(&self) -> Div {
        div().flex().flex_col().gap(px(28.)).w_full()
    }

    pub(super) fn group(&self, app: &Desktop, title: &'static str) -> Div {
        let hint = match title {
            "Terminal sessions" => app.panel_ui.integrations.hook_path()
                .map(|path| format!("{} {}", tr("Hooks live in"), tilde(app, path))),
            "Folder menu" => Some(tr("Needs tarcsweb running when you click").to_owned()),
            _ => None,
        };
        let title = tr(title);
        let heading = div().flex().items_center().gap(px(6.)).text_color(app.palette.muted)
            .text_size(px(13.)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD);
        div().flex().flex_col().gap(px(10.)).child(match hint {
            Some(text) => heading.child(Help { palette: app.palette, label: title, hint: text.into(), heading: Some(13.) }),
            None if title == tr("Background") && app.lite_mode() && app.panel_ui.preferences.backdrop.animated() => heading.child(title)
                .child(Help { palette: app.palette, label: title, heading: None,
                    hint: tr("Fewer animations, sounds and effects.").into() }),
            None => heading.child(title),
        })
    }

    pub(super) fn highlight(&self, app: &Desktop, field: Field, card: Div) -> Div {
        if self.target != Some(field) {
            return card;
        }
        let scroll = self.pane_scroll.clone();
        let revealed = self.revealed.clone();
        card.relative()
            .child(div().absolute().inset_0().rounded(px(11.)).border_1().border_color(app.palette.accent))
            .child(gpui::canvas(move |bounds, window, _| {
                if !revealed.replace(true) {
                    window.on_next_frame(move |window, _| {
                        let delta = bounds.top() - scroll.bounds().top() - px(16.);
                        if delta > px(0.) {
                            scroll.set_offset(gpui::point(px(0.), -delta));
                        }
                        window.refresh();
                    });
                }
            }, |_, _, _, _| {}).absolute().inset_0())
    }

    pub(super) fn setting(&self, app: &Desktop, field: Field) -> Div {
        self.highlight(app, field, row())
    }

    pub(super) fn labeled(&self, app: &Desktop, field: Field) -> Div {
        let hint = match field {
            Field::LANGUAGE => tr("Menus, buttons and settings in the tarcsweb window."),
            Field::AGENT_LANGUAGE => tr("The language agents reply and write in. Applies to new sessions, or after Reload on a tab."),
            Field::MESSAGES => tr("Messages covers replies, your messages and the composer. Code stays monospace."),
            Field::CALL => tr("The voice Codex speaks in on a voice call. Applies to the next call."),
            Field::RECAP => tr("The voice used by Listen on replies and replays. Local voice is the default and fallback."),
            Field::CODEX_RECAP => tr("Uses your signed-in Codex account. Separate from the voice of calls."),
            Field::SPEED => tr("Fast increases usage. Applies to new Codex sessions."),
            Field::REPLIES if app.panel_ui.preferences.reply_style() == Some(ReplyStyle::Summary) =>
                tr("Full answers, with a TL;DR on top of long ones."),
            Field::REPLIES => tr("Short answers. Click an underlined phrase to grow it in place."),
            Field::VOICE_VOLUME => tr("Also sets voice recaps and sound effects."),
            _ => "",
        };
        let line = if field == Field::SIZE { tr("Conversation, composer and reader.") } else { "" };
        self.setting(app, field)
            .when(!matches!(field, Field::MODE | Field::VISUAL | Field::SIZE), |r| {
                r.flex_row().items_center().justify_between().gap(px(16.))
            })
            .child(caption(app.palette, tr(field.label), hint.into(), line).flex_initial())
    }
}

pub(in crate::panels) fn card(app: &Desktop) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(16.))
        .py(px(13.))
        .min_h(px(52.))
        .rounded(px(12.))
        .border_1()
        .border_color(app.palette.line)
        .bg(app.palette.soft)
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
        .bg(app.palette.line2)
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

fn checker_label(label: String) -> Div {
    div().flex().flex_col().gap(px(9.)).min_w_0()
        .child(div().font_weight(FontWeight::MEDIUM).text_size(px(15.)).child(label))
}

fn segmented<T: PartialEq + Clone + 'static>(
    app: &Desktop,
    id: &'static str,
    current: &T,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>, impl Into<SharedString>)>,
    enabled: bool,
    action: impl Fn(T, &mut Window, &mut gpui::App) + Clone + 'static,
) -> Div {
    let p = app.palette;
    div()
        .flex()
        .flex_none().max_w_full()
        .flex_wrap()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(10.))
        .bg(p.hover)
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(index, (value, label, help))| {
                    let action = action.clone();
                    let selected = &value == current;
                    let label = label.into();
                    let help = help.into();
                    Button::new((id, index)).cursor_pointer()
                        .ghost()
                        .tooltip(if help.is_empty() { label.clone() } else { help })
                        .h(px(28.))
                        .px(px(12.))
                        .rounded(px(7.))
                        .text_color(if selected { p.ink } else { p.muted })
                        // `selected` skips the ghost hover, so the active pill stays under the pointer like the web.
                        .selected(selected)
                        .when(selected, |button| {
                            button.bg(p.surface).border_1().border_color(p.line)
                        })
                        .accessibility_label(label.clone())
                        .child(div().text_size(px(13.)).child(label))
                        .disabled(!enabled)
                        .on_click(move |_, window, cx| action(value.clone(), window, cx))
                }),
        )
}

fn menu(
    app: &Desktop,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    help: impl Into<SharedString>,
    options: Vec<(String, String, String)>,
    current: &str,
    enabled: bool,
    voice_preview: Option<WeakEntity<Desktop>>,
    action: impl Fn(&str, &mut gpui::App) + Clone + 'static,
) -> impl IntoElement {
    let current = current.to_owned();
    let close_preview = voice_preview.clone();
    let help = help.into();
    Button::new(id).cursor_pointer()
        .outline()
        .bg(app.palette.surface)
        .border_color(app.palette.line)
        .w(px(220.)).max_w_full()
        .h(px(34.))
        .rounded(px(10.))
        .justify_between()
        .text_size(px(13.5))
        .dropdown_caret(true)
        .label(label.into())
        .when(!help.is_empty(), |button| button.tooltip(help))
        .disabled(!enabled)
        .dropdown_menu(move |parent, _, _| {
            options.iter().fold(parent, |parent, (value, label, detail)| {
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
                } else if !detail.is_empty() {
                    let (name, detail) = (label.clone(), detail.clone());
                    PopupMenuItem::element(move |_, _| {
                        let detail = detail.clone();
                        div().id(name.clone()).w_full().aria_description(detail.clone())
                            .tooltip(move |window, cx| crate::theme::Tip::new(detail.clone()).build(window, cx))
                            .child(name.clone())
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
        let panel = self.setting(app, Field::CHECKERS);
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
        let panel = panel.child(div().flex().flex_col().gap(px(14.)).children(rows.iter().enumerate().map(|(i, row)| {
            let models = available(&row.provider, i);
            let current = models.iter().find(|m| m.matches(&row.model));
            let model_label = current.map_or(row.model.as_str(), |m| &m.name);
            let current_id = current.map_or(row.model.as_str(), |m| &m.id);
            let mut model_options: Vec<_> = models
                .iter()
                .map(|m| (m.id.clone(), m.name.clone(), m.desc.clone()))
                .collect();
            if current.is_none() {
                model_options.insert(0, (row.model.clone(), row.model.clone(), String::new()));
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
            div().flex().flex_wrap().items_end().gap(px(12.))
                .child(
                    checker_label(trf("Checker {n} provider", &[("n", &(i + 1))])).child(menu(
                        app,
                        ("checker-provider", i),
                        provider_label(&row.provider),
                        tr("Choose up to four models to check Claude replies."),
                        providers
                            .iter()
                            .map(|(name, _)| (name.clone(), name.clone(), String::new()))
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
                    checker_label(trf("Checker {n} model", &[("n", &(i + 1))])).child(menu(
                        app,
                        ("checker-model", i),
                        model_label,
                        current.map_or("", |m| &m.desc),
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
        })));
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
                        .tooltip(tr("Choose up to four models to check Claude replies."))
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
        self.grid().children(
            [("The essentials", ESSENTIALS), ("More", MORE)]
                .into_iter()
                .enumerate()
                .map(|(group, (label, clips))| {
                    self.group(app, label)
                        .child(list(app).children(clips.iter().enumerate().map(
                            |(row, &(id, title, blurb))| {
                                let url = app.web_url().map(|url| format!("{url}/tour/{id}.webm"));
                                let index = if group == 0 { row } else { ESSENTIALS.len() + row };
                                let focus = self.tour_focus.clone();
                                Button::new(format!("tour-{id}")).cursor_pointer()
                                    .ghost()
                                    .w_full()
                                    .h(px(52.))
                                    .px(px(16.))
                                    .justify_start()
                                    .disabled(url.is_none())
                                    .track_focus(&self.tour_focus[index])
                                    .child(self.in_view(&self.tour_focus[index]))
                                    .accessibility_label(tr(title))
                                    .tooltip(tr(blurb))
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
                                                    ),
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

    // Where the pane's choices live, shown as the pane title's tooltip instead of a footer line (web: WhereCtx).
    pub(super) fn where_saved(&self, app: &Desktop) -> Option<String> {
        let (label, detail) = match self.pane {
            Pane::Appearance | Pane::Details | Pane::Text => (Some(tr("Saved on this desktop only")), None),
            Pane::Tour => (Some(tr("Arrow keys move between clips")), None),
            Pane::Integrations => (None, None),
            Pane::Account => app.panel_ui.connect.as_ref().map_or((None, None), |status| {
                let version = status.cli.as_ref().and_then(|cli| cli.version.as_deref());
                (Some(tr("Shared with the claude CLI")), version.map(|version| format!("· claude {version}")))
            }),
            _ => app
                .store
                .settings
                .as_ref()
                .map_or((None, None), |s| (Some(tr("Saved to")), Some(tilde(app, &s.path)))),
        };
        label.map(|label| match detail {
            Some(detail) => format!("{label} {detail}"),
            None => label.to_owned(),
        })
    }

    fn setting_segments(
        &self,
        app: &Desktop,
        key: &'static str,
        current: Value,
        choices: Vec<(String, Value, String)>,
        enabled: bool,
    ) -> Div {
        let desktop = self.desktop.downgrade();
        segmented(
            app,
            key,
            &current,
            choices.into_iter().map(|(label, value, help)| (value, label, help)),
            enabled,
            move |value, _, cx| {
                let _ = desktop.update(cx, |app, cx| app.set_server_setting(key, value, cx));
            },
        )
    }

    pub(super) fn languages(&self, app: &Desktop, enabled: bool) -> Div {
        let settings = app.store.settings.as_ref();
        let language = settings.map_or(&ConfigLanguage::En, |s| &s.language);
        let agent = settings.and_then(|s| s.agent_language.as_ref()).unwrap_or(language);
        self.group(app, "Language").child(list(app).children([
            (Field::LANGUAGE, "language", language),
            (Field::AGENT_LANGUAGE, "agentLanguage", agent),
        ].into_iter().map(|(field, key, current)| {
            self.labeled(app, field).child(self.setting_segments(app, key, json!(current),
                choices(&[(tr("English"), "en", ""), (tr("Português (Brasil)"), "pt-BR", "")]), enabled))
        })))
    }

    pub(super) fn voice(&self, app: &Desktop, enabled: bool) -> Div {
        let settings = app.store.settings.as_ref();
        let desktop = self.desktop.downgrade();
        let recap = settings.and_then(|s| s.recap_renderer.as_ref())
            == Some(&SettingsViewRecapRenderer::Codex);
        let voice_picker = |key: &'static str, for_recap| {
            let options = voice_options(app)
                .into_iter()
                .map(|(label, value)| (value.as_str().unwrap_or_default().to_owned(), label, String::new()))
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
            div().w(px(220.)).max_w_full().child(menu(
                app,
                key,
                voice_label(active_voice(settings, for_recap)),
                if for_recap {
                    tr("Uses your signed-in Codex account. Separate from the voice of calls.")
                } else {
                    tr("The voice Codex speaks in on a voice call. Applies to the next call.")
                },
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
        let rows = list(app)
            .child(self.labeled(app, Field::CALL).child(voice_picker("callVoice", false)))
            .child(self.labeled(app, Field::RECAP)
                .child(self.setting_segments(app, "recapRenderer", json!(if recap { "codex" } else { "kokoro" }),
                    choices(&[
                        (tr("Local"), "kokoro", tr("The voice used by Listen on replies and replays. Local voice is the default and fallback.")),
                        ("Codex", "codex", tr("Uses your signed-in Codex account. Separate from the voice of calls.")),
                    ]), enabled)))
            .when(recap, |pane| pane.child(self.labeled(app, Field::CODEX_RECAP).child(voice_picker("recapVoice", true))))
            .child(self.setting(app, Field::LISTEN).child(self.appearance_switch(app, Field::LISTEN.label,
                if app.lite_mode() { tr("Off in Lite") } else { tr("Reads a summary of the reply.") },
                app.store.voice_on, enabled && !app.lite_mode(),
                |app, on, _| { app.request(ClientMessage::VoiceSet { on }); })))
            .child(self.setting(app, Field::INPUT).child(self.appearance_switch(app, Field::INPUT.label,
                tr("Voice: click to dictate, or hold Space while typing"),
                app.panel_ui.preferences.voice_input, app.stress.is_none(), |app, on, cx| {
                    app.panel_ui.preferences.voice_input = on;
                    if !on {
                        app.end_dictation_hold(true, cx);
                    }
                    app.save_native_preferences();
                    cx.notify();
                })));
        self.group(app, "Voice").child(rows)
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
        let toggle = |field: Field, key, copy, on| {
            self.setting(app, field).child(self.appearance_switch(app, field.label, copy, on, enabled, move |app, on, cx| {
                app.set_server_setting(key, json!(on), cx)
            }))
        };
        if self.pane == Pane::Helpers {
            return self.grid()
                .child(self.group(app, "In the conversation").child(list(app)
            .child(toggle(Field::REASONING, "showReasoning",
                tr("Show Claude’s reasoning summaries in the conversation. Claude starts or stops requesting summaries in new sessions or after Reload on a tab."),
                s.and_then(|s| s.show_reasoning).unwrap_or(true)))
            .child(toggle(Field::TUTOR, "tutor", "", s.and_then(|s| s.tutor).unwrap_or(true)))
            .child(toggle(Field::NOTES, "youShouldKnow",
                tr("A side agent reads the session and adds heads-up notes about things you or Claude might miss. It uses your plan's usage. Applies to new sessions, or after Reload on a tab."), s.is_none_or(|s| s.you_should_know)))
            .child(toggle(Field::ALERTS, "claimAutoCheck",
                tr("Flag Claude claims that appear unsupported. Confirm runs the checkers. Alerts are off in Lite."), s.and_then(|s| s.claim_auto_check.or(s.claim_check)).unwrap_or(false)))))
                .child(self.group(app, "Claim checkers").child(list(app)
                    .child(self.claim_checkers(app, s.and_then(|s| s.claim_checkers.as_deref()), enabled))));
        }
        let mut sizes = vec![200_000., 350_000., 500_000., 750_000.];
        if let Some(at) = at
            && !sizes.contains(&at)
        {
            sizes.push(at);
            sizes.sort_by(f64::total_cmp);
        }
        let mut options: Vec<_> = sizes
            .into_iter()
            .map(|n| {
                let label = token_label(n);
                let help = trf("When a turn ends past {count} tokens, Claude writes a handoff note and the session compacts with it. Models with a smaller context window use their own auto-compact.", &[("count", &label)]);
                (label, json!(n as u64), help)
            })
            .collect();
        options.push((tr("Off").into(), json!(false), tr("No handoff. Claude Code's own auto-compact runs when the context is nearly full.").into()));
        let code = s.and_then(|s| s.code_mode).unwrap_or(false);
        let current = at.map_or(json!(false), |n| json!(n as u64));
        let help = options.iter().find(|(_, value, _)| value == &current).map(|(_, _, help)| help.clone()).unwrap_or_default();
        self.group(app, "Context").child(list(app)
            .child(self.setting(app, Field::HANDOFF).flex_row().items_center().justify_between()
                .child(caption(app.palette, tr(Field::HANDOFF.label), help.into(), ""))
                .child(self.setting_segments(app, "handoffAt", current, options, enabled)))
            .child(toggle(Field::IDLE, "idleHandoff",
                tr("Applies to Claude sessions over 200k tokens with a 1-hour prompt cache. The handoff runs shortly before the cache expires and uses some of your plan's usage."),
                s.and_then(|s| s.idle_handoff).unwrap_or(true)))
            .child(toggle(Field::CLEANUP, "groupAutoCleanup",
                tr("Remove group summaries after 30 days of inactivity. A notice appears after 23 days. Conversations and worktrees are kept."), s.is_none_or(|s| s.group_auto_cleanup)))
            .child(toggle(Field::CODE, "codeMode",
                tr("Claude writes one JavaScript program that runs several shell, read and search calls in a single step, so fewer rounds re-read the conversation. Every call inside still goes through your hooks and permission rules. Grep and Glob are off. In Bypass, Bash only starts background processes; in other modes, commands that need your approval run through Bash as usual. Applies to new sessions, or after Reload on a tab."), code))
            .when(code, |c| c.child(toggle(Field::HOOKS, "codeHookRewrites",
                tr("Some hooks run a different command in place of the one Claude wrote, for example to shorten its output. Inside Code Mode programs that can change the output a program reads. Turn this off to run commands as written there; hooks can still block them, and Bash outside Code Mode is not affected."),
                s.and_then(|s| s.code_hook_rewrites).unwrap_or(true)))))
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
        let mut pane = list(app)
                .child(self.labeled(app, Field::PROVIDER).child(segmented(
                    app,
                    "settings-provider",
                    provider,
                    provider_options.into_iter().map(|p| {
                        let label = provider_label(&p).to_owned();
                        (p, label, "")
                    }),
                    true,
                    move |provider, _, cx| {
                        let request = match provider {
                            Provider::Codex => ClientMessage::CodexModels,
                            Provider::Opencode => ClientMessage::OpencodeModels,
                            _ => ClientMessage::ClaudeModels { account_id: None },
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
            let permission = self.labeled(app, Field::MODE)
                .child(segmented(app, "settings-mode", &defaults.mode, modes.into_iter().map(|(value, label, help)| (value, tr(label), help)),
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
                    } }));
            let mut models: Vec<_> = catalog
                .iter()
                .map(|m| (m.id.clone(), m.name.clone(), m.desc.clone()))
                .collect();
            if *provider == Provider::Codex {
                models.insert(0, (String::new(), tr("Provider default").to_owned(), String::new()));
            }
            if *provider == Provider::Opencode && !models.is_empty() {
                models.insert(0, ("opencode:".to_owned(), tr("Provider default").to_owned(), String::new()));
            }
            if !models.iter().any(|(id, _, _)| id == active_model) {
                models.push((active_model.to_owned(), active_model.to_owned(), String::new()));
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
                self.setting(app, Field::MODEL).flex_row().items_center().justify_between()
                    .child(caption(app.palette, tr(Field::MODEL.label), "".into(), current.map_or("", |m| &m.desc)))
                    .child(menu(
                    app,
                    "settings-model",
                    label,
                    current.map_or("", |m| &m.desc),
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
            ).child(permission);
            if !efforts.is_empty() {
                let labels = efforts.iter().map(|effort| json!(effort).as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>();
                pane = pane.child(self.labeled(app, Field::EFFORT)
                    .child(segmented(
                    app,
                    "settings-effort",
                    &defaults.effort,
                    efforts.into_iter().zip(labels).map(|(effort, label)| {
                        let help = match effort {
                            Effort::Low => tr("Quick answers"),
                            Effort::Medium => tr("Balanced"),
                            Effort::High => tr("Thinks it through"),
                            Effort::Xhigh => tr("Very thorough, slower"),
                            Effort::Max => tr("Everything it has"),
                            Effort::Ultra => tr("Deepest, hands parts to helper agents"),
                            _ => "",
                        };
                        (effort, label, help)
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
                    self.labeled(app, Field::SPEED)
                    .child(segmented(
                        app,
                        "settings-speed",
                        current,
                        options.into_iter().map(|(speed, label)| (speed, label, tr("Fast increases usage. Applies to new Codex sessions."))),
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
            if *provider != Provider::Opencode && Field::AGENT_SPEED.available(app) {
                let available = app
                    .panel_ui
                    .codex_agent_fast
                    .is_some_and(|(_, available)| available);
                let current = defaults
                    .codex_agent_speed
                    .as_ref()
                    .unwrap_or(&CodexSpeed::Standard);
                let help = if available {
                    tr("Fast uses more of your Codex plan.")
                } else if app.panel_ui.codex_agent_fast.is_some() {
                    tr("Fast is unavailable for the default Codex agent model.")
                } else {
                    tr("Checking Fast availability…")
                };
                pane = pane.child(
                    self.setting(app, Field::AGENT_SPEED).flex_row().items_center().justify_between()
                    .child(caption(app.palette, tr(Field::AGENT_SPEED.label), help.into(), ""))
                    .child(segmented(
                        app,
                        "settings-agent-speed",
                        current,
                        [
                            (CodexSpeed::Standard, tr("Standard"), ""),
                            (CodexSpeed::Fast, tr("Fast"), help),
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
        let groups = self.grid().child(self.group(app, "New sessions").child(pane));
        let mut pane = list(app);
        if let Some(browser) = state.and_then(|s| s.browser_default.as_ref()) {
            pane = pane.child(
                self.labeled(app, Field::BROWSER).child(self.setting_segments(
                    app,
                    "browserDefault",
                    json!(browser),
                    choices(&[
                        (tr("Panel"), "background", tr("The Browser panel, with no window")),
                        (tr("My Chrome"), "chrome", tr("Your Chrome, through Claude in Chrome")),
                        (tr("Ask"), "ask", tr("The first browser task asks")),
                    ]),
                    enabled,
                )),
            );
        }
        if let Some(visual) = state.and_then(|s| s.visual_build.as_ref()) {
            pane = pane.child(
                self.labeled(app, Field::VISUAL).child(self.setting_segments(
                    app,
                    "visualBuild",
                    json!(visual),
                    choices(&[
                        (tr("Here"), "here", tr("Claude builds them in its own turn, so the chat waits. Applies to every session at once.")),
                        (tr("Background agent"), "background", tr("A subagent builds them and the chat stays free; they take a bit longer. Applies to every session at once.")),
                        (tr("Ask"), "ask", tr("Pictures, prototypes and replays ask first. Applies to every session at once.")),
                    ]),
                    enabled,
                )),
            );
        }
        groups.when(!pane.is_empty(), |groups| groups.child(self.group(app, "Agents").child(pane)))
    }
}
