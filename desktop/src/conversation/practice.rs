use crate::i18n::{tr, trf};
// Practice mode's Focus view (notes/tutor/practice-mode-decision.md; web: Practice.tsx): it takes over the
// conversation column while a block runs. The server grades and owns the queue; this view renders its snapshot.
use crate::{
    live_frame,
    protocol::{
        ClientMessage, PracticeDash, PracticeItemView, PracticeMark, PracticePhase, PracticeView,
        PracticeViewStepStage, ServerMessage,
    },
    shell::{Desktop, Interrupt},
    theme::{OUT, Palette, TextScale, TypeRole, bezier},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Task, Window,
    accesskit::Live, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{Input, InputState},
};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

// The miss hint, reason field and figure cue land this long after the pick, every time (web HINT_DELAY).
const CUE_DELAY_MS: f32 = 340.;
const WAIT_LONG: Duration = Duration::from_secs(60);
const SETTLED: Duration = Duration::from_secs(2);
// Web .pr-top/.pr-in: width min(100%, 760px).
const COLUMN: f32 = 760.;
// The wait box's ratio before any figure arrived (web BOX, the render_ui default canvas).
const BOX: (f32, f32) = (960., 380.);

#[derive(Default)]
pub(crate) struct PracticeUi {
    // Blocks the learner left with Back to chat; the practice row's Back to practice clears it.
    left: HashSet<String>,
    // An offer chip opened Focus before the server's first snapshot.
    pending: Option<PendingStart>,
    shown: Option<(String, Instant)>,
    miss: Option<(String, Instant)>,
    hint: Option<(String, usize, Instant)>,
    right: Option<(String, Instant)>,
    closing: Option<(String, Instant)>,
    wait: Option<(String, Instant)>,
    ratio: Option<(f32, f32)>,
    reason: Option<(String, Entity<InputState>)>,
    reported: HashSet<String>,
    // The reduced-motion step control's current boundary, per item.
    step: Option<(String, usize)>,
    next_focus: Option<FocusHandle>,
    hint_focus: Option<FocusHandle>,
    cue: Option<Task<()>>,
    tick: Option<Task<()>>,
    // The view's window top from the last frame, to clear the floating Work pill.
    top: std::rc::Rc<Cell<Option<Pixels>>>,
}

struct PendingStart {
    session: String,
    title: String,
    questions: usize,
    at: Instant,
}

enum Screen<'a> {
    Block(&'a PracticeView, Option<Arc<str>>),
    Pending(&'a PendingStart),
}

fn stage(step: &PracticeViewStepStage) -> Option<usize> {
    match step {
        PracticeViewStepStage::Case1(_) => Some(0),
        PracticeViewStepStage::Case2(_) => Some(1),
        PracticeViewStepStage::Case3(_) => Some(2),
        PracticeViewStepStage::Unknown(_) => None,
    }
}

// Web sizes like max(18px, calc(18px * var(--ts))): the reading scale, never below the base.
fn sized(base: f32, scale: TextScale) -> Pixels {
    px(base * (scale.multiplier() / TextScale::Medium.multiplier()).max(1.))
}

fn token(p: Palette, name: &str, fallback: Hsla) -> Hsla {
    p.appearance.color(name).unwrap_or(fallback)
}

// Opacity and a 6 px rise for an entrance `delay` ms after `since`; reduced motion is a 150 ms fade.
fn enter(since: Option<Instant>, delay: f32, ms: f32, reduced: bool, busy: &Cell<bool>) -> (f32, Pixels) {
    let Some(since) = since else { return (1., px(0.)) };
    let (delay, ms) = if reduced { (0., 150.) } else { (delay, ms) };
    let elapsed = since.elapsed().as_secs_f32() * 1000. - delay;
    if elapsed < ms {
        busy.set(true);
    }
    let t = bezier(OUT, (elapsed / ms).clamp(0., 1.));
    (t, if reduced { px(0.) } else { px(6. * (1. - t)) })
}

fn rise(el: impl IntoElement, (opacity, shift): (f32, Pixels)) -> gpui::Div {
    div().relative().top(shift).opacity(opacity).child(el)
}

fn review_date(iso: &str) -> String {
    let mut parts = iso.get(..10).unwrap_or(iso).split('-').map(str::parse::<usize>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(_)), Some(Ok(month)), Some(Ok(day))) => super::local_time::month_day_label(month, day)
            .unwrap_or_else(|| iso.to_owned()),
        _ => iso.to_owned(),
    }
}

// Web store.ts PRACTICE_MARKS.
pub(crate) fn mark_label(mark: &PracticeMark) -> (&'static str, &'static str) {
    match mark {
        PracticeMark::Understood => ("✓", tr("Understood")),
        PracticeMark::Again => ("↻", tr("Needs another pass")),
        PracticeMark::NotYet => ("○", tr("Not yet")),
        PracticeMark::Skipped | PracticeMark::Unknown(_) => ("", tr("Skipped")),
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0., |elapsed| elapsed.as_millis() as f64)
}

// Web .pr-pri and .pr-sec. A custom variant tints its colour toward transparent, so solid fills set bg directly.
pub(crate) fn primary(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, p: Palette, cx: &App) -> Button {
    Button::new(id)
        .cursor_pointer()
        .custom(ButtonCustomVariant::new(cx).color(p.fill).foreground(p.on_fill).hover(token(p, "--fill-hover", p.fill)).active(p.fill))
        .bg(p.fill)
        .label(label)
        .h(px(40.))
        .px(px(18.))
        .rounded(px(10.))
}

