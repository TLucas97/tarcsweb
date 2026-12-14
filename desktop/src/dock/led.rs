//! The 3x3 LED engine from the web's led.tsx: 20 fps steps, a per-dot afterglow, one shared clock.
//! A frame is a pure function of the pattern's elapsed time, so every LED needs only its start time.

use gpui::{
    AnyElement, App, AppContext as _, BoxShadow, Context, ElementId, Entity, Hsla, IntoElement, ParentElement, Render,
    RenderOnce, SharedString, Styled, Window, div, point, prelude::FluentBuilder, px,
};
use std::sync::OnceLock;

const RING: [usize; 8] = [0, 1, 2, 5, 8, 7, 6, 3];
const CHECK: [usize; 4] = [3, 7, 5, 2];
const XS: [usize; 5] = [0, 2, 4, 6, 8];
const TICK: f32 = 0.05;
/// Ticks replayed per frame; the slowest afterglow (tau 0.5) fades below 1e-3 within them.
const HISTORY: u64 = 80;
/// Redraw period while an LED animates; cached parts make each redraw cheaper (measured over idle: 50 ms +7% of a core, 100 ms +3.5%).
const LED_FRAME_MS: u64 = 100;
/// The web's `sm` panel: 2.6 px dots, 1.5 px gaps, 0.7 glow.
const DOT: f32 = 2.6;
const GAP: f32 = 1.5;
const GLOW: f32 = 0.7;
pub(crate) const LED_BOX: f32 = DOT * 3. + GAP * 2.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LedPattern {
    Think,
    Search,
    Read,
    Edit,
    Run,
    Needs,
    Check,
    Calm,
    Delegating,
    Fault,
    Listen,
    /// One gliding dot per running agent, 1 to 8.
    Swarm(u8),
}

