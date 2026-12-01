use crate::{
    protocol::{AgentState, HandoffPhase, LimitsStatus, Status},
    shell::Desktop,
    theme::{CODE_FONT, Palette, TypeRole},
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, InteractiveElement, IntoElement,
    ParentElement, Render, RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled,
    Task, Window, div, prelude::FluentBuilder, px,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WORKING_LINE_HEIGHT: f32 = 34.;
const END_FADE: Duration = Duration::from_millis(160);

impl Desktop {
    /// The slot above the composer stays reserved while idle, so the transcript never jumps when a turn starts.
    pub(crate) fn render_working_slot(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div().flex_none().h(px(WORKING_LINE_HEIGHT)).children(self.render_working(false, cx))
    }

    pub(crate) fn render_working(
        &self,
        inline: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let id = self.store.current.as_ref()?;
        let state = &self.store.active;
        let map = self.store.notifications.get(id);
        let compacting = map.is_some_and(|map| map.compacting);
        let running = state.transcript.status == Status::Working || compacting;
        let asks = !state.pending_asks.is_empty();
        let handoff = map.and_then(|map| map.handoff.as_ref()).is_some_and(|handoff| {
            matches!(
                handoff.phase,
                HandoffPhase::Writing | HandoffPhase::Compacting | HandoffPhase::Handing
            )
        });
        let online = self.store.connected();
        let limits = self.panel_ui.limits.as_ref().filter(|limits| {
            online && !compacting && limits.status == LimitsStatus::Rejected
        });
        let step = if !online {
            "Reconnecting…"
        } else if compacting {
            "Compacting the conversation"
        } else if limits.is_some() {
            "Rate limited"
        } else {
            map.map(|map| map.working_step.as_str())
                .filter(|step| {
                    !step.is_empty()
                        && !step.starts_with("Idle")
                        && !step.starts_with("Waiting for")
                })
                .unwrap_or("Thinking")
        };
        let started = (online && limits.is_none())
            .then(|| {
                self.store
                    .panels
                    .get(id)?
                    .agents
                    .iter()
                    .find(|agent| agent.main && agent.state == AgentState::Running)
                    .map(|agent| agent.started_at)
            })
            .flatten();
        let style = WorkingStyle {
            palette: self.palette,
            scale: self.text_scale,
            inline,
        };
        let line = (running && !asks && !handoff).then(|| {
            style
                .line(if online && !compacting && limits.is_none() { "Working" } else { step })
                // The pulse stills itself offline; the step text and the clock carry the progress.
                .child(self.work_pulse(if online { self.palette.accent } else { self.palette.muted }))
                .child(style.text().child(step.to_owned()).children(
                    limits.and_then(|limits| limits.resets_at).map(|until| ResetClock { until }),
                ))
                .children(started.map(|since| WorkingClock {
                    since,
                    stopwatch: true,
                    tiles: Some(self.palette),
                }))
                .when(online, |line| {
                    line.child(
                        super::action("stop-working", "Stop")
                            .h(px(24.))
                            .gap(px(4.))
                            .px(px(6.))
                            .text_size(self.text_scale.size(TypeRole::Meta))
                            .text_color(self.palette.appearance.color("--faint").unwrap_or(self.palette.muted))
                            .child(div()
                                .px(px(5.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(self.palette.line)
                                .bg(self.palette.surface)
                                .font_family(CODE_FONT)
                                .text_color(self.palette.ink)
                                .child("esc"))
                            .child("stop")
                            .tooltip("Stop (Esc)")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.interrupt();
                                cx.notify();
                            })),
                    )
                })
                .into_any_element()
        });
        let last = state.transcript.rows.iter().rev().take(4)
            .find(|row| row.kind != super::rows::Kind::Change);
        let error = last.is_some_and(|row| row.kind == super::rows::Kind::Error);
        let stopped = last.and_then(|row| row.user.as_ref())
            .is_some_and(|user| user.state == Some("Stopped before a reply"));
        let delegation = (!inline && !running && self.store.panels.get(id).is_some_and(|panel| {
            panel.agents.iter().any(|agent| !agent.main && agent.state == AgentState::Running)
        })).then(|| {
            style.line("Agents running in the background")
                .child(self.work_pulse(self.palette.accent)).into_any_element()
        });
        Some(TurnLine {
            session: id.clone().into(),
            running: running && (!inline || !asks || compacting) && (!inline || !handoff),
            hush: handoff || (inline && asks),
            error,
            stopped,
            interrupts: self.composer_ui.interrupt_count,
            hidden: inline && self.list.is_scrolled_to_end() == Some(false),
            motion: !self.lite_mode(),
            line,
            delegation,
            style,
        })
    }
}

#[derive(Clone, Copy)]
struct WorkingStyle {
    palette: Palette,
    scale: crate::theme::TextScale,
    inline: bool,
}

impl WorkingStyle {
    fn line(self, label: &str) -> gpui::Stateful<gpui::Div> {
        div().id("working-line").role(Role::Status).aria_label(label.to_owned())
            .flex().flex_none().items_center().h(px(WORKING_LINE_HEIGHT)).gap(px(10.))
            .px(px(if self.inline { 18. } else { 6. }))
            .text_size(self.scale.size(TypeRole::Meta)).text_color(self.palette.muted)
            .font_family(CODE_FONT)
    }

    fn text(self) -> gpui::Div {
        div().flex().gap(px(4.)).items_center().min_w_0().truncate()
            .text_size(self.scale.size(TypeRole::Body)).text_color(self.palette.ink)
    }
}

#[derive(IntoElement)]
struct TurnLine {
    session: SharedString,
    running: bool,
    hush: bool,
    error: bool,
    stopped: bool,
    interrupts: u64,
    hidden: bool,
    motion: bool,
    line: Option<AnyElement>,
    delegation: Option<AnyElement>,
    style: WorkingStyle,
}

