use crate::i18n::{tr, trf};
use crate::{
    protocol::{AgentState, HandoffPhase, LimitsStatus, Status},
    shell::Desktop,
    theme::{CODE_FONT, Palette, TypeRole},
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext as _, Bounds, ContentMask, Context, InteractiveElement,
    IntoElement, ParentElement, Render, RenderOnce, Role, SharedString, StatefulInteractiveElement,
    Styled, Task, Window, div, point, prelude::FluentBuilder, px, size,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::rc::Rc;

const STRIP_HEIGHT: f32 = 64.;
// Robot off: one 24px line with 6px above it and this gap above the composer (web: .rstrip.thin, --rsh 40px).
const THIN_HEIGHT: f32 = 30.;
const THIN_GAP: f32 = 10.;
const ROBOT_SIZE: f32 = 34.;
const STEP_HOLD: Duration = Duration::from_millis(700);
const FLIP_HALF: f32 = 0.058;
const STEP_STAGGER: f32 = 0.014;
const END_FADE: Duration = Duration::from_millis(160);

impl Desktop {
    pub(crate) fn working_strip_height(&self) -> gpui::Pixels {
        px(if self.panel_ui.preferences.hide_robot {
            THIN_HEIGHT + THIN_GAP
        } else if self.store.active.transcript.rows.is_empty() {
            ROBOT_SIZE
        } else {
            STRIP_HEIGHT
        })
    }

    pub(crate) fn render_working_slot(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let height = self.working_strip_height();
        // Keep the status line's top margin inside the fixed-height slot.
        div().flex().flex_col().flex_none().h(height)
            .children((height > px(ROBOT_SIZE)).then(|| self.render_working(false, cx)).flatten())
    }

    pub(crate) fn render_working(
        &self,
        inline: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let id = self.store.current.as_ref()?;
        if self.panel_ui.expanded || self.panel_ui.browser_full {
            return None;
        }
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
        let online = self.store.connected() || self.capture_has_session();
        let limits = self.current_limits().filter(|limits| {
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
        let display_step = match step {
            "Reconnecting…" => tr("Reconnecting…"),
            "Compacting the conversation" => tr("Compacting the conversation"),
            "Rate limited" => tr("Rate limited"),
            "Thinking" => tr("Thinking"),
            "Writing a reply" => tr("Writing a reply"),
            "Writing a visual" => tr("Writing a visual"),
            "Writing a prototype" => tr("Writing a prototype"),
            _ => step,
        };
        // A call past its category's limit replaces the step: what hangs and for how long (web: .working.stuck).
        let stuck = (online && !compacting && limits.is_none()).then(|| self.store.roster.iter()
            .find(|row| row.id == *id).and_then(|row| row.stuck.clone())).flatten();
        // How long first, so a long command cannot push it out of view.
        let stuck_text = stuck.as_ref().map(|call| trf("Stuck for {time} · {label}", &[
            ("time", &crate::state::run_for(call.since)), ("label", &call.label),
        ]));
        let display_step = stuck_text.as_deref().unwrap_or(display_step);
        let amber = self.palette.amber;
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
        let size = |role| {
            if inline {
                self.text_scale.reading_size(role)
            } else {
                self.text_scale.size(role)
            }
        };
        let style = WorkingStyle {
            palette: self.palette,
            meta: size(TypeRole::Meta),
            body: size(TypeRole::Ui),
            inline,
        };
        let motion = !self.lite_mode() && !cx.reduce_motion() && self.window_visible;
        let thin = self.panel_ui.preferences.hide_robot && !inline;
        let line = (running && (!asks || (inline && compacting)) && !handoff).then(|| {
            let reset = limits.and_then(|limits| limits.resets_at).map(|until| ResetClock { until });
            let label = if online && !compacting && limits.is_none() && stuck.is_none() { tr("Working") } else { display_step };
            let alert = || gpui_component::Icon::new(gpui_kit_assets::IconName::TriangleAlert).size(px(12.)).text_color(amber);
            let line = if thin {
                // The chat already shows each step, so only status words (offline, compacting, rate limit, stuck) show here.
                style.thin_line(label, if stuck.is_some() { ThinMark::Stuck } else { ThinMark::Live }, motion)
                    .when(!online || compacting || limits.is_some() || stuck.is_some(), |line| line.child(
                        div().flex().gap(px(4.)).min_w_0().truncate().when(stuck.is_some(), |text| text.text_color(amber))
                            .child(display_step.to_owned()).children(reset)))
                    .children(started.map(|since| div().flex_none().font_family(CODE_FONT)
                        .child(WorkingClock { since, stopwatch: true, tiles: None })))
            } else {
                // A stuck line ticks every second, so it is plain text instead of the flipping board.
                style.line(label).children(stuck.is_some().then(alert)).child(if stuck.is_some() {
                    style.text().text_color(amber).child(display_step.to_owned()).into_any_element()
                } else {
                    style.text().child(WorkingBoard {
                        source: BoardSource::Step(display_step.to_owned().into()), style, motion,
                    }).children(reset).into_any_element()
                })
                .children(started.map(|since| WorkingBoard {
                    source: BoardSource::Clock(since), style, motion,
                }))
            };
            line.when(online, |line| {
                    line.when(thin, |line| line.child(div().flex_1())).child(
                        super::action("stop-working", "Stop")
                            .h(px(24.))
                            .gap(px(4.))
                            .px(px(6.))
                            .text_color(self.palette.appearance.color("--faint").unwrap_or(self.palette.muted))
                            .child(div()
                                .px(px(5.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(self.palette.line)
                                .bg(self.palette.surface)
                                .font_family(CODE_FONT)
                                .text_size(style.meta)
                                .text_color(self.palette.ink)
                                .child("esc"))
                            .child(div().text_size(style.meta).child(tr("stop")))
                            .tooltip(tr("Stop (Esc)"))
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
        let background = self.store.panels.get(id).map_or(0, |panel| {
            panel.agents.iter().filter(|agent| !agent.main && agent.state == AgentState::Running).count()
        });
        // Commands left running after the turn, dev servers left out; agents keep their own words.
        let procs = (background == 0).then(|| self.store.roster.iter().find(|row| row.id == *id)
            .and_then(|row| row.background_procs.clone())).flatten();
        let delegating = !inline && !running && (background > 0 || procs.is_some());
        let delegation = delegating.then(|| {
            let led = crate::dock::led::Led::new(
                "delegation-led", crate::dock::led::LedPattern::Swarm(background.clamp(1, 8) as u8),
                self.palette.accent, self.palette.line,
                !self.lite_mode() && self.window_visible && !cx.reduce_motion(),
            ).in_slot(10.);
            let text = match &procs {
                Some(procs) => {
                    let key = if procs.count == 1. { "Background process · {name} · {time}" } else { "{n} background processes · {name} · {time}" };
                    trf(key, &[("n", &(procs.count as i64)), ("name", &procs.name), ("time", &crate::state::run_for(procs.since))])
                }
                None => tr("Agents running in the background").to_owned(),
            };
            style.line(&text)
                // Robot off: no robot to clear, so start at the thin line's edge.
                .when(thin, |line| line.mt(px(6.)).ml(px(0.)).pl(px(8.)))
                .child(style.text().gap(px(8.)).child(led).child(div().min_w_0().truncate().child(text))).into_any_element()
        });
        let calling = !inline && self.store.roster.iter().any(|row| row.id != *id && row.needs_you);
        let pose = if !online {
            RobotPose::Quiet
        } else if compacting {
            RobotPose::Compacting
        } else if asks {
            RobotPose::Ask
        } else if calling && !running {
            RobotPose::Call
        } else if running && !handoff && limits.is_none() {
            RobotPose::Work(WorkActivity::from_step(step))
        } else if delegating {
            RobotPose::Delegating
        } else {
            RobotPose::Quiet
        };
        Some(TurnLine {
            session: id.clone().into(),
            running: running && (!inline || !asks || compacting) && (!inline || !handoff),
            hush: handoff || (inline && asks),
            error,
            stopped,
            interrupts: self.composer_ui.interrupt_count,
            hidden: inline && self.list.is_scrolled_to_end() == Some(false),
            motion,
            thin,
            line,
            delegation,
            style,
            pose,
            publish: thin.then(|| (self.thin_line(), cx.weak_entity())),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThinMark {
    Live,
    Done,
    Error,
    Stuck,
}

#[derive(Clone, Copy)]
struct WorkingStyle {
    palette: Palette,
    meta: gpui::Pixels,
    body: gpui::Pixels,
    inline: bool,
}

impl WorkingStyle {
    fn line(self, label: &str) -> gpui::Stateful<gpui::Div> {
        div().id("working-line").role(Role::Status).aria_label(label.to_owned())
            .flex().flex_none().items_center().h(px(24.)).gap(px(10.))
            .mt(px(if self.inline { 5. } else { 15. }))
            .ml(px(if self.inline { 48. } else { 40. })).mr(px(8.))
            .text_size(self.meta).text_color(self.palette.muted)
            .font_family(CODE_FONT)
    }

    /// Robot off: a 24px row at the left edge, led by a pulsing dot or the ending's mark (web: .working.thin).
    fn thin_line(self, label: &str, mark: ThinMark, motion: bool) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        let slot = div().flex().items_center().justify_center().flex_none().size(px(16.));
        let slot = match mark {
            ThinMark::Live => {
                let dot = div().size(px(7.)).rounded_full().bg(p.accent);
                slot.child(if motion {
                    dot.with_animation("thin-pulse", Animation::new(Duration::from_millis(1600))
                        .repeat().with_max_fps(20.), |dot, t| {
                            dot.opacity(0.72 + 0.28 * (std::f32::consts::TAU * t).cos())
                        }).into_any_element()
                } else {
                    dot.into_any_element()
                })
            }
            ThinMark::Done => slot.child(gpui_component::Icon::new(gpui_kit_assets::IconName::Check)
                .size(px(12.)).text_color(p.appearance.color("--green").unwrap_or(p.ink))),
            ThinMark::Error => slot.child(gpui_component::Icon::new(gpui_kit_assets::IconName::Close)
                .size(px(12.)).text_color(p.red)),
            ThinMark::Stuck => slot.child(gpui_component::Icon::new(gpui_kit_assets::IconName::TriangleAlert)
                .size(px(12.)).text_color(p.amber)),
        };
        div().id("working-line").role(Role::Status).aria_label(label.to_owned())
            .flex().flex_none().items_center().w_full().h(px(24.)).gap(px(8.)).pl(px(8.)).pr(px(4.))
            .text_size(self.meta).text_color(p.muted)
            .child(slot)
    }

    fn text(self) -> gpui::Div {
        div().flex().gap(px(4.)).items_center().min_w_0().truncate()
            .text_size(self.body).text_color(self.palette.ink)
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
    thin: bool,
    line: Option<AnyElement>,
    delegation: Option<AnyElement>,
    style: WorkingStyle,
    pose: RobotPose,
    // Robot off: where this line says whether it shows, for the heads-ups above it.
    publish: Option<(Rc<Cell<(bool, Option<Instant>)>>, gpui::WeakEntity<Desktop>)>,
}

struct TurnEnding {
    running: bool,
    interrupts: u64,
    end: Option<(Instant, EndingKind)>,
    redraw: Option<Task<()>>,
    label_clip: Rc<Cell<gpui::Pixels>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndingKind {
    Done,
    Error,
    Stopped,
}

impl RenderOnce for TurnLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = (gpui::ElementId::from("working-ending"), self.session.clone());
        let state = window.use_keyed_state(key, cx, |_, _| {
            TurnEnding {
                running: self.running, interrupts: self.interrupts, end: None, redraw: None,
                label_clip: Rc::new(Cell::new(px(0.))),
            }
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
        if self.thin {
            // Done and error keep the line for the hold, then fade like the robot's line; Stopped clears it.
            let end_line = ending.and_then(|(until, kind)| {
                let (mark, text) = match kind {
                    EndingKind::Done => (ThinMark::Done, tr("Done")),
                    EndingKind::Error => (ThinMark::Error, tr("Stopped on an error")),
                    EndingKind::Stopped => return None,
                };
                let p = self.style.palette;
                let line = self.style.thin_line(text, mark, motion).child(div().min_w_0().truncate()
                    .text_color(if kind == EndingKind::Error { p.red } else { p.ink }).child(text));
                Some(if motion && Instant::now() >= until {
                    line.with_animation("thin-ending-fade", Animation::new(END_FADE), |line, t| line.opacity(1. - t))
                        .into_any_element()
                } else {
                    line.into_any_element()
                })
            });
            let line = if ending.is_some() { end_line } else { self.line.or(self.delegation) };
            if let Some((cell, desktop)) = self.publish {
                let shown = !self.hidden && line.is_some();
                if cell.get().0 != shown {
                    cell.set((shown, Some(Instant::now())));
                    cx.defer(move |cx| {
                        let _ = desktop.update(cx, |_, cx| cx.notify());
                    });
                }
            }
            return div().flex().flex_none().items_end().h(px(THIN_HEIGHT + THIN_GAP)).pb(px(THIN_GAP))
                .when(!self.hidden, |strip| strip.children(line))
                .into_any_element();
        }
        if self.hidden {
            return div().into_any_element();
        }
        let (pose, line) = if let Some((until, kind)) = ending {
            let p = self.style.palette;
            let (pose, text) = match kind {
                EndingKind::Done => (RobotPose::Done, Some(tr("Done"))),
                EndingKind::Error => (RobotPose::Error, Some(tr("Stopped on an error"))),
                EndingKind::Stopped => (RobotPose::Stopped, None),
            };
            let line = text.map(|text| {
                let line = self.style.line(text).child(self.style.text().text_color(
                    if kind == EndingKind::Error { p.red } else { p.ink },
                ).child(WorkingBoard { source: BoardSource::Step(text.into()), style: self.style, motion }));
                if motion && Instant::now() >= until {
                    line.with_animation("working-ending-fade", Animation::new(END_FADE), |line, t| {
                        line.opacity(1. - t)
                    }).into_any_element()
                } else {
                    line.into_any_element()
                }
            });
            (pose, line)
        } else {
            (self.pose, self.line)
        };
        let reveal = (!self.style.inline && line.is_some()).then(|| LabelReveal {
            inset: state.read(cx).label_clip.clone(),
            owner: window.current_view(),
        });
        let line = line.map(|child| match &reveal {
            Some(reveal) => MaskedWorkingLine { child, inset: reveal.inset.clone() }.into_any_element(),
            None => child,
        }).or_else(|| ending.is_none().then_some(self.delegation).flatten());
        if self.style.inline && line.is_none() {
            return div().into_any_element();
        }
        div().id((gpui::ElementId::from("working-strip"), self.session)).relative()
            .h(px(if self.style.inline { ROBOT_SIZE } else { STRIP_HEIGHT }))
            .children(line)
            .child(WorkingRobot { pose, style: self.style, motion, reveal })
            .into_any_element()
    }
}

#[derive(Clone)]
struct LabelReveal {
    inset: Rc<Cell<gpui::Pixels>>,
    owner: gpui::EntityId,
}

struct MaskedWorkingLine {
    child: AnyElement,
    inset: Rc<Cell<gpui::Pixels>>,
}

impl IntoElement for MaskedWorkingLine {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl MaskedWorkingLine {
    fn mask(&self, mut bounds: Bounds<gpui::Pixels>) -> Option<ContentMask<gpui::Pixels>> {
        let inset = self.inset.get().min(bounds.size.width);
        if inset <= px(0.) {
            return None;
        }
        bounds.origin.x += inset;
        bounds.size.width -= inset;
        Some(ContentMask { bounds })
    }
}

impl gpui::Element for MaskedWorkingLine {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(self.mask(bounds), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(self.mask(bounds), |window| {
            self.child.paint(window, cx);
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RobotPose {
    Quiet,
    Work(WorkActivity),
    Compacting,
    Ask,
    Call,
    Delegating,
    Done,
    Error,
    Stopped,
}

use super::robot_director::{Director, Frame, Mode, Targets, UNIT};
use gpui::Focusable as _;
use std::cell::Cell;

impl RobotPose {
    fn mode(self) -> Mode {
        match self {
            Self::Work(_) | Self::Compacting | Self::Ask => Mode::Work,
            Self::Done | Self::Error => Mode::Ending,
            Self::Stopped => Mode::Stopped,
            Self::Quiet | Self::Call => Mode::Idle,
            Self::Delegating => Mode::Delegating,
        }
    }

    fn animated_led(self) -> bool {
        matches!(
            self,
            Self::Work(_)
                | Self::Compacting
                | Self::Delegating
                | Self::Ask
                | Self::Call
                | Self::Error
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkActivity {
    Think,
    Read,
    Search,
    Edit,
    Run,
}

impl WorkActivity {
    fn from_step(step: &str) -> Self {
        match step.split(|c: char| !c.is_alphabetic()).next() {
            Some("Reading" | "Fetching") => Self::Read,
            Some("Searching") => Self::Search,
            Some("Editing" | "Writing") => Self::Edit,
            Some("Running" | "Stopping" | "Starting") => Self::Run,
            _ => Self::Think,
        }
    }

    fn lit(self, index: usize, tick: usize, moving: bool) -> bool {
        match (self, moving) {
            (Self::Think, true) => index == 4 || index == (tick * 7) % 9,
            (Self::Read, true) => index == tick % 9,
            (Self::Search, true) => index == 4 || index == [0, 1, 2, 5, 8, 7, 6, 3][tick % 8],
            (Self::Edit, true) => index <= tick % 10,
            (Self::Run, true) => index / 3 == tick % 3,
            (Self::Think, false) => index == 4,
            (Self::Read, false) => index < 3,
            (Self::Search, false) => matches!(index, 1 | 2 | 4),
            (Self::Edit, false) => index <= 4,
            (Self::Run, false) => (3..=5).contains(&index),
        }
    }
}

#[derive(IntoElement)]
struct WorkingRobot {
    pose: RobotPose,
    style: WorkingStyle,
    motion: bool,
    reveal: Option<LabelReveal>,
}

struct Robot {
    pose: RobotPose,
    palette: Palette,
    inline: bool,
    motion: bool,
    lite: bool,
    entered: Instant,
    born: Instant,
    poked: Option<Instant>,
    wake: Option<(f32, Task<()>)>,
    bounds: Rc<Cell<Option<Bounds<gpui::Pixels>>>>,
    director: Option<Director>,
    _input: Option<gpui::Subscription>,
    capture: Option<RobotCapture>,
    reveal: Option<LabelReveal>,
}

impl RenderOnce for WorkingRobot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lite = Robot::desktop(window, cx).is_some_and(|app| app.lite_mode());
        let handle = window.window_handle();
        // Held one level down: gpui notifies the rendering view whenever keyed state notifies,
        // and the robot notifies on every animation frame.
        let holder = window.use_keyed_state("working-robot", cx, |_, cx| cx.new(|cx| Robot {
            pose: self.pose,
            palette: self.style.palette,
            motion: self.motion,
            lite,
            entered: Instant::now(),
            born: Instant::now(),
            poked: None,
            wake: None,
            bounds: Rc::new(Cell::new(None)),
            director: None,
            inline: self.style.inline,
            reveal: self.reveal.clone(),
            capture: if self.style.inline {
                None
            } else {
                RobotCapture::open()
            },
            _input: (!self.style.inline).then(|| {
                let robot = cx.weak_entity();
                cx.intercept_keystrokes(move |_, window, cx| {
                    if window.window_handle() == handle {
                        let typing = Robot::desktop(window, cx).is_some_and(|app| {
                            app.composer.read(cx).focus_handle(cx).is_focused(window)
                        });
                        let _ = robot
                            .update(cx, |robot: &mut Robot, cx| robot.input(window, cx, typing));
                    }
                })
            }),
        }));
        let robot = holder.read(cx).clone();
        robot.update(cx, |robot, cx| {
            robot.reveal = self.reveal;
            if robot.pose != self.pose {
                robot.pose = self.pose;
                robot.entered = Instant::now();
                cx.notify();
            }
            if robot.motion != self.motion
                || robot.lite != lite
                || robot.palette.appearance != self.style.palette.appearance
            {
                robot.motion = self.motion;
                robot.lite = lite;
                robot.palette = self.style.palette;
                cx.notify();
            }
        });
        div()
            .absolute()
            .inset_0()
            .when(self.style.inline, |el| {
                el.left(px(14.)).size(px(ROBOT_SIZE))
            })
            .child(robot)
    }
}

impl Robot {
    fn desktop<'a>(window: &Window, cx: &'a App) -> Option<&'a Desktop> {
        let root = window.root::<gpui_base::Root>().flatten()?;
        let app = root.read(cx).view().clone().downcast::<Desktop>().ok()?;
        Some(app.read(cx))
    }

    fn targets(bounds: Bounds<gpui::Pixels>, window: &Window, cx: &App) -> Targets {
        let Some(app) = Self::desktop(window, cx) else {
            return Targets::default();
        };
        let caret = app
            .composer
            .read(cx)
            .cursor_layout()
            .map(|(caret, _)| f32::from(caret.left() - bounds.left()));
        let agents = (!app.panel_ui.hidden).then(|| {
            let x = window.viewport_size().width - px(190.) - bounds.left();
            let y = px(80.) - bounds.top();
            (f32::from(x), f32::from(y))
        });
        Targets { caret, agents }
    }

    fn input(&mut self, window: &Window, cx: &mut Context<Self>, typing: bool) {
        if !self.motion || !window.is_visible() || cx.reduce_motion() {
            return;
        }
        if let (Some(director), Some(bounds)) = (&mut self.director, self.bounds.get()) {
            director.input(
                self.born.elapsed().as_secs_f32(),
                typing,
                Self::targets(bounds, window, cx),
            );
            cx.notify();
        }
    }

    fn schedule(&mut self, deadline: f32, cx: &mut Context<Self>) {
        if !deadline.is_finite() {
            self.wake = None;
        } else if self.wake.as_ref().is_none_or(|(at, _)| *at != deadline) {
            let delay =
                Duration::from_secs_f32((deadline - self.born.elapsed().as_secs_f32()).max(0.));
            let task = cx.spawn(async move |robot, cx| {
                cx.background_executor().timer(delay).await;
                let _ = robot.update(cx, |robot, cx| {
                    robot.wake = None;
                    cx.notify();
                });
            });
            self.wake = Some((deadline, task));
        }
    }

    fn lite_led(&mut self, cx: &mut Context<Self>) {
        if self
            .wake
            .as_ref()
            .is_some_and(|(at, _)| *at == f32::INFINITY)
        {
            return;
        }
        let task = cx.spawn(async move |robot, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs_f32(1. / 15.))
                    .await;
                if robot.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        self.wake = Some((f32::INFINITY, task));
    }
}

impl Render for Robot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = window.is_visible();
        let reduce = cx.reduce_motion();
        let motion = self.motion && visible && !reduce && !self.lite;
        let now = self.born.elapsed().as_secs_f32();
        let (pose, elapsed) = self
            .capture
            .as_ref()
            .and_then(|capture| capture.pose(now))
            .unwrap_or((self.pose, self.entered.elapsed().as_secs_f32()));
        let p = self.palette;
        let poke = self
            .poked
            .map_or(1., |at| at.elapsed().as_secs_f32() / 0.36);
        let strip_bounds = self.bounds.get().filter(|_| !self.inline);
        let frame = if let Some(bounds) = strip_bounds {
            let mode = pose.mode();
            let width = f32::from(bounds.size.width);
            let director = self
                .director
                .get_or_insert_with(|| Director::new(mode, now, width, motion));
            director.set_mode(mode, now, width, motion);
            director.sample(now, Self::targets(bounds, window, cx))
        } else {
            Frame {
                next: f32::INFINITY,
                ..Frame::default()
            }
        };
        let lite = visible && self.lite && !reduce && pose.animated_led();
        let body = motion
            && (frame.active
                || poke < 1.
                || match pose {
                    RobotPose::Quiet | RobotPose::Delegating => false,
                    RobotPose::Done => elapsed < 1.3,
                    RobotPose::Error => elapsed < 1.5,
                    RobotPose::Stopped => elapsed < 0.75,
                    _ => true,
                });
        let led = lite || body || (motion && pose.animated_led());
        let animating = body || (led && !lite);
        let line_owner = self.reveal.as_ref().and_then(|reveal| {
            let clip = px(frame.label_clip());
            let changed = reveal.inset.replace(clip) != clip;
            (visible && (changed || (frame.traveling && clip > px(0.)))).then_some(reveal.owner)
        });
        if let Some(owner) = line_owner {
            // The line and robot share one redraw while the clip edge moves.
            window.on_next_frame(move |_, cx| cx.notify(owner));
        }
        if animating {
            self.schedule(f32::INFINITY, cx);
            if line_owner.is_none() {
                crate::shell::part::mark_ambient_frame(window, cx);
                window.request_animation_frame();
            }
        } else if lite {
            self.lite_led(cx);
        } else {
            let next = self
                .capture
                .as_ref()
                .map_or(frame.next, |capture| frame.next.min(capture.next(now)));
            self.schedule(
                if visible && motion {
                    next
                } else {
                    f32::INFINITY
                },
                cx,
            );
        }
        let t = if body { elapsed } else { 0. };
        let tick = if lite {
            (elapsed * 15.).floor() / 15.
        } else {
            elapsed
        };
        let top = if self.inline {
            0.
        } else {
            62. - 443. * UNIT - frame.lift
        };
        if let Some(capture) = &mut self.capture
            && strip_bounds.is_some()
        {
            capture.record(now, pose, frame);
        }
        let poke_lift = if motion && poke < 1. {
            42. * (std::f32::consts::PI * poke).sin()
        } else {
            0.
        };
        let measure = self.bounds.clone();
        let robot = cx.weak_entity();
        let inline = self.inline;
        div()
            .relative()
            .size_full()
            .child(
                gpui::canvas(
                    move |bounds, window, _| {
                        let old = measure.replace(Some(bounds));
                        if visible
                            && !inline
                            && !animating
                            && line_owner.is_none()
                            && old.is_none_or(|old| old.size != bounds.size)
                        {
                            window.request_animation_frame();
                        }
                    },
                    move |bounds, _, window, cx| {
                        if !inline && motion {
                            let pointer = robot.clone();
                            window.on_mouse_event(
                                move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                                    if phase != gpui::DispatchPhase::Capture {
                                        return;
                                    }
                                    let _ = pointer.update(cx, |robot, _| {
                                        if let Some(director) = &mut robot.director {
                                            let at = robot.born.elapsed().as_secs_f32();
                                            let point = event.position - bounds.origin;
                                            director.pointer(
                                                f32::from(point.x),
                                                f32::from(point.y),
                                                at,
                                            );
                                        }
                                    });
                                },
                            );
                            let click = robot.clone();
                            window.on_mouse_event(
                                move |_: &gpui::MouseDownEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture {
                                        let _ = click
                                            .update(cx, |robot, cx| robot.input(window, cx, false));
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &gpui::ScrollEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture
                                        && event.position.y < bounds.top()
                                        && (bounds.left()..=bounds.right())
                                            .contains(&event.position.x)
                                    {
                                        let _ = robot
                                            .update(cx, |robot, cx| robot.input(window, cx, false));
                                    }
                                },
                            );
                        }
                        let light = match pose {
                            RobotPose::Ask | RobotPose::Call => p.amber,
                            RobotPose::Done => p.appearance.color("--green").unwrap_or(p.accent),
                            RobotPose::Error if led => {
                                let step = (tick * 20.) as usize;
                                let brightness = if step <= 10 {
                                    if step % 2 == 0 { 0.95 } else { 0.38 }
                                } else {
                                    0.42 + 0.16
                                        * (0.5
                                            + 0.5 * (step as f32 * std::f32::consts::PI / 8.).cos())
                                };
                                p.red.opacity(brightness)
                            }
                            RobotPose::Error | RobotPose::Stopped => p.red,
                            _ => p.accent,
                        };
                        let (frame, top) = if strip_bounds.is_none() && !inline {
                            let frame = Frame::settled(pose.mode(), f32::from(bounds.size.width));
                            (frame, 62. - 443. * UNIT - frame.lift)
                        } else {
                            (frame, top)
                        };
                        let origin = bounds.origin + point(px(frame.x), px(top - poke_lift * UNIT));
                        let rect = |x, y, w, h| Bounds {
                            origin: origin + point(px(x * UNIT), px(y * UNIT)),
                            size: size(px(w * UNIT), px(h * UNIT)),
                        };
                        if pose == RobotPose::Compacting && !frame.traveling {
                            let wheel = rect(73., 77., 366., 366.);
                            window.paint_quad(
                                gpui::fill(wheel, gpui::rgb(0x252421)).corner_radii(px(13.)),
                            );
                            let turn = if led { (tick * 5.).floor() } else { 0. }
                                * std::f32::consts::FRAC_PI_4;
                            for dot in 0..8 {
                                let angle = turn + dot as f32 * std::f32::consts::FRAC_PI_4;
                                let eye = rect(
                                    234. + 120. * angle.cos(),
                                    238. + 120. * angle.sin(),
                                    44.,
                                    44.,
                                );
                                window.paint_quad(
                                    gpui::fill(
                                        eye,
                                        light.opacity(if dot == 0 { 1. } else { 0.22 }),
                                    )
                                    .corner_radii(px(2.)),
                                );
                            }
                            return;
                        }
                        for (slab, (x, w)) in [(64., 132.), (200., 112.), (316., 132.)]
                            .into_iter()
                            .enumerate()
                        {
                            let mut dx = frame.slab_x[slab];
                            let mut dy = frame.slab_y[slab];
                            let mut lean = frame.lean;
                            let mut squash = frame.squash;
                            if !frame.traveling {
                                let phase = t * 7. + slab as f32;
                                dy += match pose {
                                    RobotPose::Work(_) if body => 18. * phase.sin(),
                                    RobotPose::Ask => -16.,
                                    RobotPose::Call => (slab as f32 - 1.) * 18.,
                                    RobotPose::Error | RobotPose::Stopped => slab as f32 * 18.,
                                    _ => 0.,
                                };
                                if pose == RobotPose::Done && motion {
                                    let squeeze = robot_pulse(t, 0., 0.156, 0.52);
                                    dx += (1. - slab as f32) * 26. * squeeze;
                                    squash +=
                                        0.08 * squeeze - 0.1 * robot_pulse(t, 0.156, 0.364, 0.806);
                                    dy += 26. * robot_pulse(t, 0.416, 0.546, 0.936);
                                    if slab == 1 {
                                        dy -= 22. * robot_pulse(t, 0.156, 0.338, 0.78);
                                    }
                                    lean -= 3. * robot_pulse(t, 0.416, 0.546, 0.936);
                                }
                                if pose == RobotPose::Error && body && t < 0.6 {
                                    dx += 8.
                                        * (t.mul_add(30., slab as f32).floor() * 6.).sin()
                                        * (1. - t / 0.6);
                                }
                            }
                            let paint =
                                |window: &mut Window, x0, y0, width, height, radius, color| {
                                    let center = point(x0 + width / 2., y0 + height / 2.);
                                    let hinge = point(x + w / 2., 443.);
                                    let mut center =
                                        rotate_robot(center, hinge, frame.slab_turn[slab]);
                                    center += point(dx, dy);
                                    let head = if y0 < 210. { frame.head_turn } else { 0. };
                                    center = rotate_robot(center, point(256., 210.), head);
                                    center = rotate_robot(center, point(256., 443.), lean);
                                    center.y = 443. + (center.y - 443.) * (1. - squash);
                                    center.x -= frame.fold * (hinge.x - 256.);
                                    let roll = frame.spin + (slab as f32 - 1.) * 60. * frame.fold;
                                    center = rotate_robot(center, point(256., 256.), roll);
                                    let height = height * (1. - squash);
                                    let quad = rect(
                                        center.x - width / 2.,
                                        center.y - height / 2.,
                                        width,
                                        height,
                                    );
                                    paint_robot_quad(
                                        window,
                                        cx,
                                        quad,
                                        px(radius * UNIT),
                                        color,
                                        roll + lean + frame.slab_turn[slab] + head,
                                    );
                                };
                            if frame.head_turn == 0. {
                                paint(window, x, 69., w, 374., 15., gpui::rgb(0x252421).into());
                            } else {
                                paint(window, x, 69., w, 141., 15., gpui::rgb(0x252421).into());
                                paint(window, x, 210., w, 233., 15., gpui::rgb(0x252421).into());
                            }
                            let inset = if slab == 0 { 13. } else { 3. };
                            if frame.head_turn == 0. {
                                paint(
                                    window,
                                    x + inset,
                                    72.,
                                    w - 16.,
                                    368.,
                                    11.3,
                                    gpui::rgb(0x383530).into(),
                                );
                            } else {
                                paint(
                                    window,
                                    x + inset,
                                    72.,
                                    w - 16.,
                                    138.,
                                    11.3,
                                    gpui::rgb(0x383530).into(),
                                );
                                paint(
                                    window,
                                    x + inset,
                                    210.,
                                    w - 16.,
                                    230.,
                                    11.3,
                                    gpui::rgb(0x383530).into(),
                                );
                            }
                            for seam in [210., 313.] {
                                paint(
                                    window,
                                    x + 4.,
                                    seam,
                                    w - 8.,
                                    9.,
                                    0.,
                                    gpui::rgb(0x1a1916).into(),
                                );
                            }
                            for (row, y) in [158., 262., 364.].into_iter().enumerate() {
                                let index = row * 3 + slab;
                                let on = match pose {
                                    RobotPose::Work(activity) => {
                                        activity.lit(index, (tick * 8.) as usize, led)
                                    }
                                    RobotPose::Delegating if led => {
                                        let phase = tick / 2.4 * 8.;
                                        let orbit = [0, 1, 2, 5, 8, 7, 6, 3];
                                        let i = phase as usize % 8;
                                        let intensity = if index == orbit[i] {
                                            (1. - phase.fract()).sqrt()
                                        } else if index == orbit[(i + 1) % 8] {
                                            phase.fract().sqrt()
                                        } else {
                                            0.
                                        };
                                        let d = if index == 4 { 32. } else { 56. };
                                        let dot = (x + (w - d) / 2., y - d / 2.);
                                        paint(
                                            window,
                                            dot.0,
                                            dot.1,
                                            d,
                                            d,
                                            d / 2.,
                                            p.line2.opacity(0.4),
                                        );
                                        if intensity > 0. {
                                            paint(
                                                window,
                                                dot.0,
                                                dot.1,
                                                d,
                                                d,
                                                d / 2.,
                                                light.opacity(intensity),
                                            );
                                        }
                                        continue;
                                    }
                                    RobotPose::Delegating => matches!(index, 1 | 3 | 5 | 7),
                                    RobotPose::Ask | RobotPose::Call => {
                                        (index == 4 || row == 0)
                                            && (!led || (tick * 3.) as usize % 2 == 0)
                                    }
                                    RobotPose::Done => matches!(index, 2 | 3 | 5 | 7),
                                    RobotPose::Error | RobotPose::Stopped => {
                                        matches!(index, 0 | 2 | 4 | 6 | 8)
                                    }
                                    _ => index == 4 && !frame.blink,
                                };
                                let d = if index == 4 { 32. } else { 56. };
                                paint(
                                    window,
                                    x + (w - d) / 2.,
                                    y - d / 2.,
                                    d,
                                    d,
                                    d / 2.,
                                    if on { light } else { p.line2.opacity(0.4) },
                                );
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .id("working-robot-body")
                    .absolute()
                    .top(px(top + 4. - poke_lift * UNIT))
                    .left(px(frame.x + 4.))
                    .size(px(26.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label("tarcsweb")
                    .focusable()
                    .tab_stop(true)
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.prevent_default()
                    })
                    .on_click(cx.listener(move |robot, _, _, cx| {
                        if motion {
                            robot.poked = Some(Instant::now());
                            cx.notify();
                        }
                    })),
            )
    }
}

fn robot_pulse(t: f32, start: f32, peak: f32, end: f32) -> f32 {
    use super::robot_director::{ease, fit};
    (1. - (1. - fit(t, start, peak)).powi(3)) * (1. - ease(fit(t, peak, end)))
}

fn rotate_robot(p: gpui::Point<f32>, pivot: gpui::Point<f32>, angle: f32) -> gpui::Point<f32> {
    if angle == 0. {
        return p;
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let offset = p - pivot;
    pivot
        + point(
            offset.x * cos - offset.y * sin,
            offset.x * sin + offset.y * cos,
        )
}

fn paint_robot_quad(
    window: &mut Window,
    cx: &App,
    rect: Bounds<gpui::Pixels>,
    radius: gpui::Pixels,
    color: gpui::Hsla,
    angle: f32,
) {
    if angle.abs() < 0.01 || radius * 2. >= rect.size.width.min(rect.size.height) {
        window.paint_quad(gpui::fill(rect, color).corner_radii(radius));
        return;
    }
    // GPUI can rotate a cached SVG mask, while a painted quad stays axis-aligned.
    const RECT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" preserveAspectRatio="none"><rect width="100" height="100" rx="4"/></svg>"#;
    let sprite_size = px(16.);
    let square = Bounds::centered_at(rect.center(), size(sprite_size, sprite_size));
    let center = square.center().scale(window.scale_factor());
    let transform = gpui::TransformationMatrix::unit()
        .translate(center)
        .rotate(gpui::radians(angle.to_radians()))
        .scale(size(
            rect.size.width / sprite_size,
            rect.size.height / sprite_size,
        ))
        .translate(center * -1.);
    let _ = window.paint_svg(
        square,
        "working-robot-slab".into(),
        Some(RECT),
        transform,
        color,
        cx,
    );
}

struct RobotCapture {
    timeline: Vec<(f32, RobotPose)>,
    log: std::fs::File,
}

impl RobotCapture {
    fn open() -> Option<Self> {
        if std::env::var("TARCSWEB_WS_URL").as_deref() != Ok("ws://127.0.0.1:1/ws")
            || std::env::var("WAYLAND_DISPLAY").as_deref() != Ok("tarcsweb-shot")
        {
            return None;
        }
        let fixture = std::env::var_os("TARCSWEB_GPUI_CAPTURE_REPLAY")?;
        let log = std::env::var_os("TARCSWEB_GPUI_CAPTURE_ROBOT_LOG")?;
        let fixture: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture).ok()?).ok()?;
        let timeline = fixture["robotTimeline"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let at = entry[0].as_f64()? as f32;
                let pose = match entry[1].as_str()? {
                    "idle" => RobotPose::Quiet,
                    "working" => RobotPose::Work(WorkActivity::Think),
                    "delegating" => RobotPose::Delegating,
                    "done" => RobotPose::Done,
                    "error" => RobotPose::Error,
                    _ => return None,
                };
                Some((at, pose))
            })
            .collect();
        let mut log = std::fs::File::create(log).ok()?;
        use std::io::Write as _;
        writeln!(log, "ms\tpose\tx\tlift\tfold\tlean\thead\tline_clip_px").ok()?;
        Some(Self { timeline, log })
    }

    fn pose(&self, now: f32) -> Option<(RobotPose, f32)> {
        let &(at, pose) = self.timeline.iter().rev().find(|(at, _)| *at <= now)?;
        Some((pose, now - at))
    }

    fn next(&self, now: f32) -> f32 {
        self.timeline
            .iter()
            .find(|(at, _)| *at > now)
            .map_or(f32::INFINITY, |(at, _)| *at)
    }

    fn record(&mut self, now: f32, pose: RobotPose, frame: Frame) {
        use std::io::Write as _;
        let _ = writeln!(
            self.log,
            "{:.1}\t{:?}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}",
            now * 1000.,
            pose.mode(),
            frame.x,
            frame.lift,
            frame.fold,
            frame.lean,
            frame.head_turn,
            frame.label_clip()
        );
    }
}

#[derive(PartialEq)]
enum BoardSource {
    Step(SharedString),
    Clock(f64),
}

#[derive(IntoElement)]
struct WorkingBoard {
    source: BoardSource,
    style: WorkingStyle,
    motion: bool,
}

struct Board {
    source: BoardSource,
    style: WorkingStyle,
    motion: bool,
    shown: Option<SharedString>,
    shown_seconds: Option<u64>,
    changed: Instant,
    current: Rc<[gpui::ShapedLine]>,
    previous: Rc<[gpui::ShapedLine]>,
    redraw: Option<Task<()>>,
}

impl RenderOnce for WorkingBoard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = match self.source {
            BoardSource::Clock(since) => ("working-clock", since.to_bits() as usize),
            BoardSource::Step(_) => ("working-step", 0),
        };
        let board = window.use_keyed_state(key, cx, |_, _| Board {
            source: BoardSource::Step("".into()), style: self.style, motion: self.motion,
            shown: None, shown_seconds: None, changed: Instant::now(),
            current: Rc::from([]), previous: Rc::from([]), redraw: None,
        });
        board.update(cx, |board, cx| {
            let restyle = board.style.palette.appearance != self.style.palette.appearance
                || board.style.body != self.style.body;
            if restyle {
                board.shown = None;
                board.shown_seconds = None;
                board.style = self.style;
            }
            if restyle || board.source != self.source || board.motion != self.motion {
                if board.source != self.source {
                    board.redraw = None;
                }
                board.source = self.source;
                board.motion = self.motion;
                cx.notify();
            }
        });
        board
    }
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = window.is_visible();
        let motion = self.motion && visible && !cx.reduce_motion();
        let elapsed = self.changed.elapsed();
        let clock = matches!(self.source, BoardSource::Clock(_));
        let (next, wake) = match &self.source {
            BoardSource::Step(step) if self.shown.as_ref() == Some(step) => (None, None),
            BoardSource::Step(_) if motion && self.shown.is_some() && elapsed < STEP_HOLD => {
                (None, Some(STEP_HOLD - elapsed))
            }
            BoardSource::Step(step) => (Some(step.clone()), None),
            BoardSource::Clock(since) => {
                let ms = (Clock::now() - since).max(0.) as u64;
                let seconds = ms / 1000;
                let next = (self.shown_seconds != Some(seconds)).then(|| {
                    self.shown_seconds = Some(seconds);
                    let minutes = seconds / 60;
                    if minutes < 60 {
                        format!("{minutes}:{:02}", seconds % 60).into()
                    } else {
                        format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60).into()
                    }
                });
                (next, Some(Duration::from_millis(1000 - ms % 1000)))
            }
        };
        if let Some(delay) = wake.filter(|_| visible) {
            if self.redraw.is_none() {
                self.redraw = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |board, cx| {
                        board.redraw = None;
                        cx.notify();
                    });
                }));
            }
        } else {
            self.redraw = None;
        }
        let p = self.style.palette;
        let (tile_top, tile_bottom, tile_hinge) = match p.appearance {
            crate::theme::Appearance::Light | crate::theme::Appearance::Mist => (0xefece4, 0xe8e4da, 0xd9d4c8),
            crate::theme::Appearance::Dark | crate::theme::Appearance::Forest | crate::theme::Appearance::Kanagawa | crate::theme::Appearance::Flexoki | crate::theme::Appearance::Gruvbox | crate::theme::Appearance::Nord => (0x2e2c28, 0x292723, 0x1a1916),
            crate::theme::Appearance::Carbon => (0x16181c, 0x121417, 0x08090a),
        };
        if let Some(next) = next {
            let font_size = if clock { px(12.) } else { self.style.body };
            let color = if clock { p.muted } else { p.ink };
            let shape = |text: SharedString| {
                let run = gpui::TextRun {
                    len: text.len(), font: gpui::font(CODE_FONT), color,
                    background_color: None, underline: None, strikethrough: None,
                };
                window.text_system().shape_line(text, font_size, &[run], None)
            };
            let lines: Rc<[_]> = if clock || next.is_ascii() {
                next.chars().map(|c| shape(c.to_string().into())).collect()
            } else {
                Rc::from([shape(next.clone())])
            };
            self.previous = if motion && self.shown.is_some() {
                std::mem::replace(&mut self.current, lines)
            } else {
                self.current = lines;
                Rc::from([])
            };
            self.shown = Some(next);
            self.changed = Instant::now();
        }
        let t = self.changed.elapsed().as_secs_f32();
        let stagger = if clock { 0. } else {
            STEP_STAGGER.min(0.3 / self.current.len().max(1) as f32)
        };
        let flipping = motion && t < FLIP_HALF * 2. + stagger * self.current.len() as f32
            && !self.previous.is_empty();
        if flipping {
            window.request_animation_frame();
        } else if !self.previous.is_empty() {
            self.previous = Rc::from([]);
        }
        let current = self.current.clone();
        let previous = self.previous.clone();
        let height = if clock { px(17.) } else { px(24.) };
        let width = if clock {
            px((current.len() as f32 * 10. - 1.).max(0.))
        } else {
            current.iter().map(|line| line.width()).sum()
        };
        div().id("working-board").role(Role::Label)
            .when(clock, |line| line.flex_none())
            .when(!clock, |line| line.min_w_0().overflow_hidden())
            .when_some(self.shown.clone(), |line, text| line.aria_label(text))
            .w(width).h(height)
            .child(gpui::canvas(|_, _, _| {}, move |bounds, _, window, cx| {
                let mut x = bounds.left();
                for (i, next) in current.iter().enumerate() {
                    if x >= bounds.right() { break; }
                    let w = if clock { px(9.) } else { next.width().min(bounds.right() - x) };
                    let y = bounds.top();
                    let half = height / 2.;
                    let top = Bounds { origin: point(x, y), size: size(w, half) };
                    let bottom = Bounds { origin: point(x, y + half), size: size(w, half) };
                    let cell = Bounds { origin: top.origin, size: size(w, height) };
                    if clock {
                        window.paint_quad(gpui::fill(cell, gpui::rgb(tile_top)).corner_radii(px(2.5)));
                        window.with_content_mask(Some(ContentMask { bounds: bottom }), |window| {
                            window.paint_quad(gpui::fill(cell, gpui::rgb(tile_bottom)).corner_radii(px(2.5)));
                        });
                    }
                    let origin = top.origin;
                    let align = if clock { gpui::TextAlign::Center } else { gpui::TextAlign::Left };
                    let paint = |text: &gpui::ShapedLine, mask, window: &mut Window, cx: &mut App| {
                        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                            let _ = text.paint(origin, height, align, Some(w), window, cx);
                        });
                    };
                    let elapsed = t - stagger * i as f32;
                    match previous.get(i).filter(|old| flipping && elapsed < FLIP_HALF * 2.
                        && old.text != next.text && (clock || old.width() == next.width())) {
                        Some(old) if elapsed < 0. => paint(old, cell, window, cx),
                        Some(old) => {
                            paint(next, top, window, cx);
                            paint(old, bottom, window, cx);
                            let falling = elapsed < FLIP_HALF;
                            let progress = if falling { elapsed / FLIP_HALF } else { (elapsed - FLIP_HALF) / FLIP_HALF };
                            let fold = if falling { 1. - progress * progress } else { 1. - (1. - progress).powi(2) };
                            let fold_height = half * fold;
                            let flap = Bounds {
                                origin: point(x, y + half - if falling { fold_height } else { px(0.) }),
                                size: size(w, fold_height),
                            };
                            let back = if clock {
                                gpui::rgb(if falling { tile_top } else { tile_bottom }).into()
                            } else { p.bg };
                            window.paint_quad(gpui::fill(flap, back));
                            paint(if falling { old } else { next }, flap, window, cx);
                            window.paint_quad(gpui::fill(flap, gpui::black().opacity(0.3 * (1. - fold))));
                        }
                        None => paint(next, cell, window, cx),
                    }
                    if clock {
                        window.paint_quad(gpui::fill(Bounds {
                            origin: point(x, y + px(8.)), size: size(w, px(1.)),
                        }, gpui::rgb(tile_hinge)));
                    }
                    x += w + if clock { px(1.) } else { px(0.) };
                }
            }).size_full())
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
    fn stopwatch(seconds: u64) -> String {
        let minutes = seconds / 60;
        if minutes < 60 {
            format!("{minutes}:{:02}", seconds % 60)
        } else {
            format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
        }
    }

    fn mount(self, window: &mut Window, cx: &mut App) -> gpui::Entity<Clock> {
        let key = (if self.countdown { "reset" } else { "elapsed" }, self.since.to_bits() as usize);
        window.use_keyed_state(key, cx, |_, _| self)
    }

    fn now() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64
    }
}

impl Render for Clock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Self::now();
        let elapsed = if self.countdown { self.since - now } else { now - self.since };
        crate::display_time::render(window, cx, |_, _| {
            let step = if self.stopwatch { 1000. } else { crate::display_time::duration_step(elapsed) };
            if self.countdown {
                if elapsed >= 1000. {
                    crate::display_time::remaining(self.since, now, step);
                }
            } else {
                crate::display_time::elapsed(self.since, now, step);
            }
        });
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
        } else {
            Self::stopwatch(seconds)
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
            line.child(if self.countdown { trf("· resets in {text}", &[("text", &text)]) } else { text.clone() })
        })
    }
}