/// The working line's text decides the pattern, as the web's `activityOf`.
pub(crate) fn activity_of(step: Option<&str>) -> LedPattern {
    let step = step.unwrap_or_default();
    let starts = |words: &[&str]| {
        words.iter().any(|word| {
            step.strip_prefix(word)
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    };
    if starts(&["Reading", "Fetching", "Lendo", "Buscando"]) {
        LedPattern::Read
    } else if starts(&["Searching", "Pesquisando"]) {
        LedPattern::Search
    } else if starts(&["Editing", "Writing", "Editando", "Escrevendo"]) {
        LedPattern::Edit
    } else if starts(&["Running", "Stopping", "Starting", "Executando", "Parando", "Iniciando"]) {
        LedPattern::Run
    } else {
        LedPattern::Think
    }
}

struct Sim {
    b: [f32; 9],
    k: u64,
    last: Option<usize>,
    hold: u16,
    seed: u64,
}

impl Sim {
    fn hit(&mut self, i: usize, v: f32) {
        self.b[i] = self.b[i].max(v);
    }

    /// Seeded per LED and tick, so a replayed frame draws the same "random" dots.
    fn rand(&self, salt: u64) -> f32 {
        let mut z = self.seed ^ self.k.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ salt.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
}

impl LedPattern {
    fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    fn tau(self) -> f32 {
        match self {
            Self::Think => 0.38,
            Self::Search | Self::Needs | Self::Listen => 0.2,
            Self::Read => 0.13,
            Self::Edit => 0.16,
            Self::Run => 0.14,
            Self::Check => 0.25,
            Self::Calm => 0.5,
            Self::Delegating => 0.32,
            Self::Fault => 0.07,
            Self::Swarm(_) => 0.3,
        }
    }

    fn floor(self, i: usize) -> f32 {
        if matches!(self, Self::Search) && i == 4 { 0.22 } else { 0. }
    }

    /// Check draws its mark once and then holds; every other pattern loops.
    fn settled(self, k: u64) -> bool {
        matches!(self, Self::Check) && k > 5
    }

    /// The resting frame for reduced motion, Lite, a hidden window or no connection.
    pub(crate) fn still(self) -> [f32; 9] {
        let mut b = [0.; 9];
        let lit: &[usize] = match self {
            Self::Think | Self::Calm => &[4],
            Self::Search => &[4, 1, 2],
            Self::Read => &[0, 1, 2],
            Self::Edit => &[0, 1, 2, 3, 4],
            Self::Run => &[3, 4, 5],
            Self::Needs => &RING,
            Self::Check => &CHECK,
            Self::Listen => &[1, 3, 4, 5, 7],
            Self::Delegating => &[1, 3, 5, 7],
            Self::Fault => &XS,
            Self::Swarm(n) => {
                let n = n.clamp(1, 8) as usize;
                for a in 0..n {
                    b[RING[a * 8 / n]] = 1.;
                }
                b[4] = 0.25;
                return b;
            }
        };
        for &i in lit {
            b[i] = 1.;
        }
        b
    }

    fn step(self, m: &mut Sim) {
        let k = m.k;
        let kf = k as f32;
        match self {
            Self::Think => {
                if k % 4 == 0 {
                    let mut salt = 0;
                    let i = loop {
                        let i = ((m.rand(salt) * 9.) as usize).min(8);
                        salt += 1;
                        if Some(i) != m.last {
                            break i;
                        }
                    };
                    m.last = Some(i);
                    m.hit(i, 1.);
                }
            }
            Self::Search => {
                if k % 2 == 0 {
                    m.hit(RING[(k / 2 % 8) as usize], 1.);
                }
            }
            Self::Read => {
                let c = (k / 2 % 12) as usize;
                if k % 2 == 0 && c < 9 {
                    m.hit(c, 1.);
                }
            }
            Self::Edit => {
                if k % 3 != 0 {
                    return;
                }
                let c = (k / 3 % 13) as usize;
                if c < 9 {
                    m.hold |= 1 << c;
                    m.hit(c, 1.);
                }
                if c == 12 {
                    m.hold = 0;
                }
            }
            Self::Run => {
                let c = (k / 2 % 4) as usize;
                if k % 2 == 0 && c < 3 {
                    for r in 0..3 {
                        m.hit(r * 3 + c, if r == 1 { 1. } else { 0.75 });
                    }
                }
            }
            Self::Needs => {
                let b = 0.62 + 0.38 * (0.5 + 0.5 * (kf / 20. * std::f32::consts::PI).cos());
                for i in RING {
                    m.hit(i, if k < 12 { 1. } else { b });
                }
            }
            Self::Check => {
                for (n, i) in CHECK.into_iter().enumerate() {
                    if kf >= n as f32 * 1.4 {
                        m.b[i] = 1.;
                    }
                }
            }
            Self::Listen => match k % 18 {
                0 => m.hit(4, 1.),
                3 => [1, 3, 5, 7].into_iter().for_each(|i| m.hit(i, 0.8)),
                6 => [0, 2, 6, 8].into_iter().for_each(|i| m.hit(i, 0.5)),
                _ => {}
            },
            Self::Calm => {
                let b = 0.5 + 0.4 * (0.5 + 0.5 * (kf / 32. * std::f32::consts::PI).cos());
                m.hit(4, b);
                for i in [1, 3, 5, 7] {
                    m.hit(i, b * 0.3);
                }
            }
            Self::Delegating => glide(m, (k % 48) as f32 / 6., 0.9),
            Self::Fault => {
                if k <= 10 {
                    if k % 2 == 0 {
                        XS.into_iter().for_each(|i| m.hit(i, 1.25));
                    }
                    return;
                }
                let b = 0.42 + 0.16 * (0.5 + 0.5 * (kf / 8. * std::f32::consts::PI).cos());
                XS.into_iter().for_each(|i| m.hit(i, b));
                if m.rand(0) < 0.04 {
                    m.hit(XS[((m.rand(1) * 5.) as usize).min(4)], 1.);
                }
            }
            Self::Swarm(n) => {
                let n = n.clamp(1, 8) as f32;
                for a in 0..n as u32 {
                    glide(m, (kf + a as f32 * 48. / n) % 48. / 6., 0.95);
                }
                m.hit(4, 0.25);
            }
        }
    }

    fn decay(self, m: &mut Sim, dt: f32) {
        let f = (-dt / self.tau()).exp();
        for i in 0..9 {
            let held = if m.hold & (1 << i) != 0 { 1. } else { 0. };
            m.b[i] = (m.b[i] * f).max(self.floor(i)).max(held);
        }
    }

    /// Dot brightness `t` seconds after the pattern started: replay the recent ticks, then decay to `t`.
    pub(crate) fn frame(self, t: f32, seed: u64) -> [f32; 9] {
        let ticks = ticks_at(t);
        let mut start = ticks.saturating_sub(HISTORY);
        if matches!(self, Self::Edit) {
            // Edit holds dots for a 39-tick cycle; replay from a cycle start so the held set is exact.
            start = (ticks.saturating_sub(39) / 39 * 39).saturating_sub(1);
        }
        let mut m = Sim { b: [0.; 9], k: start, last: None, hold: 0, seed };
        for k in start + 1..=ticks {
            self.decay(&mut m, TICK);
            m.k = k;
            self.step(&mut m);
        }
        self.decay(&mut m, (t - ticks as f32 * TICK).max(0.));
        m.b
    }
}

/// Whole ticks at `t`, tolerant of float error so a frame on a tick boundary counts that tick.
fn ticks_at(t: f32) -> u64 {
    (t.max(0.) / TICK + 1e-3) as u64
}

/// One dot gliding round the ring: position `p` in ring slots, split across the two neighbours.
fn glide(m: &mut Sim, p: f32, peak: f32) {
    let i = p as usize % 8;
    let f = p - p.floor();
    m.hit(RING[i], peak * (1. - f).sqrt());
    m.hit(RING[(i + 1) % 8], peak * f.sqrt());
}

/// Capture hook: `TARCSWEB_GPUI_CAPTURE_LED=tasks=think;agents=swarm3;dock=read,-` forces patterns per slot
/// (`-` shows none), `_T=0.35` freezes every LED at that second and `_FRAME_MS` changes the redraw period.
struct Capture {
    slots: Vec<(String, Vec<Option<LedPattern>>)>,
    at: Option<f32>,
    frame_ms: Option<u64>,
}

fn capture() -> Option<&'static Capture> {
    static CAPTURE: OnceLock<Option<Capture>> = OnceLock::new();
    CAPTURE
        .get_or_init(|| {
            let spec = std::env::var("TARCSWEB_GPUI_CAPTURE_LED").ok()?;
            let slots = spec
                .split(';')
                .filter_map(|slot| slot.split_once('='))
                .map(|(name, list)| (name.trim().to_owned(), list.split(',').map(parse).collect()))
                .collect();
            let var = |name: &str| std::env::var(format!("TARCSWEB_GPUI_CAPTURE_LED_{name}")).ok();
            let at = var("T").and_then(|t| t.parse().ok());
            let frame_ms = var("FRAME_MS").and_then(|ms| ms.parse().ok()).filter(|ms| *ms > 0);
            Some(Capture { slots, at, frame_ms })
        })
        .as_ref()
}

fn parse(name: &str) -> Option<LedPattern> {
    let name = name.trim();
    Some(match name {
        "think" => LedPattern::Think,
        "search" => LedPattern::Search,
        "read" => LedPattern::Read,
        "edit" => LedPattern::Edit,
        "run" => LedPattern::Run,
        "needs" => LedPattern::Needs,
        "check" => LedPattern::Check,
        "calm" => LedPattern::Calm,
        "delegating" => LedPattern::Delegating,
        "fault" => LedPattern::Fault,
        "listen" => LedPattern::Listen,
        _ => LedPattern::Swarm(name.strip_prefix("swarm")?.parse().ok()?),
    })
}

/// The forced pattern for a capture slot, `Some(None)` for no LED; `index` picks from a list, wrapping.
pub(crate) fn captured(slot: &str, index: usize) -> Option<Option<LedPattern>> {
    let (_, list) = capture()?.slots.iter().find(|(name, _)| name == slot)?;
    (!list.is_empty()).then(|| list[index % list.len()])
}

/// An inactive window steps at the work pulse's rate; activation refreshes the window back to full rate.
fn frame_ms(active: bool) -> u64 {
    capture()
        .and_then(|capture| capture.frame_ms)
        .unwrap_or(if active { LED_FRAME_MS } else { super::PULSE_STEP_MS })
}

struct Started {
    pattern: LedPattern,
    at: f32,
}

#[derive(IntoElement, Clone)]
pub(crate) struct Led {
    key: SharedString,
    pattern: LedPattern,
    on: Hsla,
    off: Hsla,
    live: bool,
    slot: Option<f32>,
}

impl Led {
    /// `key` keeps the LED's start time across frames; `live` is false offline, under Lite or hidden.
    pub(crate) fn new(key: impl Into<SharedString>, pattern: LedPattern, on: Hsla, off: Hsla, live: bool) -> Self {
        Self { key: key.into(), pattern, on, off, live, slot: None }
    }

    /// Lay the LED out as a square of `size` px and let the panel bleed past it, centred.
    pub(crate) fn in_slot(mut self, size: f32) -> Self {
        self.slot = Some(size);
        self
    }
}

/// Each LED draws in its own view, so a clock tick re-renders the LED and its ancestors, never its siblings.
struct LedView(Option<Led>);

impl Render for LedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.clone().map_or_else(|| gpui::Empty.into_any_element(), |led| led.draw(window, cx))
    }
}

