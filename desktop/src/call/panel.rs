use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, FontWeight, Global,
    InteractiveElement, IntoElement, ParentElement, RenderImage, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, img, prelude::FluentBuilder, px,
};
use gpui_base::Dialog;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_kit_assets::IconName;
use image::{Frame, Rgba, RgbaImage};

use super::NativeCall;
use crate::{
    dock::led::{Led, LedPattern},
    i18n::tr,
    panels::PanelId,
    protocol::{CallLine, CallLineRole, CallReport, CallState, ServerMessage},
    shell::Desktop,
    theme::{
        Appearance, CODE_FONT, TypeRole,
        dialog::{self, KitDisabled as _},
    },
};

#[derive(Default)]
struct CallPanelUi {
    minimized: Option<String>,
    report: Option<(String, CallReport)>,
    output_level: Option<(String, f32)>,
    fixture_elapsed: Option<u64>,
}

impl Global for CallPanelUi {}

impl Desktop {
    pub(crate) fn call_full_open(&self, cx: &App) -> bool {
        self.call.as_ref().is_some_and(|call| {
            cx.try_global::<CallPanelUi>()
                .and_then(|ui| ui.minimized.as_deref())
                != Some(call.call_id.as_str())
        })
    }

    pub(crate) fn show_call_full(&mut self, cx: &mut Context<Self>) {
        cx.default_global::<CallPanelUi>().minimized = None;
        cx.notify();
    }

