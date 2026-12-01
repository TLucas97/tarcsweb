use super::Desktop;
use crate::protocol::{ClientMessage, SeqEvent, ServerEvent, ServerMessage, Status};
use crate::state::SessionState;
use gpui::{
    AnyElement, AsyncWindowContext, Bounds, Context, IntoElement, Keystroke, ListOffset, Pixels,
    Styled, WeakEntity, Window, canvas, px, size,
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde::Serialize;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const RSS_LIMIT_KIB: u64 = 3 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(8);
const LATEST_HISTORY: i64 = (1 << 53) - 1;
const SCENARIOS: [&str; 9] = [
    "switch",
    "soak",
    "scroll",
    "stream",
    "giant",
    "resize",
    "theme",
    "composer",
    "reconnect",
];
type Result<T = ()> = std::result::Result<T, String>;

pub struct Config {
    scenarios: Vec<&'static str>,
    iterations: Option<usize>,
    seed: u64,
}

impl Config {
    pub fn from_env() -> Result<Option<Self>> {
        let Ok(mode) = std::env::var("TARCSWEB_STRESS") else {
            return Ok(None);
        };
        let scenarios = if mode == "all" {
            SCENARIOS.to_vec()
        } else {
            vec![
                *SCENARIOS
                    .iter()
                    .find(|name| **name == mode)
                    .ok_or_else(|| format!("Unknown stress scenario: {mode}"))?,
            ]
        };
        let iterations = std::env::var("TARCSWEB_STRESS_N")
            .ok()
            .map(|value| {
                value
                    .parse::<usize>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| "TARCSWEB_STRESS_N must be a positive integer".to_string())
            })
            .transpose()?;
        let seed = std::env::var("TARCSWEB_STRESS_SEED")
            .ok()
            .map(|value| {
                value
                    .parse::<u64>()
                    .map_err(|_| "Invalid stress seed".to_string())
            })
            .transpose()?
            .unwrap_or(42);
        Ok(Some(Self {
            scenarios,
            iterations,
            seed,
        }))
    }
}

#[derive(Clone)]
pub(super) struct OpeningPaint {
    started: Instant,
    events: usize,
    rows: usize,
    painted: Rc<Cell<bool>>,
}

impl OpeningPaint {
    pub(super) fn new(started: Instant, events: usize, rows: usize) -> Self {
        Self {
            started,
            events,
            rows,
            painted: Rc::new(Cell::new(false)),
        }
    }

    fn record(&self) {
        if !self.painted.replace(true) {
            eprintln!(
                "Session frame: {} ms, {} events, {} rows",
                self.started.elapsed().as_millis(),
                self.events,
                self.rows
            );
        }
    }
}

#[derive(Clone, Copy, Default)]
struct PaintedFrame {
    serial: u64,
    at: Option<Instant>,
    width: Pixels,
    snapshot: u64,
    last_row_visible: bool,
    at_start: bool,
    at_end: bool,
    follows: bool,
    top: ListOffset,
}

#[derive(Default)]
struct PaintState {
    requested_at: Option<Instant>,
    painted_rows: Vec<(usize, Bounds<Pixels>)>,
    frame: PaintedFrame,
}

#[derive(Clone, Default)]
pub(crate) struct FrameProbe {
    paint: Rc<RefCell<PaintState>>,
    run: Arc<Mutex<Option<Run>>>,
}

impl FrameProbe {
    pub(super) fn request_frame(&self) {
        self.paint
            .borrow_mut()
            .requested_at
            .get_or_insert_with(Instant::now);
    }

    pub(crate) fn row_marker(&self, index: usize) -> impl IntoElement {
        let paint = self.paint.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), _, _| paint.borrow_mut().painted_rows.push((index, bounds)),
        )
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
    }

    fn record(&self, list: &gpui::ListState, width: Pixels, snapshot: u64) {
        let mut paint = self.paint.borrow_mut();
        let top = list.logical_scroll_top();
        let viewport = list.viewport_bounds();
        let count = list.item_count();
        let last_bounds = paint
            .painted_rows
            .iter()
            .find(|(index, _)| index + 1 == count)
            .map(|(_, bounds)| *bounds);
        let intersects = |bounds: &Bounds<Pixels>| {
            bounds.top() < viewport.bottom() && bounds.bottom() > viewport.top()
        };
        let last_row_visible = count == 0 || last_bounds.as_ref().is_some_and(intersects);
        let at_start = count == 0
            || paint.painted_rows.iter().any(|(index, bounds)| {
                *index == 0 && intersects(bounds) && bounds.top() >= viewport.top() - px(1.)
            });
        let at_end = count == 0
            || last_bounds.is_some_and(|bounds| bounds.bottom() <= viewport.bottom() + px(1.));
        paint.painted_rows.sort_unstable_by_key(|(index, _)| *index);
        let mut visible = paint
            .painted_rows
            .iter()
            .filter(|(_, bounds)| intersects(bounds));
        let mut previous = visible.next();
        let mut blank_rows = usize::from(count > 0 && previous.is_none());
        for row in visible {
            if let Some((index, bounds)) = previous {
                blank_rows += row
                    .0
                    .saturating_sub(index + 1)
                    .max(usize::from(row.1.top() > bounds.bottom() + px(1.)));
            }
            previous = Some(row);
        }
        paint.frame = PaintedFrame {
            serial: paint.frame.serial + 1,
            at: Some(Instant::now()),
            width,
            snapshot,
            top,
            last_row_visible,
            at_start,
            at_end,
            follows: list.is_following_tail(),
        };
        paint.painted_rows.clear();
        if let Some(requested_at) = paint.requested_at.take() {
            self.with_run(|run| {
                run.frames.push(ms(requested_at.elapsed()));
                run.blank_rows += blank_rows;
                run.blank_frames += usize::from(blank_rows > 0);
            });
        }
    }

    fn with_run(&self, apply: impl FnOnce(&mut Run)) {
        if let Some(run) = self
            .run
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_mut()
        {
            apply(run);
        }
    }
}