#[derive(Default)]
struct LedViews(std::collections::HashMap<SharedString, Entity<LedView>>);

impl gpui::Global for LedViews {}

impl RenderOnce for Led {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.key.clone();
        let view = match cx.default_global::<LedViews>().0.get(&key) {
            Some(view) => view.clone(),
            None => {
                let view = cx.new(|_| LedView(None));
                cx.default_global::<LedViews>().0.insert(key, view.clone());
                view
            }
        };
        view.update(cx, |view, _| view.0 = Some(self));
        view
    }
}

impl Led {
    fn draw(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let frozen = capture().and_then(|capture| capture.at);
        let live = frozen.is_some() || (self.live && !cx.reduce_motion() && window.is_visible());
        let dots = if let Some(t) = frozen {
            self.pattern.frame(t, seed(&self.key))
        } else if live {
            let period = frame_ms(window.is_window_active());
            let now = {
                let clock = cx.default_global::<super::PulseClock>();
                let start = *clock.start.get_or_insert_with(std::time::Instant::now);
                let ms = start.elapsed().as_millis() as u64 / period * period;
                ms as f32 / 1000.
            };
            let pattern = self.pattern;
            let state = window.use_keyed_state((ElementId::from("led"), self.key.clone()), cx, |_, _| Started { pattern, at: now });
            let at = state.update(cx, |started, _| {
                if !started.pattern.same_kind(pattern) {
                    started.at = now;
                }
                started.pattern = pattern;
                started.at
            });
            let t = now - at;
            if !pattern.settled(ticks_at(t)) {
                super::pulse_step(window, cx, period);
            }
            pattern.frame(t, seed(&self.key))
        } else {
            self.pattern.still()
        };
        let (on, off) = (self.on, self.off);
        let panel = div()
            .flex_none()
            .size(px(LED_BOX))
            .flex()
            .flex_col()
            .justify_between()
            .children(dots.chunks_exact(3).map(|row| {
                div().flex().justify_between().children(row.iter().map(|&v| {
                    div().relative().size(px(DOT)).rounded_full().bg(off).when(v > 0.01, |dot| {
                        dot.child(div().absolute().size_full().rounded_full().bg(on.opacity((v * 1.05).min(1.))).shadow(vec![
                            BoxShadow {
                                color: on.opacity((0.9 * v).min(0.9)),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(DOT * 1.6 * v.min(2.) * GLOW),
                                spread_radius: px(0.),
                                inset: false,
                            },
                        ]))
                    })
                }))
            }));
        match self.slot {
            Some(size) => div().flex_none().relative().size(px(size))
                .child(panel.absolute().left(px((size - LED_BOX) / 2.)).top(px((size - LED_BOX) / 2.)))
                .into_any_element(),
            None => div().flex_none().child(panel).into_any_element(),
        }
    }
}

fn seed(key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}
