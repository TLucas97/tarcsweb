//! Keep `BlockMotion` with the transcript and one `Entrance` per mounted occurrence.
//! Start when measured bounds are visible, then sample the same cues for entrance and Replay.

use std::{
    collections::{HashSet, VecDeque},
    time::Instant,
};

use gpui::{
    App, Bounds, ElementId, InteractiveElement as _, ParentElement, Pixels, Role, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::dock::led::{Led, LedPattern};

use super::{OUT, Palette, bezier};

const SEEN_LIMIT: usize = 500;
const DRAW: [f32; 4] = [0.65, 0., 0.35, 1.];

#[derive(Default)]
pub(crate) struct BlockMotion {
    seen: HashSet<ElementId>,
    order: VecDeque<ElementId>,
}

impl BlockMotion {
    pub(crate) fn begin(
        &mut self,
        occurrence: ElementId,
        entrance: &mut Entrance,
        visible: bool,
        historical: bool,
    ) {
        if !visible || entrance.seen {
            return;
        }
        entrance.seen = true;
        if self.mark_seen(occurrence) && !historical {
            entrance.started = Some(Instant::now());
        }
    }

    pub(crate) fn restart(&mut self, occurrence: ElementId, entrance: &mut Entrance) {
        self.mark_seen(occurrence);
        entrance.seen = true;
        entrance.replay = true;
        entrance.started = Some(Instant::now());
    }

    fn mark_seen(&mut self, occurrence: ElementId) -> bool {
        let inserted = self.seen.insert(occurrence.clone());
        if inserted {
            self.order.push_back(occurrence);
            if self.order.len() > SEEN_LIMIT
                && let Some(oldest) = self.order.pop_front()
            {
                self.seen.remove(&oldest);
            }
        }
        inserted
    }
}

pub(crate) fn visible(bounds: Bounds<Pixels>, viewport: Bounds<Pixels>) -> bool {
    let shown = bounds.intersect(&viewport).size;
    let area = f32::from(bounds.size.width) * f32::from(bounds.size.height);
    shown.width > px(0.)
        && shown.height > px(0.)
        && (shown.height >= px(160.)
            || f32::from(shown.width) * f32::from(shown.height) >= area * 0.35)
}

#[derive(Default)]
pub(crate) struct Entrance {
    seen: bool,
    started: Option<Instant>,
    replay: bool,
}

impl Entrance {
    /// Pass visibility each frame so detached or offscreen cards stop scheduling redraws.
    pub(crate) fn sample(
        &mut self,
        end_ms: f32,
        visible: bool,
        lite: bool,
        streaming: bool,
        window: &Window,
        cx: &App,
    ) -> Sample {
        let Some(started) = self.started else {
            return Sample::settled();
        };
        let elapsed = started.elapsed().as_secs_f32() * 1000.;
        let end_ms = if self.replay {
            end_ms.max(REPLAY_ICON_MS)
        } else {
            end_ms
        };
        if elapsed >= end_ms || lite || cx.reduce_motion() || !visible || !window.is_visible() {
            self.started = None;
            return Sample::settled();
        }
        window.request_animation_frame();
        Sample {
            elapsed,
            replay: self.replay,
            streaming,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    elapsed: f32,
    replay: bool,
    streaming: bool,
}

impl Sample {
    fn settled() -> Self {
        Self {
            elapsed: f32::INFINITY,
            replay: false,
            streaming: false,
        }
    }

    pub(crate) fn progress(self, cue: Cue) -> f32 {
        if self.streaming && cue.main_thread {
            return 1.;
        }
        let at = ((self.elapsed - cue.delay_ms) / cue.duration_ms.max(1.)).clamp(0., 1.);
        match cue.curve {
            Curve::Out => bezier(OUT, at),
            Curve::Draw => bezier(DRAW, at),
            Curve::Linear => at,
        }
    }

    pub(crate) fn replay_degrees(self) -> f32 {
        if self.replay {
            -360. * self.progress(Cue::new(0., REPLAY_ICON_MS))
        } else {
            0.
        }
    }
}

const REPLAY_ICON_MS: f32 = 420.;

#[derive(Clone, Copy)]
enum Curve {
    Out,
    Draw,
    Linear,
}

#[derive(Clone, Copy)]
pub(crate) struct Cue {
    delay_ms: f32,
    duration_ms: f32,
    curve: Curve,
    main_thread: bool,
}

impl Cue {
    pub(crate) const fn new(delay_ms: f32, duration_ms: f32) -> Self {
        Self {
            delay_ms,
            duration_ms,
            curve: Curve::Out,
            main_thread: false,
        }
    }

    pub(crate) const fn linear(mut self) -> Self {
        self.curve = Curve::Linear;
        self
    }

    pub(crate) const fn draw(mut self) -> Self {
        self.curve = Curve::Draw;
        self.main_thread = true;
        self
    }

    pub(crate) const fn main_thread(mut self) -> Self {
        self.main_thread = true;
        self
    }

    pub(crate) const fn end_ms(self) -> f32 {
        self.delay_ms + self.duration_ms
    }
}

/// Durations in milliseconds for the core cues in the web renderers.
pub(crate) mod duration {
    pub(crate) const CHART_BAR: f32 = 520.;
    pub(crate) const CHART_AXIS: f32 = 260.;
    pub(crate) const CHART_LINE: f32 = 560.;
    pub(crate) const STATS_TILE: f32 = 340.;
    pub(crate) const STATS_COUNT: f32 = 720.;
    pub(crate) const STATS_LINE: f32 = 520.;
    pub(crate) const STATS_STAGGER: f32 = 60.;
    pub(crate) const COMPARE_RISE: f32 = 320.;
    pub(crate) const TIMELINE_DOT: f32 = 260.;
    pub(crate) const TIMELINE_TEXT: f32 = 300.;
    pub(crate) const STEPS_BADGE: f32 = 260.;
    pub(crate) const STEPS_CHECK: f32 = 240.;
    pub(crate) const STEPS_CAPTION: f32 = 300.;
    pub(crate) const CHECKLIST_TALLY: f32 = 240.;
    pub(crate) const CHECKLIST_ITEM: f32 = 300.;
    pub(crate) const CHECKLIST_CHECK: f32 = 220.;
    pub(crate) const CALLOUT_ICON: f32 = 280.;
    pub(crate) const CALLOUT_TEXT: f32 = 320.;
    pub(crate) const KV_ROW: f32 = 300.;
    pub(crate) const KV_VALUE: f32 = 260.;
    pub(crate) const DONUT_SWEEP: f32 = 720.;
    pub(crate) const DONUT_LEGEND: f32 = 300.;
    pub(crate) const PROGRESS_ROW: f32 = 300.;
    pub(crate) const PROGRESS_FILL: f32 = 620.;
    pub(crate) const PROGRESS_GAUGE: f32 = 700.;
    pub(crate) const PROGRESS_TARGET: f32 = 240.;
    pub(crate) const HEATMAP_AXIS: f32 = 220.;
    pub(crate) const HEATMAP_CELL: f32 = 320.;
    pub(crate) const HEATMAP_VALUE: f32 = 240.;
    pub(crate) const HEATMAP_KEY: f32 = 300.;
    pub(crate) const PROSCONS_RISE: f32 = 320.;
    pub(crate) const MATRIX_HEADER: f32 = 300.;
    pub(crate) const MATRIX_METER: f32 = 440.;
    pub(crate) const MATRIX_MARK: f32 = 260.;
    pub(crate) const MATRIX_COUNT: f32 = 420.;
    pub(crate) const DIAGRAM_NODE: f32 = 300.;
    pub(crate) const DIAGRAM_EDGE: f32 = 380.;
    pub(crate) const DIAGRAM_ARROW: f32 = 140.;
    pub(crate) const DIAGRAM_LABEL: f32 = 220.;
    pub(crate) const FILES_ROW: f32 = 300.;
    pub(crate) const FILES_COUNT: f32 = 240.;
    pub(crate) const FILES_TOTAL: f32 = 260.;
    pub(crate) const BEFORE_AFTER_CAPTION: f32 = 240.;
    pub(crate) const BEFORE_AFTER_LINE: f32 = 300.;
    pub(crate) const BEFORE_AFTER_CHANGE: f32 = 220.;
    pub(crate) const BEFORE_AFTER_OFFSET: f32 = 300.;
    pub(crate) const TREE_ROW: f32 = 280.;
    pub(crate) const TREE_GUIDE_MAX: f32 = 620.;
}

/// Use a stable LED key for the stream so successive occurrences reuse the same indicator.
pub(crate) fn pending(
    key: SharedString,
    kind: &str,
    p: Palette,
    visible: bool,
    lite: bool,
    cx: &App,
) -> impl gpui::IntoElement {
    let label = match kind {
        "chart" => "Building chart…",
        "stats" => "Building stats…",
        "compare" => "Building comparison…",
        "timeline" => "Building timeline…",
        "steps" => "Building steps…",
        "checklist" => "Building checklist…",
        "callout" => "Building note…",
        "kv" => "Building facts…",
        "donut" => "Building donut…",
        "progress" => "Building progress…",
        "heatmap" => "Building heatmap…",
        "proscons" => "Weighing pros and cons…",
        "matrix" => "Scoring options…",
        "diagram" => "Drawing diagram…",
        "files" => "Listing files…",
        "beforeafter" => "Building before and after…",
        "tree" => "Building tree…",
        _ => "Building visual…",
    };
    div()
        .id("pending-visual")
        .role(Role::Status)
        .w(px(420.))
        .max_w_full()
        .min_h(px(96.))
        .border_1()
        .border_color(p.line)
        .rounded(px(10.))
        .bg(p.surface)
        .text_size(px(14.))
        .text_color(p.muted)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(9.))
        .px(px(20.))
        .py(px(16.))
        .child(
            Led::new(
                key,
                LedPattern::Calm,
                p.accent,
                p.faint.opacity(0.4),
                visible && !lite && !cx.reduce_motion(),
            )
            .in_slot(8.),
        )
        .child(crate::i18n::tr(label))
}