pub(super) fn paint_marker(desktop: &Desktop) -> Option<AnyElement> {
    let opening = desktop.first_paint.clone();
    let probe = desktop.stress.clone();
    if probe.is_none() && opening.as_ref().is_none_or(|paint| paint.painted.get()) {
        return None;
    }
    let list = desktop.list.clone();
    let snapshot = desktop.snapshot_number;
    Some(
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                if let Some(opening) = opening {
                    opening.record();
                }
                if let Some(probe) = probe {
                    probe.record(&list, window.viewport_size().width, snapshot);
                }
            },
        )
        .h(px(0.))
        .into_any_element(),
    )
}

struct Run {
    scenario: &'static str,
    timestamp: u128,
    seed: u64,
    iterations: usize,
    steps: Vec<f64>,
    phases: BTreeMap<&'static str, Vec<f64>>,
    frames: Vec<f64>,
    rss_start_kib: u64,
    rss_peak_kib: u64,
    rss_initial_hwm_kib: u64,
    rss_checkpoints: Vec<RssCheckpoint>,
    blank_rows: usize,
    blank_frames: usize,
    anchor_errors: usize,
    errors: Vec<String>,
}

#[derive(Serialize)]
struct RssCheckpoint {
    switches: usize,
    rss_kib: u64,
    growth_from_start_kib: i64,
    growth_since_last_checkpoint_kib: i64,
}

#[derive(Default, Serialize)]
struct Timing {
    samples: usize,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
    max_ms: Option<f64>,
}

impl Timing {
    fn from_samples(samples: &[f64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut ordered = samples.to_vec();
        ordered.sort_by(f64::total_cmp);
        let rank = |percent: usize| ordered[(ordered.len() * percent).div_ceil(100) - 1];
        Self {
            samples: ordered.len(),
            p50_ms: Some(rank(50)),
            p95_ms: Some(rank(95)),
            max_ms: ordered.last().copied(),
        }
    }
}

#[derive(Serialize)]
struct Report<'a> {
    scenario: &'a str,
    seed: u64,
    iterations: usize,
    steps: Timing,
    phases: BTreeMap<&'a str, Timing>,
    frames: Timing,
    frame_hook: &'a str,
    frames_over_16_7_ms: usize,
    frames_over_33_ms: usize,
    rss_start_kib: u64,
    rss_end_kib: u64,
    rss_peak_kib: u64,
    rss_checkpoints: &'a [RssCheckpoint],
    blank_rows: usize,
    blank_frames: usize,
    anchor_errors: usize,
    errors: &'a [String],
}

impl Run {
    fn new(scenario: &'static str, seed: u64) -> Self {
        let rss = rss_kib();
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        Self {
            scenario,
            timestamp,
            seed,
            iterations: 0,
            steps: Vec::new(),
            phases: BTreeMap::new(),
            frames: Vec::new(),
            rss_start_kib: rss,
            rss_peak_kib: rss,
            rss_initial_hwm_kib: proc_value("VmHWM:"),
            rss_checkpoints: Vec::new(),
            blank_rows: 0,
            blank_frames: 0,
            anchor_errors: 0,
            errors: Vec::new(),
        }
    }