struct TurnEnding {
    running: bool,
    interrupts: u64,
    end: Option<(Instant, EndingKind)>,
    redraw: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndingKind {
    Done,
    Error,
    Stopped,
}

impl RenderOnce for TurnLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = (gpui::ElementId::from("working-ending"), self.session);
        let state = window.use_keyed_state(key, cx, |_, _| {
            TurnEnding { running: self.running, interrupts: self.interrupts, end: None, redraw: None }
        });
        let motion = self.motion && !cx.reduce_motion() && window.is_visible();
        let ending = state.update(cx, |state, cx| {
            let stopped = self.stopped || self.interrupts > state.interrupts;
            let fade = |kind| if motion && kind != EndingKind::Stopped { END_FADE } else { Duration::ZERO };
            if self.running || self.hush || (stopped && self.style.inline) {
                state.end = None;
                state.redraw = None;
            } else if state.running || (self.error && state.end.is_some_and(|(_, kind)| kind == EndingKind::Done)) {
                let (hold, kind) = if stopped {
                    (1200, EndingKind::Stopped)
                } else if self.error {
                    (2300, EndingKind::Error)
                } else {
                    (1500, EndingKind::Done)
                };
                let hold = Duration::from_millis(hold);
                let fade = fade(kind);
                state.end = Some((Instant::now() + hold, kind));
                state.redraw = Some(cx.spawn(async move |weak, cx| {
                    cx.background_executor().timer(hold).await;
                    let _ = weak.update(cx, |_, cx| cx.notify());
                    if !fade.is_zero() {
                        cx.background_executor().timer(fade).await;
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    }
                }));
            }
            if state.running != self.running {
                state.running = self.running;
                state.interrupts = self.interrupts;
            }
            if state.end.is_some_and(|(until, kind)| Instant::now() >= until + fade(kind)) {
                state.end = None;
                state.redraw = None;
            }
            state.end
        });
        if self.hidden {
            return div().into_any_element();
        }
        if let Some((until, kind)) = ending {
            if kind == EndingKind::Stopped {
                return div().into_any_element();
            }
            let p = self.style.palette;
            let (text, icon, color) = if kind == EndingKind::Error {
                ("Stopped on an error", crate::dock::path_icon(16, "M4 4l8 8m0-8l-8 8"), p.red)
            } else {
                ("Done", crate::dock::chrome_icon(gpui_kit_assets::IconName::Check), p.appearance.color("--green").unwrap_or(p.muted))
            };
            let line = self.style.line(text)
                .child(icon.size(px(13.)).text_color(color))
                .child(self.style.text().child(text));
            if motion && Instant::now() >= until {
                return line.with_animation("working-ending-fade", Animation::new(END_FADE), |line, t| {
                    line.opacity(1. - t)
                }).into_any_element();
            }
            return line.into_any_element();
        }
        self.line.or(self.delegation).unwrap_or_else(|| div().into_any_element())
    }
}

#[derive(IntoElement)]
pub(super) struct WorkingClock {
    pub(super) since: f64,
    pub(super) stopwatch: bool,
    pub(super) tiles: Option<crate::theme::Palette>,
}

struct Clock {
    since: f64,
    stopwatch: bool,
    countdown: bool,
    tiles: Option<crate::theme::Palette>,
}

impl RenderOnce for WorkingClock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        Clock { since: self.since, stopwatch: self.stopwatch, countdown: false, tiles: self.tiles }
            .mount(window, cx)
    }
}

#[derive(IntoElement)]
struct ResetClock {
    until: f64,
}

impl RenderOnce for ResetClock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        Clock { since: self.until, stopwatch: false, countdown: true, tiles: None }.mount(window, cx)
    }
}

impl Clock {
    fn mount(self, window: &mut Window, cx: &mut App) -> gpui::Entity<Clock> {
        let key = (if self.countdown { "reset" } else { "elapsed" }, self.since.to_bits() as usize);
        window.use_keyed_state(key, cx, |_, cx| {
            cx.spawn(async move |clock, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if clock.update(cx, |clock: &mut Clock, cx| {
                        cx.notify();
                        clock.countdown && clock.since <= Clock::now()
                    }).unwrap_or(true) {
                        break;
                    }
                }
            })
            .detach();
            self
        })
    }

    fn now() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64
    }
}

impl Render for Clock {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let now = Self::now();
        let elapsed = if self.countdown { self.since - now } else { now - self.since };
        let seconds = elapsed.max(0.) as u64 / 1000;
        let minutes = seconds / 60;
        let text = if !self.stopwatch {
            if minutes < 1 {
                format!("{seconds}s")
            } else if minutes < 60 {
                format!("{minutes}m {:02}s", seconds % 60)
            } else {
                format!("{}h {:02}m", minutes / 60, minutes % 60)
            }
        } else if minutes < 60 {
            format!("{minutes}:{:02}", seconds % 60)
        } else {
            format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
        };
        div().flex_none().when_some(self.tiles, |line, p| {
            line.flex().gap(px(1.)).children(text.chars().enumerate().map(|(i, digit)| {
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(9.))
                    .h(px(17.))
                    .rounded(px(2.5))
                    .bg(p.soft)
                    .font_family(CODE_FONT)
                    .text_color(if i + 1 == text.len() { p.accent_text } else { p.muted })
                    .child(digit.to_string())
                    .child(div().absolute().top(px(8.)).left_0().right_0().h(px(1.)).bg(p.line))
            }))
        }).when(self.tiles.is_none(), |line| {
            line.child(if self.countdown { format!("· resets in {text}") } else { text.clone() })
        })
    }
}
