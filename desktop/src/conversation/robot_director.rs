use rand::Rng as _;
use std::f32::consts::{PI, TAU};

pub(super) const UNIT: f32 = 34. / 512.;
pub(super) const START: f32 = 4. - 60. * UNIT;
const BODY_RIGHT: f32 = 452. * UNIT;
const LO: f32 = START + 30.;
const LINE_X: f32 = 40.;
const HOVER: f32 = 62. - 181. * UNIT - 27.;
const GRAVITY: f32 = 9000. * UNIT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Idle,
    Delegating,
    Work,
    Ending,
    Stopped,
}

impl Mode {
    fn on_floor(self) -> bool {
        matches!(self, Self::Idle | Self::Delegating)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Frame {
    pub x: f32,
    pub lift: f32,
    pub slab_x: [f32; 3],
    pub slab_y: [f32; 3],
    pub slab_turn: [f32; 3],
    pub lean: f32,
    pub head_turn: f32,
    pub fold: f32,
    pub spin: f32,
    pub squash: f32,
    pub blink: bool,
    pub traveling: bool,
    pub next: f32,
    pub active: bool,
}

impl Frame {
    pub fn settled(mode: Mode, width: f32) -> Self {
        let width = width.min(1084.);
        let max = (width - BODY_RIGHT - 6.).max(START);
        Self {
            x: if mode.on_floor() || mode == Mode::Stopped {
                (width * 0.62).clamp(START, max)
            } else {
                START
            },
            lift: if mode == Mode::Work { HOVER } else { 0. },
            next: f32::INFINITY,
            ..Self::default()
        }
    }

    pub fn label_clip(self) -> f32 {
        (self.x - START - 6.).clamp(0., 2000.).round()
    }
}

#[derive(Clone, Copy)]
struct Gait {
    period: f32,
    swing: f32,
    stagger: f32,
    stride: f32,
    lead: f32,
    tail: f32,
}

impl Gait {
    const STROLL: Self = Self {
        period: 0.34,
        swing: 0.25,
        stagger: 0.08,
        stride: 110.,
        lead: 0.12,
        tail: 0.25,
    };
    const BRISK: Self = Self {
        period: 0.28,
        swing: 0.21,
        stagger: 0.07,
        stride: 125.,
        ..Self::STROLL
    };
    const QUICK: Self = Self {
        period: 0.22,
        swing: 0.17,
        stagger: 0.055,
        stride: 150.,
        ..Self::STROLL
    };
    const DASH: Self = Self {
        period: 0.1,
        swing: 0.13,
        stagger: 0.025,
        stride: 260.,
        lead: 0.01,
        tail: 0.04,
    };
}

#[derive(Clone, Copy)]
enum TripKind {
    Gait(Gait, u32),
    Roll(f32),
}

#[derive(Clone, Copy)]
struct Trip {
    at: f32,
    from: f32,
    to: f32,
    duration: f32,
    kind: TripKind,
    dash: bool,
}

impl Trip {
    fn gait(at: f32, from: f32, to: f32, gait: Gait, dash: bool) -> Self {
        let steps = ((to - from).abs() / (gait.stride * UNIT)).ceil().max(1.) as u32;
        Self {
            at,
            from,
            to,
            dash,
            duration: gait.lead
                + (steps - 1) as f32 * gait.period
                + 2. * gait.stagger
                + gait.swing
                + gait.tail,
            kind: TripKind::Gait(gait, steps),
        }
    }

    fn roll(at: f32, from: f32, to: f32, duration: f32, dash: bool) -> Self {
        let turns = ((to - from).abs() / (TAU * 187. * UNIT)).round().max(1.);
        Self {
            at,
            from,
            to,
            duration,
            kind: TripKind::Roll(turns),
            dash,
        }
    }

    fn sample(self, now: f32, frame: &mut Frame) {
        let time = now - self.at;
        let distance = self.to - self.from;
        let direction = distance.signum();
        frame.traveling = true;
        frame.active = true;
        match self.kind {
            TripKind::Gait(gait, steps) => {
                let stride = distance / steps as f32 / UNIT;
                for slab in 0..3 {
                    let order = if direction > 0. { 2 - slab } else { slab };
                    let time = time - gait.lead - order as f32 * gait.stagger;
                    let completed = ((time - gait.swing) / gait.period + 1.)
                        .floor()
                        .clamp(0., steps as f32);
                    let mut offset = stride * completed;
                    let mut lift = 0.;
                    for step in (completed as u32)..steps {
                        let progress = (time - step as f32 * gait.period) / gait.swing;
                        if progress <= 0. {
                            break;
                        }
                        offset += stride * ease(progress);
                        lift += (PI * progress.clamp(0., 1.)).sin();
                    }
                    let lift = lift.min(1.);
                    frame.slab_x[slab] = offset;
                    frame.slab_y[slab] = -lift * if slab == 1 { 18. } else { 30. };
                    frame.slab_turn[slab] =
                        direction * 7. * lift * if slab == 1 { 0.5 } else { 1. };
                }
                // Following the slabs' mean keeps each planted slab anchored to the floor.
                let mean = frame.slab_x.iter().sum::<f32>() / 3.;
                for x in &mut frame.slab_x {
                    *x -= mean;
                }
                frame.x = self.from + mean * UNIT;
                let end = self.duration - gait.tail;
                frame.lean =
                    2.2 * direction * (fit(time, 0.02, 0.22) - fit(time, end - 0.15, end + 0.1));
            }
            TripKind::Roll(turns) => {
                let fold = (self.duration * 0.2).min(0.1);
                let unfold = (self.duration * 0.26).min(0.15);
                frame.fold = (1. - (1. - fit(time, 0., fold)).powi(3))
                    * (1. - ease(fit(time, self.duration - unfold, self.duration)));
                let progress = ease(fit(time, fold * 0.4, self.duration - unfold * 0.5));
                frame.spin = direction * turns * 360. * progress;
                frame.x = self.from + distance * progress;
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Air {
    Ground,
    Hover(Option<f32>),
    Fall { at: f32, height: f32 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gesture {
    Look,
    Check,
    Sway,
    Tilt,
    Hop,
}

#[derive(Clone, Copy)]
struct Act {
    kind: Gesture,
    at: f32,
    hold: f32,
    side: f32,
    vertical: f32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Targets {
    pub caret: Option<f32>,
    pub agents: Option<(f32, f32)>,
}

pub(super) struct Director {
    mode: Mode,
    enabled: bool,
    x: f32,
    max: f32,
    trip: Option<Trip>,
    air: Air,
    act: Option<Act>,
    big: f32,
    small: f32,
    blink: f32,
    last_type: f32,
    last_yield: f32,
    last_check: f32,
    last_stroll: f32,
    last_scoot: f32,
    last_visit: f32,
    last_big: usize,
    pointer: Option<(f32, f32, f32)>,
}

impl Director {
    pub fn new(mode: Mode, now: f32, width: f32, enabled: bool) -> Self {
        let max = (width.min(1084.) - BODY_RIGHT - 6.).max(START);
        let air = if mode == Mode::Work {
            Air::Hover(None)
        } else {
            Air::Ground
        };
        let mut director = Self {
            mode,
            enabled,
            max,
            air,
            x: Frame::settled(mode, width).x,
            trip: None,
            act: None,
            big: now,
            small: now,
            blink: now + range(2.6, 6.4),
            last_type: -99.,
            last_yield: now,
            last_check: -99.,
            last_stroll: -99.,
            last_scoot: -99.,
            last_visit: -99.,
            last_big: usize::MAX,
            pointer: None,
        };
        director.rest(now);
        director
    }

    pub fn set_mode(&mut self, mode: Mode, now: f32, width: f32, enabled: bool) {
        if self.enabled != enabled {
            *self = Self::new(mode, now, width, enabled);
            return;
        }
        self.max = (width.min(1084.) - BODY_RIGHT - 6.).max(START);
        self.x = self.x.clamp(START, self.max);
        if self.mode == mode {
            return;
        }

        let old = self.mode;
        self.mode = mode;
        self.act = None;
        if mode == Mode::Work
            && !(old == Mode::Ending && matches!(self.air, Air::Hover(_)))
            && !self.trip.is_some_and(|trip| trip.dash)
        {
            self.cut(now);
            if enabled && (self.x - START).abs() >= 2. {
                self.air = Air::Ground;
                let distance = self.x - START;
                self.trip = Some(if distance < 44. {
                    Trip::gait(now, self.x, START, Gait::DASH, true)
                } else {
                    Trip::roll(
                        now,
                        self.x,
                        START,
                        (0.3 + distance / 1500.).clamp(0.34, 0.5),
                        true,
                    )
                });
            } else {
                self.x = START;
                self.air = Air::Hover(enabled.then_some(now));
            }
        } else if mode.on_floor() || mode == Mode::Stopped {
            self.cut(now);
            let height = self.height(now);
            if enabled && height > UNIT {
                self.air = Air::Fall { at: now, height };
            } else {
                self.air = Air::Ground;
                self.rest(now);
            }
        }
    }

    fn cut(&mut self, now: f32) {
        if let Some(trip) = self.trip.take() {
            let mut frame = Frame::default();
            trip.sample(now, &mut frame);
            self.x = frame.x.clamp(START, self.max);
        }
    }

    pub fn pointer(&mut self, x: f32, y: f32, now: f32) {
        self.pointer = Some((x, y, now));
    }

    pub fn input(&mut self, now: f32, typing: bool, targets: Targets) {
        if !self.enabled {
            return;
        }
        let fresh = now - self.last_type > 2.5;
        if typing {
            self.last_type = now;
        } else {
            self.last_yield = now;
        }
        if !self.mode.on_floor() {
            return;
        }
        if self.trip.is_some()
            || self.act.is_some_and(|act| {
                (typing && fresh) || matches!(act.kind, Gesture::Hop | Gesture::Tilt)
            })
        {
            self.cut(now);
            self.act = None;
            self.big = now
                + if typing {
                    3. + range(0.5, 1.5)
                } else {
                    1.5 + range(0.6, 1.6)
                };
        }
        if typing && fresh && matches!(self.air, Air::Ground) {
            self.look(now, targets.caret, 0.9, 0.9, Gesture::Look);
        }
    }

    fn rest(&mut self, now: f32) {
        self.last_yield = now;
        self.big = now + range(2., 4.);
        self.small = now
            + if self.mode == Mode::Delegating && now - self.last_check >= 8. {
                range(1., 1.6)
            } else {
                range(1., 2.)
            };
    }

    fn height(&self, now: f32) -> f32 {
        match self.air {
            Air::Ground => 0.,
            Air::Hover(at) => at.map_or(HOVER, |at| {
                let t = (now - at - 0.07).max(0.);
                let omega = TAU / 0.34;
                let damping = 0.6;
                let wave = omega * 0.8 * t;
                HOVER * (1. - (-omega * damping * t).exp() * (wave.cos() + 0.75 * wave.sin()))
            }),
            Air::Fall { at, height } => (height - GRAVITY * (now - at).powi(2) / 2.).max(0.),
        }
    }

    pub fn sample(&mut self, now: f32, targets: Targets) -> Frame {
        let mut frame = Frame {
            x: self.x,
            next: f32::INFINITY,
            ..Frame::default()
        };
        if let Some(trip) = self.trip {
            if now < trip.at + trip.duration + 0.05 {
                trip.sample(now, &mut frame);
                frame.x = frame.x.clamp(START, self.max);
                return frame;
            }
            self.x = trip.to.clamp(START, self.max);
            self.trip = None;
            if trip.dash && self.mode == Mode::Work {
                self.air = Air::Hover(Some(now));
            }
        }
        frame.x = self.x;
        frame.lift = self.height(now);
        match self.air {
            Air::Hover(at) if self.enabled => {
                if let Some(at) = at {
                    let t = now - at;
                    frame.squash = 0.07 * ease(fit(t, 0., 0.07)) * (1. - ease(fit(t, 0.07, 0.19)));
                }
                frame.lift +=
                    11. * UNIT * (now * TAU / 2.4).sin() * (frame.lift / (200. * UNIT)).min(1.);
                frame.active = true;
            }
            Air::Fall { at, height } => {
                let landing = at + (2. * height / GRAVITY).sqrt();
                let t = (now - landing).max(0.);
                frame.squash = 0.09 * (-t * 16.).exp() * (t * 32.).sin();
                if now < landing + 0.26 {
                    frame.active = true;
                } else {
                    self.air = Air::Ground;
                    self.rest(now);
                }
            }
            _ => {}
        }
        if !self.enabled || !self.mode.on_floor() || !matches!(self.air, Air::Ground) {
            return frame;
        }

        let free_at = (self.last_type + 3.).max(self.last_yield + 1.5);
        let typing = now - self.last_type < 3.;
        if self.act.is_some_and(|act| now >= act.at + act.hold + 0.6) {
            self.act = None;
        }
        if now >= self.big {
            if now < free_at {
                self.big = free_at + range(0.4, 1.2);
            } else if self.act.is_some() {
                self.big = now + 0.8;
            } else {
                self.choose_big(now);
            }
        }
        if now >= self.small {
            let check = self.mode == Mode::Delegating && !typing && now - self.last_check >= 9.;
            if self.trip.is_none()
                && self.act.is_none()
                && (check || (now >= self.last_yield + 1.5 && (typing || self.big - now > 1.8)))
            {
                if check {
                    let (x, y) = targets.agents.unwrap_or((self.x + 360., -360.));
                    self.look(
                        now,
                        Some(x),
                        (y / 360.).clamp(-1., 1.),
                        range(1.1, 1.7),
                        Gesture::Check,
                    );
                    self.last_check = now;
                } else if typing && rand::random::<f32>() < 0.4 {
                    self.look(now, targets.caret, 0.9, 0.9, Gesture::Look);
                } else {
                    self.act = Some(Act {
                        kind: Gesture::Sway,
                        at: now,
                        hold: 1.6,
                        side: side(),
                        vertical: 0.,
                    });
                }
            }
            self.small = now
                + if typing {
                    range(4.5, 8.)
                } else {
                    range(2.4, 4.5)
                };
        }
        if now >= self.blink + 0.11 {
            self.blink = now + range(2.6, 6.4);
        }
        frame.blink = now >= self.blink;
        frame.next = self.big.min(self.small).min(self.blink);
        frame.active = frame.blink;
        if let Some(trip) = self.trip {
            trip.sample(now, &mut frame);
        } else if let Some(act) = self.act {
            act.sample(now, &mut frame);
        }
        frame
    }

    fn look(&mut self, now: f32, x: Option<f32>, y: f32, hold: f32, kind: Gesture) {
        let divisor = if kind == Gesture::Check { 360. } else { 260. };
        let side = x.map_or(0., |x| {
            ((x - self.x - 256. * UNIT) / divisor).clamp(-1., 1.)
        });
        self.act = Some(Act {
            kind,
            at: now,
            hold,
            side,
            vertical: y,
        });
    }

    fn choose_big(&mut self, now: f32) {
        let delegating = self.mode == Mode::Delegating;
        let mut stroll = if self.max <= LO || (delegating && self.x + BODY_RIGHT <= LINE_X) {
            0.
        } else {
            10. * (1.
                + if self.last_stroll < 0. {
                    8.
                } else {
                    now - self.last_stroll
                } / 20.)
        };
        if delegating {
            stroll *= 0.3;
        }
        if self.last_big == 0 {
            stroll *= 0.35;
        }
        let scoot =
            if delegating || self.max <= LO || now - self.last_scoot < 25. || self.last_big == 1 {
                0.
            } else {
                0.8
            };
        let weights = [stroll, scoot, 4.5, if delegating { 0. } else { 2.5 }, 3.];
        let mut pick = range(0., weights.iter().sum());
        let choice = weights
            .iter()
            .position(|weight| {
                pick -= weight;
                pick < 0.
            })
            .unwrap_or(4);
        self.last_big = choice;
        let duration = match choice {
            0 => {
                let gait = range(0., 7.5);
                let (min, max, gait) = if gait < 3. {
                    (90., 220., Gait::STROLL)
                } else if gait < 6. {
                    (160., 360., Gait::BRISK)
                } else {
                    (240., 480., Gait::QUICK)
                };
                let (to, gait) = self
                    .visit(now)
                    .unwrap_or_else(|| (self.target(min, max), gait));
                let trip = Trip::gait(now, self.x, to, gait, false);
                self.trip = Some(trip);
                self.last_stroll = now;
                trip.duration
            }
            1 => {
                let to = self.target(220., 760.);
                let duration = (0.8 + (to - self.x).abs() / 450.).clamp(0.9, 1.6);
                self.trip = Some(Trip::roll(now, self.x, to, duration, false));
                self.last_scoot = now;
                duration
            }
            _ => {
                let (kind, hold) = match choice {
                    2 => (Gesture::Tilt, 1.8),
                    3 => (Gesture::Hop, 1.1),
                    _ => (Gesture::Sway, 1.6),
                };
                self.act = Some(Act {
                    kind,
                    hold,
                    at: now,
                    side: side(),
                    vertical: 0.,
                });
                hold + 0.6
            }
        };
        self.big = now + duration + range(1.6, 4.8);
    }

    fn visit(&mut self, now: f32) -> Option<(f32, Gait)> {
        let (x, y, at) = self.pointer?;
        if now - at > 5.
            || now - self.last_visit < 14.
            || rand::random::<f32>() > 0.4
            || !(-320.0..=8.0).contains(&y)
            || !(0.0..=self.max + BODY_RIGHT + 6.).contains(&x)
        {
            return None;
        }
        let delta = x - 256. * UNIT - self.x;
        let target = (self.x + delta.signum() * (delta.abs() - 40.).min(460.)).clamp(LO, self.max);
        let distance = (target - self.x).abs();
        if distance < 40. {
            return None;
        }
        self.last_visit = now;
        Some((
            target,
            if distance > 260. {
                Gait::QUICK
            } else {
                Gait::BRISK
            },
        ))
    }

    fn target(&self, min: f32, max: f32) -> f32 {
        let bias = if self.max - self.x > self.x - LO {
            1.
        } else {
            -1.
        };
        let direction = if rand::random::<f32>() < 0.7 {
            bias
        } else {
            -bias
        };
        let to = (self.x + direction * range(min, max)).clamp(LO, self.max);
        if (to - self.x).abs() < min * 0.6 {
            (self.x - direction * range(min, max)).clamp(LO, self.max)
        } else {
            to
        }
    }
}

impl Act {
    fn sample(self, now: f32, frame: &mut Frame) {
        let t = now - self.at;
        let hold = ease(fit(t, 0., 0.22)) * (1. - ease(fit(t, self.hold, self.hold + 0.45)));
        match self.kind {
            Gesture::Look | Gesture::Check => {
                frame.slab_x = [self.side * 26. * hold; 3];
                frame.slab_y = [self.vertical * 6. * hold; 3];
                frame.lean = self.side * 2.5 * hold;
                frame.head_turn = self.side * 7. * hold;
            }
            Gesture::Sway => {
                let w = self.side * (TAU * 0.9 * t).sin() * (PI * fit(t, 0., 2.2)).sin();
                frame.lean = 1.6 * w;
                frame.head_turn = 5. * w;
            }
            Gesture::Tilt => {
                frame.head_turn = self.side * 15. * (TAU * t / 1.6).sin() * hold;
            }
            Gesture::Hop => {
                let u = fit(t, 0.36, 0.84);
                frame.lift = UNIT * 105. * 4. * u * (1. - u);
                frame.squash = 0.04 * fit(t, 0., 0.28) * (1. - fit(t, 0.3, 0.38));
            }
        }
        frame.active = true;
    }
}

fn range(min: f32, max: f32) -> f32 {
    rand::rng().random_range(min..max)
}

fn side() -> f32 {
    if rand::random() { 1. } else { -1. }
}

pub(super) fn fit(t: f32, start: f32, end: f32) -> f32 {
    ((t - start) / (end - start)).clamp(0., 1.)
}

pub(super) fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        4. * t.powi(3)
    } else {
        1. - 4. * (1. - t).powi(3)
    }
}