    fn save(&self) -> Result<PathBuf> {
        let end = rss_kib();
        let hwm = proc_value("VmHWM:");
        let peak = if hwm > self.rss_initial_hwm_kib {
            hwm
        } else {
            end
        };
        let report = Report {
            scenario: self.scenario,
            seed: self.seed,
            iterations: self.iterations,
            steps: Timing::from_samples(&self.steps),
            phases: self
                .phases
                .iter()
                .map(|(&phase, samples)| (phase, Timing::from_samples(samples)))
                .collect(),
            frames: Timing::from_samples(&self.frames),
            frame_hook: "Earliest requested update to the final GPUI canvas paint callback; excludes GPU presentation",
            frames_over_16_7_ms: self.frames.iter().filter(|&&ms| ms > 16.7).count(),
            frames_over_33_ms: self.frames.iter().filter(|&&ms| ms > 33.).count(),
            rss_start_kib: self.rss_start_kib,
            rss_end_kib: end,
            rss_peak_kib: self.rss_peak_kib.max(peak),
            rss_checkpoints: &self.rss_checkpoints,
            blank_rows: self.blank_rows,
            blank_frames: self.blank_frames,
            anchor_errors: self.anchor_errors,
            errors: &self.errors,
        };
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stress");
        fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let path = dir.join(format!("{}-{}.json", self.timestamp, self.scenario));
        let json = serde_json::to_vec_pretty(&report).map_err(|error| error.to_string())?;
        fs::write(&path, json).map_err(|error| error.to_string())?;
        println!(
            "{}: {} iterations, step p50/p95/max {} / {} / {} ms, {} frames >16.7 ms, RSS {:.1}→{:.1} MiB, {} errors, {}",
            self.scenario,
            self.iterations,
            rate(report.steps.p50_ms),
            rate(report.steps.p95_ms),
            rate(report.steps.max_ms),
            report.frames_over_16_7_ms,
            self.rss_start_kib as f64 / 1024.,
            end as f64 / 1024.,
            self.errors.len(),
            path.display()
        );
        Ok(path)
    }
}

fn rate(value: Option<f64>) -> String {
    value.map_or_else(|| "n/a".into(), |value| format!("{value:.2}"))
}

fn rss_kib() -> u64 {
    proc_value("VmRSS:")
}

fn proc_value(key: &str) -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let row = status.lines().find_map(|line| line.strip_prefix(key))?;
            row.split_whitespace().next()?.parse().ok()
        })
        .unwrap_or(0)
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

pub(super) fn start(config: Config, window: &Window, cx: &Context<Desktop>) -> FrameProbe {
    let probe = FrameProbe::default();
    let task_probe = probe.clone();
    let panic_run = probe.run.clone();
    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(mut state) = panic_run.try_lock()
            && let Some(run) = state.as_mut()
        {
            let location = info.location().map_or_else(
                || "unknown location".into(),
                |loc| format!("{}:{}", loc.file(), loc.line()),
            );
            run.errors.push(format!("Panic at {location}"));
            let _ = run.save();
        }
        old_hook(info);
    }));
    cx.spawn_in(window, async move |entity, cx| {
        let mut runner = Runner {
            entity,
            cx,
            probe: task_probe,
            ranking: Vec::new(),
            seed: config.seed,
        };
        let mut failed = false;
        for scenario in config.scenarios {
            *runner.probe.run.lock().unwrap() = Some(Run::new(scenario, config.seed));
            let result = runner.scenario(scenario, config.iterations).await;
            if let Err(error) = result {
                runner.probe.with_run(|run| run.errors.push(error));
            }
            let run = runner.probe.run.lock().unwrap().take();
            if let Some(run) = run {
                failed |= !run.errors.is_empty();
                if let Err(error) = run.save() {
                    eprintln!("Stress report could not be written: {error}");
                    failed = true;
                }
                if run.rss_peak_kib > RSS_LIMIT_KIB || rss_kib() > RSS_LIMIT_KIB {
                    break;
                }
            }
        }
        if failed {
            let _ = runner.access(|app, _, _| app.runtime.shutdown());
            std::process::exit(1);
        }
        let _ = runner.cx.update(|_, cx| cx.quit());
    })
    .detach();
    probe
}

struct Runner<'a> {
    entity: WeakEntity<Desktop>,
    cx: &'a mut AsyncWindowContext,
    probe: FrameProbe,
    ranking: Vec<(usize, String)>,
    seed: u64,
}

struct ReplayBaseline {
    session: String,
    server_id: Option<String>,
    cursor: i64,
    count: usize,
    events: Vec<Arc<SeqEvent>>,
    replies: BTreeMap<gpui::SharedString, String>,
}

impl ReplayBaseline {
    fn capture(app: &Desktop) -> Self {
        let state = &app.store.active;
        Self {
            session: app.store.current.clone().unwrap_or_default(),
            server_id: app.store.server_id.clone(),
            cursor: state.last_seq,
            count: state.loaded_events,
            events: state.events.iter().cloned().collect(),
            replies: state
                .transcript
                .rows
                .iter()
                .filter(|row| row.kind == crate::conversation::Kind::Assistant)
                .map(|row| (row.id.clone(), row.text.clone()))
                .collect(),
        }
    }