pub(crate) fn secondary(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, p: Palette, cx: &App) -> Button {
    Button::new(id)
        .cursor_pointer()
        .custom(ButtonCustomVariant::new(cx).color(p.surface).foreground(p.ink).hover(p.soft).active(p.soft))
        .bg(p.surface)
        .label(label)
        .h(px(40.))
        .px(px(18.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.line2)
}

// Web .pr-link: Hint, Skip, Report question and the wait screen's way back.
fn link_button(id: &'static str, label: &'static str, p: Palette, scale: TextScale, cx: &App) -> Button {
    let label = tr(label);
    Button::new(id)
        .cursor_pointer()
        .custom(ButtonCustomVariant::new(cx).foreground(p.muted).hover(p.bg).active(p.bg))
        .small()
        .h(px(40.))
        .px(px(2.))
        .child(div().text_size(scale.size(TypeRole::Ui)).underline().child(SharedString::from(label)))
        .accessibility_label(label)
}

impl Desktop {
    fn figure_spec(&self, view: &PracticeView, item: &PracticeItemView, html: Arc<str>) -> live_frame::PageSpec {
        live_frame::PageSpec {
            key: format!("practice:{}:{}", view.block_id, item.id).into(),
            html,
            title: item.figure.alt.clone(),
            width: (item.figure.width as f32).max(1.),
            height: (item.figure.height as f32).max(1.),
            interactive: false,
            theme: Some(self.palette.appearance),
            still: None,
            bridge: false,
            composed: false,
            origin: self.web_url(),
        }
    }

    // Sends {practice: 1, op} messages to the item's figure once its page is live; a loading page gets retries.
    fn post_figure(&self, session: &str, ops: Vec<Value>, cx: &mut Context<Self>) {
        let Some(practice) = self.store.practice.get(session) else { return };
        let (Some(item), Some(html)) = (practice.view.item.as_ref(), practice.figure.clone()) else { return };
        let page = live_frame::page_for(self.figure_spec(&practice.view, item, html), cx);
        let cue = item.cue.clone();
        cx.spawn(async move |_, cx| {
            for _ in 0..40 {
                if page.read_with(cx, |page, _| page.live()) {
                    page.read_with(cx, |page, _| {
                        for mut op in ops {
                            op["practice"] = json!(1);
                            if op["op"] == "cue" {
                                op["cue"] = json!(cue);
                            }
                            page.post(op);
                        }
                    });
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(150)).await;
            }
        })
        .detach();
    }

    // The snapshot is applied after this observer, so a post waits for the next frame's state.
    fn post_figure_after(&self, session: &str, ops: Vec<Value>, window: &mut Window, cx: &mut Context<Self>) {
        let session = session.to_owned();
        let weak = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            let _ = weak.update(cx, |app, cx| app.post_figure(&session, ops, cx));
        });
    }

    // Compares the incoming snapshot with the held one, so cue, play and focus follow real transitions only.
    pub(crate) fn observe_practice(&mut self, message: &ServerMessage, window: &mut Window, cx: &mut Context<Self>) {
        let ServerMessage::Practice { session_id, view } = message else { return };
        let selected = self.is_selected(session_id);
        let was_pending = self.practice.pending.as_ref().is_some_and(|pending| &pending.session == session_id);
        if was_pending {
            self.practice.pending = None;
        }
        let Some(view) = view else {
            if let Some(old) = self.store.practice.get(session_id) {
                self.practice.left.remove(&old.view.block_id);
            }
            return;
        };
        let old = self.store.practice.get(session_id).map(|practice| &practice.view);
        let hydrate = old.is_none() && !was_pending;
        // A chip's pending-… block takes the practice_open id once bound; leaving it for chat carries over.
        if let Some(old) = old
            && old.block_id != view.block_id
            && self.practice.left.remove(&old.block_id)
        {
            self.practice.left.insert(view.block_id.clone());
        }
        let opened = old.is_none_or(|old| old.phase == PracticePhase::Closed) && view.phase != PracticePhase::Closed;
        let now = Instant::now();
        let at = if hydrate { now.checked_sub(SETTLED).unwrap_or(now) } else { now };
        if let Some(item) = &view.item {
            self.practice.ratio = Some((item.figure.width as f32, item.figure.height as f32));
            let old_item = old.and_then(|old| old.item.as_ref()).filter(|old| old.id == item.id);
            let right = item.picked.as_ref().is_some_and(|picked| picked.right);
            if self.practice.shown.as_ref().is_none_or(|(id, _)| id != &item.id) {
                self.practice.shown = Some((item.id.clone(), at));
                self.practice.step = right.then(|| (item.id.clone(), 1));
                // A mounted state is drawn as it is (web Item mount): the cue its hints imply, the end of a right answer.
                if selected && old_item.is_none() {
                    let mut ops = Vec::new();
                    if !item.hints.is_empty() {
                        ops.push(json!({ "op": "cue" }));
                    }
                    if right {
                        ops.push(json!({ "op": "step", "k": 99 }));
                    }
                    if !ops.is_empty() {
                        self.post_figure_after(session_id, ops, window, cx);
                    }
                }
            }
            let missed = item.picked.as_ref().is_some_and(|picked| !picked.right);
            if missed && old_item.is_some_and(|old| old.picked.is_none() || old.missed.len() < item.missed.len()) {
                self.practice.miss = Some((item.id.clone(), now));
                if selected {
                    let session = session_id.clone();
                    let focus = self.practice.hint_focus.get_or_insert_with(|| cx.focus_handle()).clone();
                    self.practice.cue = Some(cx.spawn_in(window, async move |app, cx| {
                        cx.background_executor().timer(Duration::from_millis(CUE_DELAY_MS as u64)).await;
                        let _ = app.update_in(cx, |app, window, cx| {
                            app.post_figure(&session, vec![json!({ "op": "cue" })], cx);
                            cx.notify();
                            window.on_next_frame(move |window, cx| focus.focus(window, cx));
                        });
                    }));
                }
            }
            if missed && self.practice.reason.as_ref().is_none_or(|(id, _)| id != &item.id) {
                let reason = item.reason.clone().unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(reason));
                self.practice.reason = Some((item.id.clone(), input));
            }
            if item.picked.is_none() && old_item.is_some_and(|old| old.hints.len() < item.hints.len()) {
                self.practice.hint = Some((item.id.clone(), item.hints.len(), now));
                if selected {
                    self.post_figure_after(session_id, vec![json!({ "op": "cue" })], window, cx);
                    let focus = self.practice.hint_focus.get_or_insert_with(|| cx.focus_handle()).clone();
                    window.on_next_frame(move |window, _| window.on_next_frame(move |window, cx| focus.focus(window, cx)));
                }
            }
            if right && old_item.is_some_and(|old| !old.picked.as_ref().is_some_and(|picked| picked.right)) {
                self.practice.right = Some((item.id.clone(), now));
                self.practice.step = Some((item.id.clone(), 1));
                if selected {
                    self.post_figure_after(session_id, vec![json!({ "op": "play" })], window, cx);
                    let focus = self.practice.next_focus.get_or_insert_with(|| cx.focus_handle()).clone();
                    window.on_next_frame(move |window, _| window.on_next_frame(move |window, cx| focus.focus(window, cx)));
                }
            }
        }
        if view.phase == PracticePhase::Closing && old.is_none_or(|old| old.phase != PracticePhase::Closing) {
            self.practice.closing = Some((view.block_id.clone(), at));
        }
        match &view.step {
            Some(step) => {
                let key = format!("{}:{}", view.block_id, step.n);
                if self.practice.wait.as_ref().is_none_or(|(id, _)| id != &key) {
                    // The first slot has waited since the block started; a later one since it came up.
                    let since = if step.n <= 1. && view.started_at > 0. {
                        let waited = (now_ms() - view.started_at).max(0.);
                        now.checked_sub(Duration::from_millis(waited as u64)).unwrap_or(now)
                    } else {
                        now
                    };
                    self.practice.wait = Some((key, since));
                }
                self.practice_tick(cx);
            }
            None => self.practice.wait = None,
        }
        if opened && selected && !was_pending {
            self.focus_practice(window);
        }
    }

    // Offline captures feed snapshots through here, the same path Desktop::receive takes.
    pub(crate) fn apply_practice_message(&mut self, message: ServerMessage, window: &mut Window, cx: &mut Context<Self>) {
        self.observe_practice(&message, window, cx);
        self.store.apply_message(message);
        cx.notify();
    }

    // Focus moves into the view on open, so Escape stays inside it (web: the title takes focus).
    fn focus_practice(&self, window: &mut Window) {
        let focus = self.conversation_focus.clone();
        window.on_next_frame(move |window, cx| focus.focus(window, cx));
    }

    // Repaints once a second only after the long-wait mark, where the wait line shows the elapsed time.
    fn practice_tick(&mut self, cx: &mut Context<Self>) {
        if self.practice.tick.is_some() {
            return;
        }
        self.practice.tick = Some(cx.spawn(async move |app, cx| {
            loop {
                let next = app
                    .update(cx, |app, cx| {
                        let since = app.practice_wait_since()?;
                        cx.notify();
                        Some(WAIT_LONG.saturating_sub(since.elapsed()).max(Duration::from_secs(1)))
                    })
                    .ok()
                    .flatten();
                let Some(next) = next else { break };
                cx.background_executor().timer(next).await;
            }
            let _ = app.update(cx, |app, _| app.practice.tick = None);
        }));
    }

    fn practice_wait_since(&self) -> Option<Instant> {
        match self.practice_screen_state()? {
            Screen::Pending(pending) => Some(pending.at),
            Screen::Block(view, _) => view.step.as_ref().and(self.practice.wait.as_ref().map(|(_, at)| *at)),
        }
    }

    fn practice_screen_state(&self) -> Option<Screen<'_>> {
        let session = self.store.current.as_deref()?;
        if let Some(practice) = self.store.practice.get(session)
            && practice.view.phase != PracticePhase::Closed
        {
            return (!self.practice.left.contains(&practice.view.block_id))
                .then(|| Screen::Block(&practice.view, practice.figure.clone()));
        }
        self.practice.pending.as_ref().filter(|pending| pending.session == session).map(Screen::Pending)
    }

    pub(crate) fn practice_running(&self, session: &str, block: &str) -> bool {
        self.store.practice.get(session).is_some_and(|practice| {
            practice.view.block_id == block && practice.view.phase != PracticePhase::Closed
        })
    }

    pub(crate) fn practice_busy(&self, session: &str) -> bool {
        self.store.practice.get(session).is_some_and(|practice| practice.view.phase != PracticePhase::Closed)
            || self.practice.pending.as_ref().is_some_and(|pending| pending.session == session)
    }

    pub(crate) fn practice_marks(&self, session: &str, block: &str) -> Option<Vec<(String, PracticeMark)>> {
        let practice = self.store.practice.get(session).filter(|practice| practice.view.block_id == block)?;
        let closing = practice.view.closing.as_ref()?;
        Some(closing.rows.iter().map(|row| (row.title.clone(), row.mark.clone())).collect())
    }

    // An offer chip: Focus opens at once in its wait state; the server tells the agent in chat.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_practice(
        &mut self,
        session: String,
        topic: String,
        title: String,
        questions: usize,
        check: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.practice_busy(&session) {
            return;
        }
        let sent = self.request(ClientMessage::PracticeStart {
            session_id: session.clone(),
            topic,
            title: title.clone(),
            questions: questions as f64,
            check,
        });
        if sent {
            self.practice.pending = Some(PendingStart { session, title, questions, at: Instant::now() });
            self.practice_tick(cx);
            self.focus_practice(window);
            cx.notify();
        }
    }

    pub(crate) fn reopen_practice(&mut self, block: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.practice.left.remove(block);
        self.focus_practice(window);
        cx.notify();
    }

    fn leave_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.practice_screen_state() {
            Some(Screen::Block(view, _)) => {
                let block = view.block_id.clone();
                self.practice.left.insert(block);
            }
            Some(Screen::Pending(_)) => self.practice.pending = None,
            None => {}
        }
        self.focus_composer(window, cx);
        cx.notify();
    }

    fn practice_send(&mut self, message: ClientMessage, cx: &mut Context<Self>) -> bool {
        let sent = self.can_write() && self.request(message);
        cx.notify();
        sent
    }

    pub(super) fn render_practice(&self, width: Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        let screen = self.practice_screen_state()?;
        let p = self.palette;
        let scale = self.text_scale;
        let reduced = cx.reduce_motion() || self.lite_mode();
        let busy = Cell::new(false);
        let session = self.store.current.clone().unwrap_or_default();
        let (title, dashes, closing): (String, Vec<(PracticeDash, bool)>, bool) = match &screen {
            Screen::Block(view, _) => (
                view.topic.clone(),
                view.dashes.iter().map(|dash| (dash.state.clone(), dash.current)).collect(),
                view.phase == PracticePhase::Closing,
            ),
            Screen::Pending(pending) => (
                pending.title.clone(),
                (0..pending.questions.max(1)).map(|n| (PracticeDash::Pending, n == 0)).collect(),
                false,
            ),
        };
        let current = dashes.iter().position(|(_, current)| *current);
        let count = current.map(|n| trf("Question {n} of {total}", &[("n", &(n + 1)), ("total", &dashes.len())]));
        let status = match &screen {
            Screen::Block(view, _) => view.item.as_ref().and_then(|item| {
                let picked = item.picked.as_ref()?;
                Some(if picked.right {
                    trf("Right. {rule}", &[("rule", &item.rule.clone().unwrap_or_default())])
                } else {
                    let label = item.options.get(picked.option as usize).cloned().unwrap_or_default();
                    trf("Not this one: {label}. It comes back later.", &[("label", &label)])
                })
            }),
            Screen::Pending(_) => None,
        };
        let announcement = status.or(count.filter(|_| !closing)).unwrap_or_default();
        let block = match &screen {
            Screen::Block(view, _) => Some(view.block_id.clone()),
            Screen::Pending(_) => None,
        };
        let top_button = Button::new("practice-top-action")
            .cursor_pointer()
            .custom(ButtonCustomVariant::new(cx).color(p.surface).foreground(p.ink).hover(p.soft).active(p.soft))
            .bg(p.surface)
            .label(if closing { tr("Back to chat") } else { tr("End practice") })
            .h(px(40.))
            .px(px(14.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.line2)
            .on_click(cx.listener({
                let session = session.clone();
                // At the closing screen practice-end is Back to chat: the server answers with a null view.
                move |app, _, window, cx| {
                    if let Some(block) = &block {
                        app.practice_send(
                            ClientMessage::PracticeEnd { session_id: session.clone(), block_id: block.clone() },
                            cx,
                        );
                    }
                    if closing || block.is_none() {
                        app.leave_practice(window, cx);
                    }
                }
            }));
        let column = width.min(px(COLUMN)) - px(32.);
        let top = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .pt(px(6.))
            .pb(px(10.))
            .child(
                div()
                    .id("practice-title")
                    .role(Role::Heading)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(scale.size(TypeRole::Ui))
                    .text_color(p.muted)
                    .child(tr("Practice · "))
                    .child(div().text_color(p.ink).font_weight(FontWeight::MEDIUM).child(title))
                    .flex()
                    .whitespace_nowrap(),
            )
            .child(top_button);
        // Web .pr-dash: 28×6, the current one 10 tall in --accent-solid; the screen reader hears the status line.
        let dash_row = (!closing).then(|| {
            div().flex_none().min_h(px(14.)).flex().flex_wrap().items_center().gap(px(6.)).children(
                dashes.iter().map(|(state, current)| {
                    let dash = div().w(px(28.)).h(px(if *current { 10. } else { 6. })).rounded(px(3.));
                    if *current {
                        return dash.bg(token(p, "--accent-solid", p.accent));
                    }
                    match state {
                        PracticeDash::Answered => dash.bg(p.muted),
                        PracticeDash::Ready => dash.border_1().border_color(p.muted),
                        PracticeDash::Returning => dash.border_1().border_dashed().border_color(p.muted),
                        PracticeDash::Pending | PracticeDash::Unknown(_) => dash.bg(token(p, "--dot", p.line2)),
                    }
                }),
            )
        });
        let body = match &screen {
            Screen::Pending(pending) => self.practice_wait(1, None, Some(pending.at), column, cx),
            Screen::Block(view, _) if closing => {
                self.practice_closing(&session, view, column < px(480.), reduced, &busy, cx)
            }
            Screen::Block(view, figure) => match (&view.item, figure, &view.step) {
                (Some(item), Some(html), None) => {
                    let last = current.is_some_and(|current| current + 1 == dashes.len());
                    self.practice_item(&session, view, item, html.clone(), last, column, reduced, &busy, cx)
                }
                (_, _, step) => {
                    let n = step.as_ref().map_or(current.map_or(1, |n| n + 1), |step| step.n as usize);
                    let stage = step.as_ref().and_then(|step| step.stage.as_ref()).and_then(stage);
                    let since = step.as_ref().and(self.practice.wait.as_ref().map(|(_, at)| *at));
                    self.practice_wait(n, stage, since, column, cx)
                }
            },
        };
        let centered = |el: gpui::Div| div().w(column).mx_auto().child(el);
        // Under 1024 px the Work pill floats over the column's top right; the top bar starts 8 px below it.
        let clearance = self
            .work_pill_bottom
            .zip(self.practice.top.get())
            .map_or(px(0.), |(pill, top)| (pill + px(8.) - top).max(px(0.)));
        let top_cell = self.practice.top.clone();
        Some(
            div()
                .id("practice")
                .relative()
                .pt(clearance)
                .child(
                    gpui::canvas(
                        move |bounds, window, _| {
                            if top_cell.replace(Some(bounds.top())) != Some(bounds.top()) {
                                window.refresh();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .track_focus(&self.conversation_focus)
                .key_context("Practice")
                // Escape never leaves the mode and never interrupts the turn practice_wait holds (web Practice.tsx:46).
                .on_action(cx.listener(|_, _: &Interrupt, _, cx| cx.stop_propagation()))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .text_color(p.ink)
                .child(centered(top))
                .children(dash_row.map(centered))
                .child(
                    div()
                        .id("practice-status")
                        .role(Role::Status)
                        .h(px(0.))
                        .a11y_synthetic_children(move |tree| {
                            let node = tree.parent_node();
                            node.set_live(Live::Polite);
                            node.set_live_atomic();
                            node.set_label(announcement.clone());
                        }),
                )
                .child(
                    div()
                        .id("practice-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pt(px(20.))
                        .pb(px(40.))
                        .child(centered(div().child(body))),
                )
                .children(busy.get().then(|| {
                    gpui::canvas(|_, _, _| (), |_, _, window, _| window.request_animation_frame()).absolute().size_0()
                }))
                .into_any_element(),
        )
    }

    fn practice_wait(&self, n: usize, stage: Option<usize>, since: Option<Instant>, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let scale = self.text_scale;
        let (w, h) = self.practice.ratio.unwrap_or(BOX);
        let box_width = width.min(px(w));
        let steps = [trf("Writing question {n}", &[("n", &n)]), tr("drawing its figure").into(), tr("checking the options").into()];
        let line = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .text_center()
            .text_size(scale.size(TypeRole::Ui))
            .line_height(scale.size(TypeRole::Ui) * 1.6)
            .text_color(p.muted)
            .children(steps.into_iter().enumerate().map(|(index, text)| {
                div()
                    .when(index > 0, |el| el.child("\u{a0}·\u{a0}"))
                    .child(div().when(stage == Some(index), |el| el.text_color(p.ink)).child(text))
                    .flex()
            }));
        let long = since.map(|since| since.elapsed()).filter(|elapsed| *elapsed >= WAIT_LONG);
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(box_width)
                    .h(box_width * (h / w.max(1.)))
                    .p(px(16.))
                    .rounded(px(10.))
                    .border_1()
                    .border_dashed()
                    .border_color(token(p, "--decor", p.line2))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(line),
            )
            .children(long.map(|elapsed| {
                let seconds = elapsed.as_secs();
                div()
                    .mt(px(12.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_x(px(14.))
                    .text_size(scale.size(TypeRole::Ui))
                    .text_color(p.muted)
                    .child(format!("{}:{:02}", seconds / 60, seconds % 60))
                    .child(
                        link_button("practice-wait-back", tr("Back to chat"), p, scale, cx)
                            .on_click(cx.listener(|app, _, window, cx| app.leave_practice(window, cx))),
                    )
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn practice_item(
        &self,
        session: &str,
        view: &PracticeView,
        item: &PracticeItemView,
        html: Arc<str>,
        last: bool,
        width: Pixels,
        reduced: bool,
        busy: &Cell<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scale = self.text_scale;
        let since = |slot: &Option<(String, Instant)>| slot.as_ref().filter(|(id, _)| id == &item.id).map(|(_, at)| *at);
        let shown = since(&self.practice.shown);
        let miss_at = since(&self.practice.miss);
        let right_at = since(&self.practice.right);
        let picked = item.picked.as_ref();
        let right = picked.is_some_and(|picked| picked.right);
        let missed = picked.is_some_and(|picked| !picked.right);
        // During the miss delay the newest hint (it came with the snapshot) and the reason field wait (web: hold).
        let hold = missed
            && miss_at.is_some_and(|at| at.elapsed().as_secs_f32() * 1000. < if reduced { 0. } else { CUE_DELAY_MS });
        if hold {
            busy.set(true);
        }
        let after_at = miss_at.map(|at| (at, if reduced { 0. } else { CUE_DELAY_MS }));
        let long = sized(18., scale);
        let ids = (session.to_owned(), view.block_id.clone(), item.id.clone());

        let figure_width = width.min(px(item.figure.width as f32));
        let figure_height = figure_width * (item.figure.height as f32 / (item.figure.width as f32).max(1.));
        let page = live_frame::page_for(self.figure_spec(view, item, html), cx);
        let figure = div()
            .id("practice-figure")
            .role(Role::Image)
            .aria_label(item.figure.alt.clone())
            .w(figure_width)
            .h(figure_height)
            .mx_auto()
            .rounded(px(10.))
            .overflow_hidden()
            .bg(p.surface)
            .border_1()
            .border_color(p.line)
            .child(live_frame::surface(page, live_frame::Mode::Card, live_frame::Fit::Scale).inert(true));
        let teach = item.teach.clone().map(|teach| {
            div().max_w(px(620.)).mb(px(14.)).text_size(long).line_height(long * 1.55).text_color(p.muted).child(teach)
        });
        let question = div()
            .flex()
            .flex_col()
            .items_start()
            .max_w(px(620.))
            .mb(px(16.))
            .text_size(long)
            .line_height(long * 1.55)
            .when(item.returning, |el| {
                el.child(
                    div()
                        .w_auto()
                        .flex_none()
                        .mb(px(6.))
                        .px(px(9.))
                        .h(px(20.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.line2)
                        .text_size(scale.size(TypeRole::Caption))
                        .line_height(px(18.))
                        .text_color(p.muted)
                        .child(tr("Back again")),
                )
            })
            .child(item.question.clone());

        let options = div().flex().flex_col().gap(px(8.)).children(item.options.iter().enumerate().map(|(index, label)| {
            let chosen = picked.is_some_and(|picked| picked.option as usize == index);
            let is_right = chosen && right;
            let is_miss = (chosen && missed) || item.missed.iter().any(|missed| *missed as usize == index);
            // A miss settles over ~180 ms; options ruled out earlier are already settled.
            let fade = if chosen && missed { enter(miss_at, 0., 180., reduced, busy).0 } else { 1. };
            let settle = if is_right { enter(right_at, 0., 180., reduced, busy).0 } else { fade };
            let enabled = picked.is_none() && !is_miss && self.can_write();
            let (session, block, item_id) = ids.clone();
            let tag = if is_right {
                Some(div().flex().gap(px(4.)).text_color(token(p, "--green", p.accent_text)).child("✓").child(tr("Right")))
            } else if is_miss {
                Some(div().text_color(p.muted).child(tr("Not this one")))
            } else {
                None
            };
            Button::new(("practice-option", index))
                .when(enabled, |button| button.cursor_pointer())
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(if is_right { p.surface.blend(token(p, "--greenT", p.soft).opacity(settle)) } else { p.surface })
                        .foreground(p.ink)
                        .hover(if enabled { p.soft } else { p.surface })
                        .active(if enabled { p.soft } else { p.surface }),
                )
                .bg(if is_right { p.surface.blend(token(p, "--greenT", p.soft).opacity(settle)) } else { p.surface })
                .w_full()
                .h_auto()
                .min_h(px(44.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(10.))
                .border_1()
                .when(is_miss, |button| button.border_dashed())
                .border_color(if is_right {
                    token(p, "--green", p.accent_text)
                } else if is_miss {
                    p.muted
                } else {
                    p.line2
                })
                .accessibility_label(match (is_right, is_miss) {
                    (true, _) => trf("{label}, right", &[("label", &label)]),
                    (_, true) => trf("{label}, not this one", &[("label", &label)]),
                    _ => label.clone(),
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .w_full()
                        .text_size(sized(17., scale))
                        .line_height(sized(17., scale) * 1.45)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_left()
                                .whitespace_normal()
                                // Ink at .66 keeps a ruled-out label above 4.5:1 (web .pr-ol).
                                .opacity(if is_miss { 1. - 0.34 * fade } else { 1. })
                                .child(label.clone()),
                        )
                        .children(tag.map(|tag| {
                            div().flex_none().text_size(scale.size(TypeRole::Ui)).opacity(settle).child(tag)
                        })),
                )
                // Locked options keep full ink like the web's aria-disabled, so the click is ignored instead of disabled().
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !enabled {
                        return;
                    }
                    app.practice_send(
                        ClientMessage::PracticeAnswer {
                            session_id: session.clone(),
                            block_id: block.clone(),
                            item_id: item_id.clone(),
                            option: index as f64,
                        },
                        cx,
                    );
                }))
        }));

        let hint_at = self
            .practice
            .hint
            .as_ref()
            .filter(|(id, count, _)| id == &item.id && *count == item.hints.len())
            .map(|(_, _, at)| (at, 0.));
        let newest_at = if missed { after_at.map(|(at, delay)| (at, delay)) } else { hint_at.map(|(at, delay)| (*at, delay)) };
        let shown_hints = if hold { item.hints.len().saturating_sub(1) } else { item.hints.len() };
        let hints = (shown_hints > 0).then(|| {
            let last_hint = shown_hints - 1;
            let hint_focus = self.practice.hint_focus.clone();
            div().mt(px(14.)).flex().flex_col().gap(px(8.)).children(item.hints[..shown_hints].iter().enumerate().map(
                |(index, hint)| {
                    let timing = if index == last_hint { newest_at } else { None };
                    let motion = enter(timing.map(|(at, _)| at), timing.map_or(0., |(_, delay)| delay), 170., reduced, busy);
                    let text = div()
                        .id(("practice-hint-text", index))
                        .max_w(px(620.))
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(10.))
                        .bg(p.soft)
                        .text_size(long)
                        .line_height(long * 1.55)
                        .child(hint.clone())
                        .when_some(hint_focus.clone().filter(|_| index == last_hint), |el, focus| el.track_focus(&focus));
                    rise(text, motion)
                },
            ))
        });

        let next_label = if right && last { tr("Finish") } else { tr("Next") };
        let next = {
            let (session, block, item_id) = ids.clone();
            let reason = self.practice.reason.as_ref().filter(|(id, _)| id == &item.id).map(|(_, input)| input.clone());
            let sent_reason = item.reason.clone();
            // Finish on the last slot is a Next too: the server closes the block when its cursor runs out.
            let mut button = primary("practice-next", next_label, p, cx).disabled(!self.can_write()).on_click(cx.listener(
                move |app, _, _, cx| {
                    let text = reason.as_ref().map(|input| input.read(cx).value().trim().to_owned()).unwrap_or_default();
                    if !text.is_empty() && Some(&text) != sent_reason.as_ref() {
                        app.practice_send(
                            ClientMessage::PracticeReason {
                                session_id: session.clone(),
                                block_id: block.clone(),
                                item_id: item_id.clone(),
                                text,
                            },
                            cx,
                        );
                    }
                    app.practice_send(
                        ClientMessage::PracticeNext { session_id: session.clone(), block_id: block.clone() },
                        cx,
                    );
                },
            ));
            if let Some(focus) = &self.practice.next_focus {
                button = button.track_focus(focus);
            }
            button
        };
        let why = (missed && !hold).then(|| {
            let chosen = picked.and_then(|picked| item.options.get(picked.option as usize)).cloned().unwrap_or_default();
            let label = trf("Why did you pick {chosen}?", &[("chosen", &chosen)]);
            let field = self.practice.reason.as_ref().filter(|(id, _)| id == &item.id).map(|(_, input)| input.clone());
            rise(
                div()
                    .mt(px(18.))
                    .max_w(px(620.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(scale.size(TypeRole::Ui)).text_color(p.muted).child(label.clone()))
                    .children(field.map(|field| {
                        Input::new(&field)
                            .aria_label(label)
                            .w_full()
                            .h(px(44.))
                            .text_size(sized(16., scale))
                    }))
                    .child(div().mt(px(6.)).flex().child(next)),
                enter(after_at.map(|(at, _)| at), after_at.map_or(0., |(_, delay)| delay), 170., reduced, busy),
            )
        });
        let right_next = right.then(|| {
            let (session, block) = (ids.0.clone(), ids.1.clone());
            let mut button = primary("practice-finish", next_label, p, cx).disabled(!self.can_write()).on_click(
                cx.listener(move |app, _, _, cx| {
                    app.practice_send(
                        ClientMessage::PracticeNext { session_id: session.clone(), block_id: block.clone() },
                        cx,
                    );
                }),
            );
            if let Some(focus) = &self.practice.next_focus {
                button = button.track_focus(focus);
            }
            button
        });
        let outcome = right.then(|| {
            let motion = enter(right_at, 60., 200., reduced, busy);
            let control = if reduced {
                let current = self.practice.step.as_ref().filter(|(id, _)| id == &item.id).map_or(1, |(_, k)| *k);
                div().flex().gap(px(6.)).children(["Before", "After"].into_iter().enumerate().map(|(k, label)| {
                    let session = ids.0.clone();
                    let item_id = item.id.clone();
                    let button = secondary(("practice-step", k), label, p, cx)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.practice.step = Some((item_id.clone(), k));
                            app.post_figure(&session, vec![json!({ "op": "step", "k": k })], cx);
                            cx.notify();
                        }));
                    if current == k { button.border_color(p.ink) } else { button }
                }))
            } else {
                let session = ids.0.clone();
                div().child(secondary("practice-replay", "Replay", p, cx).on_click(cx.listener(move |app, _, _, cx| {
                    app.post_figure(&session, vec![json!({ "op": "reset" }), json!({ "op": "play" })], cx);
                })))
            };
            rise(
                div()
                    .flex()
                    .flex_col()
                    .children(item.rule.clone().map(|rule| {
                        div().mt(px(16.)).max_w(px(620.)).text_size(long).line_height(long * 1.55).child(rule)
                    }))
                    .child(
                        div()
                            .mt(px(18.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(12.))
                            .child(control)
                            .children(right_next),
                    ),
                motion,
            )
        });

        let reported = self.practice.reported.contains(&item.id);
        let links = {
            let message = |kind: &'static str| {
                let (session, block, item) = ids.clone();
                cx.listener(move |app, _, _, cx| {
                    let (session_id, block_id, item_id) = (session.clone(), block.clone(), item.clone());
                    let message = match kind {
                        "hint" => ClientMessage::PracticeHint { session_id, block_id, item_id },
                        "skip" => ClientMessage::PracticeSkip { session_id, block_id, item_id },
                        _ => ClientMessage::PracticeReport { session_id, block_id, item_id },
                    };
                    if app.practice_send(message, cx) && kind == "report" {
                        app.practice.reported.insert(item.clone());
                    }
                })
            };
            let writable = self.can_write();
            div()
                .mt(px(18.))
                .flex()
                .flex_wrap()
                .gap_x(px(22.))
                .when(picked.is_none() && item.hints.len() < 3, |el| {
                    el.child(link_button("practice-hint", "Hint", p, scale, cx).disabled(!writable).on_click(message("hint")))
                })
                .when(picked.is_none(), |el| {
                    el.child(link_button("practice-skip", "Skip", p, scale, cx).disabled(!writable).on_click(message("skip")))
                })
                .child(
                    link_button("practice-report", "Report question", p, scale, cx)
                        .disabled(reported || !writable)
                        .on_click(message("report")),
                )
        };

        // Web stagger: figure, teach +40, question +60, options +130, links +150 ms.
        div()
            .flex()
            .flex_col()
            .child(rise(div().mb(px(20.)).child(figure), enter(shown, 0., 170., reduced, busy)))
            .children(teach.map(|teach| rise(teach, enter(shown, 40., 170., reduced, busy))))
            .child(rise(question, enter(shown, 60., 170., reduced, busy)))
            .child(rise(options, enter(shown, 130., 170., reduced, busy)))
            .children(hints)
            .children(why)
            .children(outcome)
            .child(rise(links, enter(shown, 150., 170., reduced, busy)))
            .into_any_element()
    }

    fn practice_closing(
        &self,
        session: &str,
        view: &PracticeView,
        narrow: bool,
        reduced: bool,
        busy: &Cell<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scale = self.text_scale;
        let long = sized(18., scale);
        let at = self.practice.closing.as_ref().filter(|(block, _)| block == &view.block_id).map(|(_, at)| *at);
        // Title, then the body 150 ms later, rows 70-100 ms apart (web Closing `at`).
        let delay = |index: usize| 150. + (index as f32 * 78. + (index % 2) as f32 * 14.).round();
        let title = rise(
            div()
                .id("practice-closing-title")
                .role(Role::Heading)
                .mb(px(14.))
                .text_size(sized(22., scale))
                .line_height(sized(22., scale) * 1.3)
                .font_weight(FontWeight::MEDIUM)
                .child(view.topic.clone()),
            enter(at, 0., 200., reduced, busy),
        );
        let Some(closing) = &view.closing else {
            return div().child(title).into_any_element();
        };
        let rows = div().flex().flex_col().children(closing.rows.iter().enumerate().map(|(index, row)| {
            let (symbol, label) = mark_label(&row.mark);
            let tone = if row.mark == PracticeMark::Understood { token(p, "--green", p.accent_text) } else { p.muted };
            // One layout per width for every row: the mark below the title under 480 px, on the right above (web .pr-crow).
            rise(
                div()
                    .flex()
                    .when(narrow, |row| row.flex_col().gap(px(2.)))
                    .when(!narrow, |row| row.items_baseline().justify_between().gap(px(16.)))
                    .py(px(11.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(div().min_w_0().text_size(sized(17., scale)).child(row.title.clone()))
                    .child(
                        div()
                            .flex()
                            .text_size(scale.size(TypeRole::Ui))
                            .text_color(tone)
                            .child(div().min_w(px(16.)).mr(px(4.)).text_center().child(symbol))
                            .child(label),
                    ),
                enter(at, delay(index), 200., reduced, busy),
            )
        }));
        let tail = delay(closing.rows.len().min(6));
        let unsolved = closing.unsolved.iter().map(|item| {
            rise(
                div()
                    .mt(px(20.))
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(10.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.line)
                    .child(div().mb(px(8.)).text_size(scale.size(TypeRole::Ui)).text_color(p.muted).child(item.question.clone()))
                    // No symbol before the answer: a check would read as solved and clash with ✓ Understood.
                    .child(
                        div()
                            .mb(px(6.))
                            .child(
                                div()
                                    .mb(px(2.))
                                    .text_size(scale.size(TypeRole::Meta))
                                    .text_color(p.muted)
                                    .child(tr("Answer")),
                            )
                            .child(div().text_size(long).font_weight(FontWeight::SEMIBOLD).child(item.answer.clone())),
                    )
                    .child(div().mb(px(10.)).max_w(px(620.)).text_size(long).line_height(long * 1.55).child(item.explain.clone()))
                    .child(
                        div()
                            .text_size(scale.size(TypeRole::Meta))
                            .text_color(p.muted)
                            .child(trf("Back for review · {date}", &[("date", &review_date(&item.review))])),
                    ),
                enter(at, tail, 200., reduced, busy),
            )
        });
        let summary = closing.summary.clone().map(|summary| {
            rise(div().mt(px(20.)).max_w(px(620.)).text_size(long).line_height(long * 1.55).child(summary), enter(at, tail, 200., reduced, busy))
        });
        let actions = match closing.saved {
            None => {
                let send = |save: bool| {
                    let (session, block) = (session.to_owned(), view.block_id.clone());
                    cx.listener(move |app, _, _, cx| {
                        app.practice_send(
                            ClientMessage::PracticeSave { session_id: session.clone(), block_id: block.clone(), save },
                            cx,
                        );
                    })
                };
                div()
                    .flex()
                    .gap(px(12.))
                    .child(primary("practice-save", tr("Save progress"), p, cx).disabled(!self.can_write()).on_click(send(true)))
                    .child(secondary("practice-not-now", tr("Not now"), p, cx).disabled(!self.can_write()).on_click(send(false)))
            }
            Some(true) => div()
                .flex()
                .gap(px(4.))
                .text_size(scale.size(TypeRole::Ui))
                .text_color(token(p, "--green", p.accent_text))
                .child("✓")
                .child(tr("Saved")),
            Some(false) => div(),
        };
        div()
            .flex()
            .flex_col()
            .child(title)
            .child(rows)
            .children(unsolved)
            .children(summary)
            .child(rise(div().mt(px(18.)).child(actions), enter(at, tail, 200., reduced, busy)))
            .into_any_element()
    }
}