    fn minimize_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<CallPanelUi>().minimized =
            self.call.as_ref().map(|call| call.call_id.clone());
        self.panel = PanelId::Call;
        self.set_side_panel_hidden(false, window, cx);
        cx.notify();
    }

    pub(crate) fn observe_call_panel(&self, message: &ServerMessage, cx: &mut Context<Self>) {
        let Some(call) = self.call.as_ref() else {
            return;
        };
        match message {
            ServerMessage::Call {
                call_id,
                session_id,
                report,
                ..
            } if call.call_id == *call_id && call.session_id == *session_id => {
                let ui = cx.default_global::<CallPanelUi>();
                if call.state != CallState::Live {
                    ui.output_level = None;
                }
                if let Some(report) = report {
                    ui.report = Some((call_id.clone(), report.clone()));
                }
            }
            ServerMessage::CallLevels { call_id, out, .. }
                if call.call_id == *call_id
                    && call.state == CallState::Live
                    && self.call_full_open(cx)
                    && self.window_visible
                    && !self.lite_mode()
                    && !cx.reduce_motion() =>
            {
                let level = out.clamp(0., 1.) as f32;
                let output = &mut cx.default_global::<CallPanelUi>().output_level;
                match output {
                    Some((id, previous)) if id.as_str() == call_id.as_str() => {
                        if (level - *previous).abs() < 0.01 {
                            return;
                        }
                        *previous = level;
                    }
                    _ => *output = Some((call_id.clone(), level)),
                }
                cx.notify();
            }
            _ => {}
        }
    }

    pub(crate) fn render_call_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let call = self.call.as_ref().filter(|_| self.call_full_open(cx))?;
        let p = self.palette;
        let viewport = window.viewport_size();
        let narrow = viewport.width <= px(860.);
        let box_size = if narrow {
            (viewport.height * 0.3)
                .min(px(240.))
                .min(viewport.width * 0.6)
        } else {
            (viewport.height * 0.44)
                .min(px(380.))
                .min(viewport.width * 0.7)
        };
        let calm = self.lite_mode() || cx.reduce_motion();
        let moving = !calm && call.state == CallState::Live && self.window_visible;
        let mic = if moving && !call.muted {
            call.level.clamp(0., 1.)
        } else {
            0.
        };
        let output = if moving {
            cx.try_global::<CallPanelUi>()
                .and_then(|ui| ui.output_level.as_ref())
                .filter(|(id, _)| *id == call.call_id)
                .map_or(0., |(_, level)| *level)
        } else {
            0.
        };
        let done = call_done(&call.state);
        let diameter = box_size * (0.82 + mic * 0.05 + output * 0.1);
        let level = mic.max(output);
        let orb = div()
            .size(box_size)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .size(diameter)
                    .opacity(if done { 0.35 } else { 1. })
                    .child(img(orb_image(p.appearance != Appearance::Light)).size_full())
                    .when(call.state == CallState::Live, |orb| {
                        orb.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Led::new(
                                    "call-meter",
                                    LedPattern::Listen,
                                    p.on_fill.opacity(0.55 + level * 0.45),
                                    p.on_fill.opacity(0.12),
                                    level > 0.01
                                        && self.window_visible
                                        && window.is_window_active()
                                        && !self.offline_replay,
                                )),
                        )
                    }),
            );
        let main = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .min_w_0()
            .when(narrow, |main| {
                main.flex_none().pt(px(16.)).px(px(16.)).pb(px(4.))
            })
            .when(!narrow, |main| main.flex_1().min_h_0().p(px(24.)))
            .child(orb)
            .children(done.then(|| self.render_call_outcome(call, true, cx)));
        let foot = div()
            .flex_none()
            .flex()
            .justify_center()
            .when(narrow, |foot| foot.pt(px(4.)).pb(px(12.)).px(px(16.)))
            .when(!narrow, |foot| foot.pt(px(8.)).pb(px(24.)).px(px(20.)))
            .child(self.render_call_actions(call, true, cx));
        let activity = div()
            .flex()
            .flex_col()
            .min_h_0()
            .p(px(16.))
            .border_color(p.line)
            .bg(p.appearance.color("--surface2").unwrap_or(p.surface))
            .when(narrow, |side| side.flex_1().border_t_1())
            .when(!narrow, |side| side.flex_none().border_l_1().w(px(440.)))
            .child(self.render_call_lines(call, false));
        let content = div().flex().flex_1().min_h_0();
        let content = if narrow {
            content.flex_col().child(main).child(foot).child(activity)
        } else {
            content
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(main)
                        .child(foot),
                )
                .child(activity)
        };
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(20.))
            .pr(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(p.line)
            .child(self.render_call_status(call, true, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_center()
                    .text_color(p.muted)
                    .text_size(self.text_scale.size(TypeRole::Ui))
                    .child(self.call_title(call)),
            )
            .child(
                dialog::secondary_button("call-minimize", tr("Minimize"), p)
                    .icon(IconName::Minimize)
                    .h(px(30.))
                    .rounded(px(8.))
                    .text_size(self.text_scale.size(TypeRole::Meta))
                    .on_click(cx.listener(|app, _, window, cx| app.minimize_call(window, cx))),
            );
        let focus = window
            .use_keyed_state(
                gpui::ElementId::Name(SharedString::from(format!("voice-call-focus-{}", call.call_id))),
                cx,
                |window, cx| {
                    let focus = cx.focus_handle();
                    let first = focus.clone();
                    window.defer(cx, move |window, cx| first.focus(window, cx));
                    focus
                },
            )
            .read(cx)
            .clone();
        let minimize = cx.listener(|app, _, window, cx| app.minimize_call(window, cx));
        Some(
            Dialog::new(cx)
                .layer(16, true)
                .focus_handle(focus)
                .accessibility_label(tr("Voice call with Codex"))
                .close_on_backdrop_press(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |event, window, cx| {
                    minimize(event, window, cx);
                    false
                })
                .popup(
                    div()
                        .id("voice-call")
                        .size_full()
                        .occlude()
                        .bg(p.bg)
                        .text_color(p.ink)
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(header)
                        .child(content),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn render_call_tab(&self, cx: &Context<Self>) -> AnyElement {
        let Some(call) = self.call.as_ref() else {
            return gpui::Empty.into_any_element();
        };
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        div()
            .id("call-tab")
            .role(gpui::Role::TabPanel)
            .aria_label(tr("Call"))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(8.))
                    .pb(px(14.))
                    .pl(px(14.))
                    .pr(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(self.render_call_status(call, false, cx))
                            .child(
                                div()
                                    .ml(px(15.))
                                    .truncate()
                                    .text_size(meta)
                                    .text_color(p.muted)
                                    .child(self.call_title(call)),
                            ),
                    )
                    .child(
                        dialog::secondary_button("call-full", tr("Full screen"), p)
                            .icon(IconName::Maximize)
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(meta)
                            .on_click(cx.listener(|app, _, _, cx| app.show_call_full(cx))),
                    ),
            )
            .child(
                div()
                    .id("call-tab-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .px(px(14.))
                    .pb(px(12.))
                    .overflow_y_scroll()
                    .child(self.render_call_lines(call, true))
                    .children(
                        call_done(&call.state).then(|| self.render_call_outcome(call, false, cx)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .px(px(14.))
                    .pt(px(10.))
                    .pb(px(12.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(self.render_call_actions(call, false, cx)),
            )
            .into_any_element()
    }

    fn call_title(&self, call: &NativeCall) -> String {
        self.store
            .roster
            .iter()
            .find(|row| row.id == call.session_id)
            .map_or_else(|| "Codex".into(), |row| format!("Codex · {}", row.name))
    }

    fn render_call_status(&self, call: &NativeCall, full: bool, cx: &App) -> Div {
        let p = self.palette;
        let decor = p.appearance.color("--decor").unwrap_or(p.amber);
        let green = p.appearance.color("--green").unwrap_or(p.accent);
        let (status, color) = match call.state {
            CallState::Connecting => ("Connecting…", decor),
            CallState::Live if call.muted => ("On call · mic off", green),
            CallState::Live => ("On call", green),
            CallState::Reconnecting => ("Reconnecting…", decor),
            CallState::Ended => ("Call ended", p.faint),
            CallState::Error | CallState::Unknown(_) => ("Call failed", p.red),
        };
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(if full { 10. } else { 8. }))
            .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .text_size(self.text_scale.size(if full {
                        TypeRole::Body
                    } else {
                        TypeRole::Ui
                    }))
                    .child(tr(status)),
            )
            .children(
                (call.state == CallState::Live && (full || !self.call_full_open(cx))).then(|| {
                    CallClock {
                        started: call.started,
                        calm: self.lite_mode() || cx.reduce_motion(),
                        size: self.text_scale.size(TypeRole::Meta),
                        color: p.muted,
                        fixture_elapsed: cx
                            .try_global::<CallPanelUi>()
                            .and_then(|ui| ui.fixture_elapsed),
                    }
                }),
            )
    }

    fn render_call_lines(&self, call: &NativeCall, compact: bool) -> Div {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let ui = self.text_scale.size(TypeRole::Ui);
        let lines =
            call.lines.iter().skip(
                call.lines
                    .len()
                    .saturating_sub(if compact { 2 } else { 100 }),
            );
        let list = div()
            .id("call-lines")
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!compact, |list| list.flex_1().min_h_0().overflow_y_scroll())
            .children(lines.map(|line| {
                let user = line.role == CallLineRole::User;
                div()
                    .flex_none()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.line)
                    .bg(if compact {
                        p.appearance.color("--surface2").unwrap_or(p.surface)
                    } else {
                        p.surface
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(meta)
                            .text_color(if user { p.accent_text } else { p.muted })
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if user { tr("You") } else { "Codex" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(ui)
                            .line_height(ui * 1.4)
                            .child(line.text.clone()),
                    )
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(if compact { 8. } else { 10. }))
            .when(!compact, |feed| feed.flex_1().min_h_0())
            .children(
                call.error
                    .as_ref()
                    .filter(|_| !call_done(&call.state))
                    .map(|error| {
                        div()
                            .flex_none()
                            .rounded(px(10.))
                            .px(px(12.))
                            .py(px(10.))
                            .bg(p.appearance.color("--redT").unwrap_or(p.soft))
                            .text_size(meta)
                            .text_color(p.red)
                            .child(error.clone())
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(meta)
                    .text_color(p.muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(if compact {
                        "Latest activity"
                    } else {
                        "What Codex is doing"
                    })),
            )
            .when(call.lines.is_empty(), |feed| {
                feed.child(
                    div()
                        .text_size(meta)
                        .text_color(p.faint)
                        .child(tr("Nothing yet.")),
                )
            })
            .child(list)
    }

    fn call_report<'a>(&self, call: &NativeCall, cx: &'a App) -> Option<&'a CallReport> {
        cx.try_global::<CallPanelUi>()?
            .report
            .as_ref()
            .filter(|(id, _)| *id == call.call_id)
            .map(|(_, report)| report)
    }

    fn render_call_outcome(&self, call: &NativeCall, full: bool, cx: &App) -> Div {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let report = self.call_report(call, cx);
        let mut outcome = div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(if full { 10. } else { 8. }))
            .text_size(meta)
            .line_height(meta * 1.45)
            .text_color(p.muted)
            .when(full, |outcome| outcome.max_w(px(460.)).text_center())
            .children(
                call.error
                    .as_ref()
                    .map(|error| div().text_color(p.red).child(error.clone())),
            );
        let file = match report {
            Some(CallReport::Working) => {
                outcome = outcome.child(tr("Writing the report from the conversation…"));
                None
            }
            Some(CallReport::Ready { file, .. }) => {
                outcome = outcome.child(tr("Report saved."));
                Some(file)
            }
            Some(CallReport::Failed { error }) => {
                outcome = outcome.child(div().text_color(p.red).child(error.clone()));
                None
            }
            _ => {
                if call.file.is_some() {
                    outcome = outcome.child(tr("Conversation saved."));
                }
                call.file.as_ref()
            }
        };
        outcome.children(file.map(|file| {
            let path = file.clone();
            let display = file
                .strip_prefix(self.store.home.as_str())
                .filter(|suffix| !self.store.home.is_empty() && suffix.starts_with('/'))
                .map_or_else(|| file.clone(), |suffix| format!("~{suffix}"));
            div()
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(4.))
                .pl(px(10.))
                .pr(px(4.))
                .bg(p.soft)
                .text_color(p.ink)
                .rounded(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_left()
                        .font_family(CODE_FONT)
                        .child(display),
                )
                .child(
                    Button::new("call-copy-path")
                        .ghost()
                        .cursor_pointer()
                        .size(px(24.))
                        .icon(IconName::Copy)
                        .tooltip(tr("Copy path"))
                        .accessibility_label(tr("Copy path"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
                        }),
                )
        }))
    }

    fn render_call_actions(&self, call: &NativeCall, full: bool, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let size = self
            .text_scale
            .size(if full { TypeRole::Ui } else { TypeRole::Meta });
        let style = |button: Button| {
            button
                .h(px(if full { 36. } else { 32. }))
                .px(px(if full { 18. } else { 12. }))
                .rounded(px(if full { 9. } else { 7. }))
                .text_size(size)
        };
        let actions = div()
            .flex()
            .items_center()
            .gap(px(if full { 10. } else { 6. }));
        if call_done(&call.state) {
            let report = self.call_report(call, cx);
            let working = matches!(report, Some(CallReport::Working));
            let ready = matches!(report, Some(CallReport::Ready { .. }));
            let label = match report {
                Some(CallReport::Working) => "Writing…",
                Some(CallReport::Failed { .. }) => "Try again",
                _ => "Generate report",
            };
            return actions
                .child(
                    style(dialog::secondary_button("call-close", tr("Close"), p)).on_click(
                        cx.listener(|app, _, window, cx| {
                            app.dismiss_call(cx);
                            if app.panel == PanelId::Call {
                                app.panel = PanelId::Tasks;
                                app.panel_tab_focus(PanelId::Tasks).focus(window, cx);
                            } else {
                                app.panel_toggle_focus.focus(window, cx);
                            }
                        }),
                    ),
                )
                .children((call.file.is_some() && !ready).then(|| {
                    style(dialog::primary_button("call-report", tr(label), p, cx))
                        .min_w(px(128.))
                        .loading(
                            working
                                && !self.lite_mode()
                                && !cx.reduce_motion()
                                && self.window_visible,
                        )
                        .kit_disabled(working)
                        .on_click(cx.listener(|app, _, _, cx| app.report_call(cx)))
                }));
        }
        let mut mute = style(dialog::secondary_button(
            "call-mute",
            tr(if call.muted { "Unmute" } else { "Mute" }),
            p,
        ));
        if call.muted {
            mute = mute.bg(p.soft).text_color(p.ink);
        }
        actions
            .child(
                mute.kit_disabled(call.state == CallState::Connecting)
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_call_mute(cx))),
            )
            .child(
                style(dialog::danger_button("call-end", tr("End"), p, cx))
                    .on_click(cx.listener(|app, _, _, cx| app.stop_call(cx))),
            )
    }

    pub(crate) fn capture_call_fixture(
        &mut self,
        replay_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.offline_replay {
            return;
        }
        let Ok(key) = std::env::var("TARCSWEB_GPUI_CAPTURE_CALL") else {
            return;
        };
        let path = std::path::Path::new(replay_path).with_file_name("native-call.json");
        let Some(fixtures) = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        else {
            return;
        };
        let fixture = &fixtures[key.as_str()];
        let (Ok(state), Some(session_id)) = (
            serde_json::from_value::<CallState>(fixture["state"].clone()),
            self.store.current.clone(),
        ) else {
            return;
        };
        let now = Instant::now();
        let seconds = fixture["elapsed"].as_u64().unwrap_or(0);
        self.call_active = !call_done(&state);
        self.call = Some(NativeCall {
            session_id,
            call_id: "offline-call".into(),
            state,
            lines: serde_json::from_value::<Vec<CallLine>>(fixture["lines"].clone())
                .unwrap_or_default(),
            muted: fixture["muted"].as_bool().unwrap_or(false),
            started: now.checked_sub(Duration::from_secs(seconds)).unwrap_or(now),
            error: fixture["error"].as_str().map(str::to_owned),
            level: fixture["level"].as_f64().unwrap_or(0.).clamp(0., 1.) as f32,
            file: fixture["file"].as_str().map(str::to_owned),
        });
        let ui = cx.default_global::<CallPanelUi>();
        ui.fixture_elapsed = Some(seconds);
        ui.output_level = fixture["output"]
            .as_f64()
            .map(|level| ("offline-call".into(), level.clamp(0., 1.) as f32));
        ui.report = serde_json::from_value(fixture["report"].clone())
            .ok()
            .map(|report| ("offline-call".into(), report));
        if fixture["compact"] == true {
            self.minimize_call(window, cx);
        }
    }
}

fn call_done(state: &CallState) -> bool {
    matches!(
        state,
        CallState::Ended | CallState::Error | CallState::Unknown(_)
    )
}

#[derive(IntoElement)]
struct CallClock {
    started: Instant,
    calm: bool,
    size: gpui::Pixels,
    color: gpui::Hsla,
    fixture_elapsed: Option<u64>,
}

impl RenderOnce for CallClock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let elapsed = self
            .fixture_elapsed
            .unwrap_or_else(|| self.started.elapsed().as_secs());
        if window.is_visible() && self.fixture_elapsed.is_none() {
            let step = if self.calm { 60 } else { 1 };
            let next = self.started + std::time::Duration::from_secs((elapsed / step + 1) * step);
            crate::dock::redraw_at(window, cx, next);
        }
        let label = if self.calm {
            format!("{} min", elapsed / 60)
        } else {
            format!("{:02}:{:02}", elapsed / 60, elapsed % 60)
        };
        div()
            .flex_none()
            .text_size(self.size)
            .text_color(self.color)
            .child(label)
    }
}

fn orb_image(dark: bool) -> Arc<RenderImage> {
    static LIGHT: OnceLock<Arc<RenderImage>> = OnceLock::new();
    static DARK: OnceLock<Arc<RenderImage>> = OnceLock::new();
    let cache = if dark { &DARK } else { &LIGHT };
    cache
        .get_or_init(|| {
            let (inner, outer) = if dark {
                ([232., 182., 76.], [176., 127., 42.])
            } else {
                ([242., 221., 174.], [217., 164., 65.])
            };
            let frame = RgbaImage::from_fn(384, 384, |x, y| {
                let x = (x as f32 + 0.5) / 384.;
                let y = (y as f32 + 0.5) / 384.;
                let t = ((x - 0.38).hypot(y - 0.32) / 0.72).min(1.);
                let channel = |i: usize| (inner[i] + (outer[i] - inner[i]) * t) as u8;
                let edge = ((0.5 - (x - 0.5).hypot(y - 0.5)) * 384. + 0.5).clamp(0., 1.);
                Rgba([channel(2), channel(1), channel(0), (edge * 255.) as u8])
            });
            Arc::new(RenderImage::new([Frame::new(frame)]))
        })
        .clone()
}