    fn verify(self, app: &Desktop, reference: &[SeqEvent]) -> Result<usize> {
        let state = &app.store.active;
        if !app.is_selected(&self.session) || app.store.server_id != self.server_id {
            return Err("The session or server changed during reconnect".into());
        }
        if state.last_seq < self.cursor {
            return Err(format!(
                "Replay cursor went backwards: {} to {}",
                self.cursor, state.last_seq
            ));
        }
        let mut seen = None;
        let events: Vec<_> = state.events.iter().map(Arc::as_ref).collect();
        for event in &events {
            if seen.is_some_and(|seq| seq >= event.seq) {
                return Err(format!(
                    "Applied replay is out of order or duplicated at sequence {}",
                    event.seq
                ));
            }
            seen = Some(event.seq);
        }
        if (state.last_seq > 0 && seen != Some(state.last_seq)) || state.loaded_events < self.count
        {
            return Err(
                "Replay dropped retained events or left the cursor ahead of the event log".into(),
            );
        }
        let suffix = events.partition_point(|event| event.seq <= self.cursor);
        let added = state.loaded_events - self.count;
        let prefix = &events[..suffix];
        if added != events.len() - suffix
            || self.events.len().saturating_sub(prefix.len()) > added
            || self.events.len() < prefix.len()
            || !self
                .events
                .iter()
                .rev()
                .zip(prefix.iter().rev())
                .all(|(before, after)| std::ptr::eq(before.as_ref(), *after))
        {
            return Err(
                "Replay replaced, lost, or duplicated events at or below the pre-drop cursor"
                    .into(),
            );
        }

        let mut expected_replies = self.replies;
        for event in &events[suffix..] {
            if let ServerEvent::Text { id, delta } = &event.body {
                expected_replies
                    .entry(id.clone().into())
                    .or_default()
                    .push_str(delta);
            }
        }
        let rendered = state
            .transcript
            .rows
            .iter()
            .filter(|row| row.kind == crate::conversation::Kind::Assistant)
            .map(|row| (&row.id, &row.text));
        if rendered.count() != expected_replies.len()
            || state
                .transcript
                .rows
                .iter()
                .filter(|row| row.kind == crate::conversation::Kind::Assistant)
                .any(|row| expected_replies.get(&row.id) != Some(&row.text))
        {
            return Err("Replay lost or duplicated text in the rendered transcript".into());
        }
        Self::verify_sample(self.cursor, reference, &events)?;
        Ok(added)
    }

    fn verify_sample(cursor: i64, reference: &[SeqEvent], applied: &[&SeqEvent]) -> Result {
        let mut previous = i64::MIN;
        for event in reference {
            let start = previous;
            previous = event.seq;
            if event.seq <= cursor
                || matches!(
                    event.body,
                    ServerEvent::Tool {
                        partial: Some(true),
                        ..
                    }
                )
            {
                continue;
            }
            let first = applied.partition_point(|candidate| candidate.seq <= start);
            let end = applied.partition_point(|candidate| candidate.seq <= event.seq);
            let checked = if let Some((id, expected, thought)) = Self::delta(&event.body) {
                let same_stream = |at: usize| {
                    Self::delta(&applied[at].body)
                        .filter(|(other, _, kind)| *other == id && *kind == thought)
                        .map(|(_, text, _)| text)
                };
                let mut text = (first..end).filter_map(same_stream).collect::<String>();
                match (end < applied.len()).then(|| same_stream(end)).flatten() {
                    Some(next) if end == first || applied[end - 1].seq < event.seq => {
                        text.push_str(next);
                        text.starts_with(expected)
                    }
                    _ => text == expected,
                }
            } else {
                end > first
                    && applied[end - 1].seq == event.seq
                    && serde_json::to_value(&applied[end - 1].body).ok()
                        == serde_json::to_value(&event.body).ok()
            };
            if !checked {
                return Err(format!(
                    "Replay disagrees with server history at sequence {}",
                    event.seq
                ));
            }
        }
        Ok(())
    }

    fn delta(event: &ServerEvent) -> Option<(&str, &str, bool)> {
        match event {
            ServerEvent::Text { id, delta } => Some((id, delta, false)),
            ServerEvent::ThinkingDelta { id, delta, .. } => Some((id, delta, true)),
            _ => None,
        }
    }
}

impl Runner<'_> {
    fn access<T>(
        &mut self,
        f: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>) -> T,
    ) -> Result<T> {
        self.cx
            .update(|window, cx| self.entity.update(cx, |app, cx| f(app, window, cx)))
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())
    }

    fn change<T>(
        &mut self,
        f: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>) -> T,
    ) -> Result<T> {
        self.probe.request_frame();
        self.access(|app, window, cx| {
            let value = f(app, window, cx);
            cx.notify();
            value
        })
    }

    fn frame(&self) -> PaintedFrame {
        self.probe.paint.borrow().frame
    }

    async fn pause(&self, duration: Duration) {
        self.cx.background_executor().timer(duration).await;
    }

    fn sample_rss(&self) -> Result<u64> {
        let rss = rss_kib();
        let hwm = proc_value("VmHWM:");
        self.probe.with_run(|run| {
            run.rss_peak_kib = run.rss_peak_kib.max(rss);
            if hwm > run.rss_initial_hwm_kib {
                run.rss_peak_kib = run.rss_peak_kib.max(hwm);
            }
        });
        if rss == 0 {
            return Err("Could not read process RSS".into());
        }
        if hwm.max(rss) > RSS_LIMIT_KIB {
            return Err(format!(
                "Stopped after exceeding 3 GiB RSS ({} KiB peak)",
                hwm.max(rss)
            ));
        }
        Ok(rss)
    }

    async fn until<T>(
        &mut self,
        operation: &str,
        mut condition: impl FnMut(&mut Self) -> Result<Option<T>>,
    ) -> Result<T> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.sample_rss()?;
            if let Some(result) = condition(self)? {
                return Ok(result);
            }
            if Instant::now() >= deadline {
                return Err(format!("Timed out waiting for {operation}"));
            }
            self.pause(Duration::from_millis(2)).await;
        }
    }

    async fn next_paint(&mut self, after: u64) -> Result<PaintedFrame> {
        self.until("GPUI paint", |runner| {
            let frame = runner.frame();
            Ok((frame.serial > after).then_some(frame))
        })
        .await
    }

    fn completed(&self, started: Instant) {
        self.completed_at(started, Instant::now());
    }

    fn completed_at(&self, started: Instant, time: Instant) {
        self.probe.with_run(|run| {
            run.steps.push(ms(time.saturating_duration_since(started)));
            run.iterations += 1;
        });
    }

    fn phase(&self, phase: &'static str, started: Instant, time: Instant) {
        self.probe.with_run(|run| {
            run.phases
                .entry(phase)
                .or_default()
                .push(ms(time.saturating_duration_since(started)));
        });
    }

    async fn step(
        &mut self,
        change: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>),
    ) -> Result<PaintedFrame> {
        let after = self.frame().serial;
        let started = Instant::now();
        self.change(change)?;
        let frame = self.next_paint(after).await?;
        self.completed_at(started, frame.at.unwrap_or_else(Instant::now));
        Ok(frame)
    }

    async fn open(&mut self, id: String) -> Result<PaintedFrame> {
        let snapshot = self.change(|app, window, cx| {
            let epoch = app.snapshot_number;
            app.select(id, window, cx);
            epoch
        })?;
        self.until("the selected session's last row", |runner| {
            let frame = runner.frame();
            if runner.access(|app, _, _| !app.store.connected())? {
                return Err("Disconnected while opening a session".into());
            }
            Ok((frame.snapshot > snapshot && frame.last_row_visible).then_some(frame))
        })
        .await
    }

    async fn load_history(&mut self, count_steps: bool) -> Result {
        while let Some(before) = self.access(|app, _, _| app.store.active.older)? {
            let started = Instant::now();
            let serial = self.frame().serial;
            self.change(|app, _, _| app.load_history())?;
            self.until("an older history page", |runner| {
                runner.access(|app, _, _| {
                    if !app.store.active.history_loading && app.store.active.older == Some(before) {
                        Err("History cursor did not advance".into())
                    } else {
                        Ok((app.store.active.older != Some(before)).then_some(()))
                    }
                })?
            })
            .await?;
            if count_steps {
                let frame = self.next_paint(serial).await?;
                self.completed_at(started, frame.at.unwrap_or_else(Instant::now));
            }
        }
        Ok(())
    }

    async fn rank_sessions(&mut self) -> Result {
        if !self.ranking.is_empty() {
            return Ok(());
        }
        let ids = self
            .until("the session roster", |runner| {
                runner.access(|app, _, _| {
                    (!app.store.roster.is_empty() && app.store.connected()).then(|| {
                        app.store
                            .roster
                            .iter()
                            .map(|session| session.id.clone())
                            .collect::<Vec<_>>()
                    })
                })
            })
            .await?;
        let mut ranked = Vec::with_capacity(ids.len());
        for id in ids {
            if !self.access(|app, _, _| app.is_selected(&id))? {
                self.open(id.clone()).await?;
            }
            self.load_history(false).await?;
            let events = self.access(|app, _, _| app.store.active.loaded_events)?;
            ranked.push((events, id));
        }
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        self.ranking = ranked.into_iter().take(10).collect();
        Ok(())
    }

    async fn scenario(&mut self, name: &str, n: Option<usize>) -> Result {
        if matches!(
            name,
            "switch" | "soak" | "scroll" | "resize" | "theme" | "reconnect"
        ) {
            self.rank_sessions().await?;
        }
        self.probe.with_run(|run| {
            run.frames.clear();
            run.blank_rows = 0;
            run.blank_frames = 0;
        });
        match name {
            "switch" => self.switch(n.unwrap_or(200), false).await,
            "soak" => self.switch(n.unwrap_or(1000), true).await,
            // 90 px steps; the largest live session needed about 3,100 down steps on 2026-11-27.
            "scroll" => self.scroll(n.unwrap_or(4000)).await,
            "stream" => self.stream(n.unwrap_or(2000)).await,
            "giant" => self.giant(n.unwrap_or(1)).await,
            "resize" => self.resize(n.unwrap_or(100)).await,
            "theme" => self.themes(n.unwrap_or(100)).await,
            "composer" => self.composer(n.unwrap_or(2000)).await,
            "reconnect" => self.reconnections(n.unwrap_or(50)).await,
            _ => unreachable!(),
        }
    }

    async fn switch(&mut self, count: usize, soak: bool) -> Result {
        if self.ranking.len() < 2 {
            return Err("Switching requires at least two open sessions".into());
        }
        let ids: Vec<_> = self.ranking.iter().map(|(_, id)| id.clone()).collect();
        let mut rng = StdRng::seed_from_u64(self.seed);
        let mut previous = self.access(|app, _, _| app.store.current.clone())?;
        for index in 0..count {
            let round_robin = index < count.div_ceil(2);
            let mut target = if round_robin {
                index % ids.len()
            } else {
                rng.random_range(0..ids.len())
            };
            if previous.as_deref() == Some(&ids[target]) {
                target = (target + 1) % ids.len();
            }
            let id = ids[target].clone();
            let started = Instant::now();
            let frame = self.open(id.clone()).await?;
            let time = frame.at.unwrap_or_else(Instant::now);
            self.completed_at(started, time);
            self.phase(
                if round_robin { "round_robin" } else { "random" },
                started,
                time,
            );
            previous = Some(id);
            if soak && (index + 1) % 100 == 0 {
                let rss = self.sample_rss()?;
                self.probe.with_run(|run| {
                    let previous = run
                        .rss_checkpoints
                        .last()
                        .map_or(run.rss_start_kib, |sample| sample.rss_kib);
                    run.rss_checkpoints.push(RssCheckpoint {
                        switches: index + 1,
                        rss_kib: rss,
                        growth_from_start_kib: rss as i64 - run.rss_start_kib as i64,
                        growth_since_last_checkpoint_kib: rss as i64 - previous as i64,
                    });
                });
            }
        }
        Ok(())
    }

    async fn largest(&mut self) -> Result {
        let id = self
            .ranking
            .first()
            .ok_or("No sessions were ranked")?
            .1
            .clone();
        if !self.access(|app, _, _| app.is_selected(&id))? {
            self.open(id).await?;
        }
        Ok(())
    }

    async fn scroll(&mut self, budget: usize) -> Result {
        self.largest().await?;
        self.load_history(true).await?;
        self.step(|app, _, _| app.list.scroll_to(ListOffset::default()))
            .await?;
        for down in [true, false] {
            let mut reached = false;
            for _ in 0..budget {
                let frame = self
                    .step(|app, _, _| app.scroll_by(px(if down { 90. } else { -90. })))
                    .await?;
                if (down && frame.at_end) || (!down && frame.at_start) {
                    reached = true;
                    break;
                }
            }
            if !reached {
                self.probe.with_run(|run| {
                    run.errors.push(format!(
                        "The small-step sweep did not reach the {}",
                        if down { "bottom" } else { "top" }
                    ))
                });
            }
        }
        self.step(|app, _, _| app.page(true)).await?;
        self.step(|app, _, _| app.page(false)).await?;
        self.step(|app, _, _| app.jump_to_latest()).await?;
        self.step(|app, _, _| app.list.scroll_to(ListOffset::default()))
            .await?;
        Ok(())
    }

    fn synthetic(app: &mut Desktop, messages: usize, giant: bool) {
        app.store.active = SessionState::default();
        app.list.reset(0);
        app.store.current = Some("local-stress".into());
        app.first_paint = None;
        app.opening = None;
        app.store.notice = None;
        for index in 0..messages {
            if giant && index % 2 == 0 {
                app.store.active.transcript.apply(&ServerEvent::Tool {
                    id: format!("tool-{index}"),
                    name: "Read".into(),
                    summary: "Read synthetic notes".into(),
                    verb: "read".into(),
                    desc: None,
                    detail: None,
                    partial: None,
                    fold: None,
                    replaces: None,
                    parent: None,
                });
            }
            let text = format!("Message {index}. **Synthetic** text for the desktop benchmark.");
            let id = format!("message-{index}");
            let event = if index % 2 == 0 {
                ServerEvent::user(id, text)
            } else {
                ServerEvent::Text { id, delta: text }
            };
            app.store.active.transcript.apply(&event);
        }
        if giant {
            let mut text = "# A long Markdown message\n\n".to_string();
            let paragraph = "**Bold** and `code` in a wrapped Markdown paragraph. The quick brown fox jumps over the lazy dog.\n\n";
            while text.len() + paragraph.len() <= 100_000 {
                text.push_str(paragraph);
            }
            text.push_str(&paragraph[..100_000 - text.len()]);
            app.store.active.transcript.apply(&ServerEvent::Text {
                id: "giant-message".into(),
                delta: text,
            });
        }
        app.store
            .active
            .transcript
            .set_snapshot_status(Status::Idle);
        app.resize_rows(0, []);
        app.jump_to_latest();
    }

    async fn stream(&mut self, count: usize) -> Result {
        let mut chunks = vec!["## Streamed reply\n\n".to_string()];
        chunks.extend((0..60).map(|i| format!("Paragraph {i} has **formatted** prose.\n\n")));
        chunks.push("```rust\n".into());
        chunks.extend((0..300).map(|i| format!("let item_{i} = {i};\n")));
        chunks.push("```\n\n| Name | Value |\n| --- | ---: |\n".into());
        chunks.extend((0..20).map(|i| format!("| Item | {i} |\n")));
        chunks.push("\n\n".into());
        for pinned in [true, false] {
            let serial = self.frame().serial;
            self.change(|app, _, _| {
                Self::synthetic(app, 100, false);
                if !pinned {
                    app.list.scroll_to(ListOffset {
                        item_ix: 50,
                        offset_in_item: px(0.),
                    });
                }
            })?;
            let anchor = self.next_paint(serial).await?.top;
            let mut sampled_frame = 0;
            let mut deadline = Instant::now();
            for index in 0..count {
                let started = Instant::now();
                let delta = if index < chunks.len() {
                    chunks[index].clone()
                } else {
                    " text".into()
                };
                self.change(|app, _, _| {
                    let old_count = app.store.active.transcript.rows.len();
                    let changed = app.apply_event(SeqEvent {
                        seq: (index + 1) as i64,
                        session_id: "local-stress".into(),
                        at: None,
                        body: ServerEvent::Text {
                            id: "synthetic-stream".into(),
                            delta,
                        },
                    });
                    app.resize_rows(old_count, changed);
                })?;
                self.completed(started);
                self.phase(
                    if pinned { "pinned" } else { "scrolled_up" },
                    started,
                    Instant::now(),
                );
                self.sample_rss()?;
                deadline += Duration::from_millis(5);
                if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
                    self.pause(wait).await;
                } else {
                    self.pause(Duration::from_millis(1)).await;
                }
                let frame = self.frame();
                if frame.serial != sampled_frame {
                    sampled_frame = frame.serial;
                    if (pinned && (!frame.follows || !frame.at_end))
                        || (!pinned && frame.top != anchor)
                    {
                        self.probe.with_run(|run| run.anchor_errors += 1);
                    }
                }
            }
            let serial = self.frame().serial;
            self.change(|app, _, _| {
                app.store.active.transcript.apply(&ServerEvent::TurnEnd {
                    ok: true,
                    subtype: "success".into(),
                });
            })?;
            self.next_paint(serial).await?;
        }
        self.probe.with_run(|run| {
            if run.anchor_errors > 0 {
                run.errors.push(format!(
                    "{} painted frames changed the expected stream anchor",
                    run.anchor_errors
                ));
            }
        });
        Ok(())
    }

    async fn giant(&mut self, count: usize) -> Result {
        for _ in 0..count {
            let started = Instant::now();
            let frame = self
                .step(|app, _, _| Self::synthetic(app, 1999, true))
                .await?;
            self.phase("open", started, frame.at.unwrap_or_else(Instant::now));
            let started = Instant::now();
            let frame = self.step(|app, _, _| app.page(false)).await?;
            self.phase("scroll", started, frame.at.unwrap_or_else(Instant::now));
            let started = Instant::now();
            let frame = self
                .step(|app, _, _| app.list.scroll_to(ListOffset::default()))
                .await?;
            self.phase("scroll", started, frame.at.unwrap_or_else(Instant::now));
            let started = Instant::now();
            let frame = self.step(|app, _, _| app.jump_to_latest()).await?;
            self.phase("scroll", started, frame.at.unwrap_or_else(Instant::now));
        }
        Ok(())
    }

    async fn resize(&mut self, count: usize) -> Result {
        self.largest().await?;
        self.load_history(false).await?;
        for index in 0..count {
            let width = px(if index % 2 == 0 { 900. } else { 1920. });
            let started = Instant::now();
            let after = self.frame().serial;
            self.change(|_, window, _| window.resize(size(width, window.viewport_size().height)))?;
            let frame = self
                .until("the resized frame", |runner| {
                    let frame = runner.frame();
                    Ok((frame.serial > after && frame.width == width).then_some(frame))
                })
                .await?;
            self.completed_at(started, frame.at.unwrap_or_else(Instant::now));
        }
        Ok(())
    }

    async fn themes(&mut self, count: usize) -> Result {
        self.largest().await?;
        for _ in 0..count {
            self.step(|app, window, cx| app.toggle_theme(window, cx))
                .await?;
        }
        Ok(())
    }

    async fn composer(&mut self, count: usize) -> Result {
        let serial = self.frame().serial;
        self.change(|app, window, cx| {
            Self::synthetic(app, 0, false);
            app.stress_composer = true;
            app.composer.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.focus(window, cx);
            });
        })?;
        self.next_paint(serial).await?;
        let mut paste = "Synthetic text on its own line for the composer benchmark.\n".repeat(4000);
        paste.truncate(200_000);
        let serial = self.frame().serial;
        let started = Instant::now();
        self.change(|app, window, cx| {
            app.composer
                .update(cx, |state, cx| state.replace(paste, window, cx));
        })?;
        let frame = self.next_paint(serial).await?;
        self.phase("paste", started, frame.at.unwrap_or_else(Instant::now));
        let key = Keystroke::parse("a").map_err(|err| err.to_string())?;
        for _ in 0..count {
            let serial = self.frame().serial;
            let started = Instant::now();
            self.probe.request_frame();
            let delivered = self
                .cx
                .update(|window, cx| window.dispatch_keystroke(key.clone(), cx))
                .map_err(|err| err.to_string())?;
            if !delivered {
                return Err("The composer did not receive a keystroke".into());
            }
            let frame = self.next_paint(serial).await?;
            self.completed_at(started, frame.at.unwrap_or_else(Instant::now));
        }
        let len = self.access(|app, _, cx| app.composer.read(cx).value().len())?;
        if len != 200_000 + count {
            return Err(format!(
                "Composer expected {} bytes, got {len}",
                200_000 + count
            ));
        }
        let select = Keystroke::parse("ctrl-a").map_err(|err| err.to_string())?;
        let delete = Keystroke::parse("backspace").map_err(|err| err.to_string())?;
        let serial = self.frame().serial;
        let started = Instant::now();
        self.probe.request_frame();
        self.cx
            .update(|window, cx| {
                window.dispatch_keystroke(select, cx);
                window.dispatch_keystroke(delete, cx);
            })
            .map_err(|err| err.to_string())?;
        let frame = self.next_paint(serial).await?;
        self.phase(
            "select_all_and_delete",
            started,
            frame.at.unwrap_or_else(Instant::now),
        );
        let empty = self.change(|app, _, cx| {
            app.stress_composer = false;
            app.composer.read(cx).value().is_empty()
        })?;
        if !empty {
            return Err("Select all and delete left text in the composer".into());
        }
        Ok(())
    }

    async fn reconnections(&mut self, count: usize) -> Result {
        self.largest().await?;
        let (sample_out, sample_in) =
            self.access(|app, _, _| crate::server::start(app.runtime.clone()))?;
        for _ in 0..count {
            let started = Instant::now();
            let (epoch, baseline) = self.change(|app, _, _| {
                let baseline = ReplayBaseline::capture(app);
                app.outbound.close();
                (app.snapshot_number, baseline)
            })?;
            self.until("socket closure", |runner| {
                runner.access(|app, _, _| (!app.store.connected()).then_some(()))
            })
            .await?;
            // An independent read catches missing suffix events even when the local cursor advances.
            sample_out
                .try_send(ClientMessage::HistoryLoad {
                    session_id: baseline.session.clone(),
                    before: LATEST_HISTORY,
                    id: None,
                    until: Some(baseline.cursor as f64),
                })
                .map_err(|_| "The replay reference socket closed")?;
            self.change(|app, window, cx| app.reconnect(window, cx))?;
            let sample = self
                .until("an independent replay reference", |_| {
                    while let Ok(message) = sample_in.try_recv() {
                        if let crate::server::Incoming::Message(message) = message
                            && let ServerMessage::History {
                                session_id,
                                before,
                                events,
                                error,
                                ..
                            } = *message
                            && session_id == baseline.session
                            && before == LATEST_HISTORY
                        {
                            return error.map_or(Ok(Some(events)), Err);
                        }
                    }
                    if sample_in.is_closed() {
                        return Err("The replay reference socket closed".into());
                    }
                    Ok(None)
                })
                .await?;
            let target = sample
                .iter()
                .rev()
                .find(|event| {
                    !matches!(
                        event.body,
                        ServerEvent::Tool {
                            partial: Some(true),
                            ..
                        }
                    )
                })
                .map_or(baseline.cursor, |event| event.seq.max(baseline.cursor));
            let frame = self
                .until("the server history cursor after reconnect", |runner| {
                    let frame = runner.frame();
                    let reached = runner.access(|app, _, _| app.store.active.last_seq >= target)?;
                    Ok(
                        (reached && frame.snapshot > epoch && frame.last_row_visible)
                            .then_some(frame),
                    )
                })
                .await?;
            let added = self.access(|app, _, _| baseline.verify(app, &sample))??;
            let painted = frame.at.unwrap_or_else(Instant::now);
            if added > 0 {
                self.phase("reconnect_with_new_events", started, painted);
            }
            self.completed_at(started, painted);
        }
        Ok(())
    }
}
