//! Choose a candidate and pin comments on pictures, frames, times or audio ranges.
//! The web client uses the same anchors in web/src/content/ReviewCard.tsx.

use super::{Desktop, frame, media, muted, row, stamp, tr, trf, want_assets};
use crate::{
    blocks::BlockContext,
    media::{AnchorSink, AnchorTarget, compare},
    protocol::{
        ContentRevisionView, ReviewAnchor, ReviewAnswer, ReviewComment, ReviewCommentAuthor,
        ReviewPick, ReviewPickCandidatesItem, ReviewSpec, ServerEvent,
    },
    theme::{
        CODE_FONT, Palette, TextScale, TypeRole,
        focus_overlay::{FocusMode, FocusOverlay, FocusStage, open_focus},
    },
};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, FocusHandle, FontWeight, ImageSource, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Pixels,
    Point, RenderImage, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    WeakEntity, Window, canvas, div, img, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
};
use gpui_kit_assets::IconName;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) type SendAnswer = Rc<dyn Fn(&mut App, Option<ReviewAnswer>) -> bool>;
pub(crate) type Ready = Rc<dyn Fn(&App) -> bool>;
// Sends the draft (true) or cancels the review (false).
type Submit = Rc<dyn Fn(bool, &mut App)>;

const COMMENTS_MAX: usize = 40;
const KEEP_MAX: usize = 20;
// With no result by then, the answer is taken as lost and the card opens again.
const SENT_WAIT: Duration = Duration::from_secs(60);
// A drag shorter than this many pixels is a click and drops a point.
const DRAG_PX: f32 = 5.;
const CANCELLED: &str = "The user did not answer.";

thread_local! {
    // Unsent work survives the row leaving the mounted window; oldest first past the cap.
    static DRAFTS: RefCell<VecDeque<(String, Entity<Draft>)>> = const { RefCell::new(VecDeque::new()) };
    // Answers sent from this app, shown read-only until the result carries its own copy.
    static SENT: RefCell<VecDeque<(String, Option<ReviewAnswer>)>> = const { RefCell::new(VecDeque::new()) };
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64)
}

fn fresh_id() -> String {
    format!("{:016x}", rand::random::<u64>())
}

fn pct(v: f64) -> String {
    format!("{:.0}%", v * 100.)
}

pub(crate) fn anchor_text(anchor: &ReviewAnchor) -> String {
    match anchor {
        ReviewAnchor::Time { pts_us, .. } => stamp(pts_us / 1e6),
        ReviewAnchor::TimeRange { start_us, end_us, .. } => format!("{}–{}", stamp(start_us / 1e6), stamp(end_us / 1e6)),
        ReviewAnchor::Range { start_sample, end_sample, sample_rate } => {
            format!("{}–{}", stamp(start_sample / sample_rate), stamp(end_sample / sample_rate))
        }
        ReviewAnchor::Point { x, y, w: Some(w), h: Some(h) } => {
            trf("{w}×{h} at {x}, {y}", &[("w", &pct(*w)), ("h", &pct(*h)), ("x", &pct(*x)), ("y", &pct(*y))])
        }
        ReviewAnchor::Point { x, y, .. } => format!("{}, {}", pct(*x), pct(*y)),
        ReviewAnchor::Unknown(_) => String::new(),
    }
}

fn letter(i: usize) -> char {
    (b'A' + i.min(25) as u8) as char
}

fn asset_title(candidate: &ContentRevisionView) -> String {
    super::with(|store| store.by_id.get(&candidate.id).map(|asset| asset.title.clone()))
        .unwrap_or_else(|| media::file_name(&candidate.path))
}

enum PinText {
    Input(Entity<InputState>),
    Fixed(String),
}

struct Pin {
    id: String,
    candidate: usize,
    asset_id: String,
    revision: f64,
    anchors: Vec<ReviewAnchor>,
    text: PinText,
    at: f64,
}

#[derive(Default)]
enum ImageStage {
    #[default]
    Loading,
    Ready(Arc<RenderImage>, f32),
    Failed,
}

struct Drag {
    candidate: usize,
    start: Point<Pixels>,
    now: Point<Pixels>,
    // The stage the drag began on: the card's picture or its full screen view.
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

struct Draft {
    candidates: Vec<ContentRevisionView>,
    // An index, since two revisions of one asset can both be candidates.
    chosen: Option<usize>,
    // The slide on screen.
    at: usize,
    pins: Vec<Pin>,
    note: Entity<TextareaState>,
    // Whether the note holds text; the send label reads it, so only a flip repaints.
    noted: bool,
    waiting: Option<Instant>,
    problem: Option<String>,
    // Cancel asks once more, so a stray click keeps the work.
    confirming: bool,
    images: Vec<ImageStage>,
    bounds: Vec<Rc<Cell<Bounds<Pixels>>>>,
    drag: Option<Drag>,
    // Open in full screen: the comment and note fields move into that dialog while it is open.
    full: bool,
    // Arrow keys page the slides while the card's slide (or the full screen dialog's controls) holds focus.
    keys: FocusHandle,
    full_keys: FocusHandle,
    desktop: WeakEntity<Desktop>,
}

fn norm(bounds: Bounds<Pixels>, at: Point<Pixels>) -> (f64, f64) {
    let w = f32::from(bounds.size.width).max(1.);
    let h = f32::from(bounds.size.height).max(1.);
    let clamp = |v: f32| (f64::from(v.clamp(0., 1.)) * 10_000.).round() / 10_000.;
    (clamp(f32::from(at.x - bounds.left()) / w), clamp(f32::from(at.y - bounds.top()) / h))
}

fn far(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    let (dx, dy) = (f32::from(a.x - b.x), f32::from(a.y - b.y));
    (dx * dx + dy * dy).sqrt() >= DRAG_PX
}

impl Draft {
    fn new(spec: &ReviewSpec, answer: Option<&ReviewAnswer>, desktop: WeakEntity<Desktop>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let candidates = spec.candidates.clone();
        let pins = answer.map_or_else(Vec::new, |answer| {
            answer.comments.iter().map(|m| Pin {
                id: m.id.clone(),
                candidate: candidates.iter().position(|c| c.id == m.asset_id && c.revision == m.revision).unwrap_or(0),
                asset_id: m.asset_id.clone(),
                revision: m.revision,
                anchors: m.anchors.clone(),
                text: PinText::Fixed(m.text.clone()),
                at: m.at,
            }).collect()
        });
        let images = candidates.iter().map(|_| ImageStage::Loading).collect();
        for (i, candidate) in candidates.iter().enumerate() {
            let source = media::Source::revision(candidate);
            if source.kind != media::Kind::Image {
                continue;
            }
            let input = source.image(&desktop, cx);
            let load = cx.background_executor().spawn(async move { compare::pixels::oriented_image(input) });
            cx.spawn(async move |draft, cx| {
                let image = load.await;
                let _ = draft.update(cx, |draft: &mut Self, cx| {
                    draft.images[i] = match image {
                        Some((picture, aspect)) => ImageStage::Ready(picture, aspect),
                        None => ImageStage::Failed,
                    };
                    cx.notify();
                });
            }).detach();
        }
        // Older picks name the asset only, so any revision of it matches.
        let chosen = answer.and_then(|a| a.pick.as_ref()).and_then(|pick| {
            candidates.iter().position(|c| c.id == pick.chosen && pick.chosen_revision.is_none_or(|r| r == c.revision))
        });
        let note = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("Note for the agent")).auto_grow(2, 8));
        cx.subscribe(&note, |draft: &mut Self, note, _: &InputEvent, cx| {
            let noted = !note.read(cx).value().trim().is_empty();
            if noted != draft.noted {
                draft.noted = noted;
                cx.notify();
            }
        })
        .detach();
        Self {
            bounds: candidates.iter().map(|_| Rc::default()).collect(),
            at: chosen.unwrap_or(0),
            chosen,
            candidates,
            pins,
            note,
            noted: false,
            waiting: None,
            problem: None,
            confirming: false,
            images,
            drag: None,
            full: false,
            keys: cx.focus_handle(),
            full_keys: cx.focus_handle(),
            desktop,
        }
    }

    fn page(&mut self, step: isize, cx: &mut Context<Self>) {
        let last = self.candidates.len().saturating_sub(1) as isize;
        self.go((self.at as isize + step).clamp(0, last) as usize, cx);
    }

    fn go(&mut self, i: usize, cx: &mut Context<Self>) {
        if i == self.at || i >= self.candidates.len() {
            return;
        }
        self.at = i;
        self.drag = None;
        cx.notify();
    }

    fn add_pin(&mut self, i: usize, anchors: Vec<ReviewAnchor>, window: &mut Window, cx: &mut Context<Self>) {
        if self.pins.len() >= COMMENTS_MAX || self.waiting.is_some() {
            return;
        }
        let text = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Comment")));
        text.update(cx, |input, cx| input.focus(window, cx));
        let c = &self.candidates[i];
        self.pins.push(Pin {
            id: fresh_id(),
            candidate: i,
            asset_id: c.id.clone(),
            revision: c.revision,
            anchors,
            text: PinText::Input(text),
            at: now_ms(),
        });
        cx.notify();
    }

    fn press(&mut self, i: usize, at: Point<Pixels>, bounds: Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) {
        if self.waiting.is_some() {
            return;
        }
        self.drag = Some(Drag { candidate: i, start: at, now: at, bounds });
        cx.notify();
    }

    fn drag_to(&mut self, i: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_mut().filter(|d| d.candidate == i) else { return };
        drag.now = at;
        cx.notify();
    }

    fn release(&mut self, i: usize, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        // Every stage hears a release outside it, so only the stage that started the drag may take it.
        if self.drag.as_ref().is_none_or(|d| d.candidate != i) {
            return;
        }
        let Some(drag) = self.drag.take() else { return };
        let bounds = drag.bounds.get();
        let moved = far(drag.start, at);
        let (a, b) = (norm(bounds, drag.start), norm(bounds, at));
        let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        let point = if moved && w > 0. && h > 0. {
            ReviewAnchor::Point { x: a.0.min(b.0), y: a.1.min(b.1), w: Some(w), h: Some(h) }
        } else {
            ReviewAnchor::Point { x: b.0, y: b.1, w: None, h: None }
        };
        self.add_pin(i, vec![point], window, cx);
    }

    fn anchor_sink(draft: &Entity<Self>, i: usize) -> AnchorSink {
        let draft = draft.downgrade();
        Rc::new(move |anchors, window, cx| {
            let _ = draft.update(cx, |d, cx| d.add_pin(i, anchors, window, cx));
        })
    }

    fn answer(&self, spec: &ReviewSpec, cx: &App) -> ReviewAnswer {
        let at = now_ms();
        let note = self.note.read(cx).value().trim().to_owned();
        ReviewAnswer {
            pick: spec.pick.then_some(self.chosen).flatten().and_then(|i| self.candidates.get(i)).map(|chosen| ReviewPick {
                id: fresh_id(),
                candidates: spec.candidates.iter().map(|c| ReviewPickCandidatesItem { asset_id: c.id.clone(), revision: c.revision }).collect(),
                chosen: chosen.id.clone(),
                chosen_revision: Some(chosen.revision),
                note: None,
                at,
            }),
            comments: self.pins.iter().map(|pin| ReviewComment {
                id: pin.id.clone(),
                asset_id: pin.asset_id.clone(),
                revision: pin.revision,
                anchors: pin.anchors.clone(),
                text: match &pin.text {
                    PinText::Input(input) => input.read(cx).value().trim().to_owned(),
                    PinText::Fixed(text) => text.clone(),
                },
                author: ReviewCommentAuthor::Owner,
                at: pin.at.round(),
                resolved: None,
            }).collect(),
            note: (!note.is_empty()).then_some(note),
        }
    }

    // Watches a sent answer: lost after a minute or on disconnect, so the card opens again.
    fn watch(&mut self, cx: &mut Context<Self>) {
        let sent = Instant::now();
        self.waiting = Some(sent);
        self.problem = None;
        self.confirming = false;
        let desktop = self.desktop.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let connected = desktop.read_with(cx, |app, _| app.store.connected()).unwrap_or(false);
                let waiting = this.update(cx, |draft, cx| {
                    if draft.waiting != Some(sent) {
                        return false;
                    }
                    if connected && sent.elapsed() < SENT_WAIT {
                        return true;
                    }
                    draft.waiting = None;
                    draft.problem = Some(if connected { tr("No answer from the server. Try again.") } else { tr("Connection lost. Try again.") }.into());
                    cx.notify();
                    false
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
}

pub(crate) fn review_card(
    id: &str,
    spec: &ReviewSpec,
    result: Option<&ServerEvent>,
    partial: bool,
    send: SendAnswer,
    ready: Ready,
    ctx: &BlockContext<'_>,
) -> AnyElement {
    let (done, error, answer) = match result {
        Some(ServerEvent::ToolResult { error, review, .. }) => (true, error.clone(), review.clone()),
        _ => (false, None, None),
    };
    ReviewCard {
        key: format!("{}:{id}", ctx.session_id),
        session: ctx.session_id.to_owned(),
        spec: spec.clone(),
        done,
        error,
        answer,
        partial,
        send,
        ready,
        desktop: ctx.desktop.clone(),
        palette: ctx.palette,
        scale: ctx.text_scale,
    }
    .into_any_element()
}

#[derive(IntoElement, Clone)]
struct ReviewCard {
    key: String,
    session: String,
    spec: ReviewSpec,
    done: bool,
    error: Option<String>,
    answer: Option<Option<ReviewAnswer>>,
    partial: bool,
    send: SendAnswer,
    ready: Ready,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    scale: TextScale,
}

fn keep<T>(list: &mut VecDeque<(String, T)>, key: &str, value: T) {
    list.retain(|(k, _)| k != key);
    list.push_back((key.to_owned(), value));
    if list.len() > KEEP_MAX {
        list.pop_front();
    }
}

impl RenderOnce for ReviewCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let scale = self.scale;
        if super::with(|store| self.spec.candidates.iter().any(|c| !store.by_id.contains_key(&c.id)))
            && let Some(folder) = self.desktop.upgrade().and_then(|app| {
                app.read(cx).store.roster.iter().find(|row| row.id == self.session).map(|row| row.cwd.clone())
            })
        {
            want_assets(&self.desktop, &folder, false, cx);
        }
        if self.done {
            DRAFTS.with_borrow_mut(|drafts| drafts.retain(|(k, _)| k != &self.key));
            let answer = match self.answer.clone() {
                Some(answer) => answer,
                None => SENT.with_borrow(|sent| sent.iter().find(|(k, _)| k == &self.key).and_then(|(_, a)| a.clone())),
            };
            let cancelled = self.error.as_deref().is_some_and(|e| e == CANCELLED || e.to_ascii_lowercase().contains("interrupt"));
            let answer = answer.filter(|_| !cancelled);
            let count = answer.as_ref().map_or(0, |a| a.comments.len());
            let end = match &answer {
                None => muted(p, tr("No answer sent")),
                Some(_) => muted(p, trf(if count == 1 { "Sent · {n} comment" } else { "Sent · {n} comments" }, &[("n", &count)])),
            };
            let view = answer.as_ref().map(|answer| {
                let key = format!("ro:{}", self.key);
                let spec = self.spec.clone();
                let desktop = self.desktop.clone();
                window.use_keyed_state(SharedString::from(key), cx, |window, cx| Draft::new(&spec, Some(answer), desktop, window, cx))
            });
            let failed = self.error.is_some() && !cancelled;
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .when(answer.is_some() || failed, |el| el.p(px(12.)))
                .children(self.error.clone().filter(|_| !cancelled).map(|e| div().text_color(p.red).child(e)))
                .children(answer.is_some().then(|| self.words()).flatten())
                .children(view.map(|draft| {
                    let note = answer.as_ref().and_then(|a| a.note.clone());
                    self.body(&draft, true, note, None, cx)
                }));
            return frame(p, scale, "content_review", self.spec.title.clone(), Some(end.text_size(scale.reading_size(TypeRole::Meta)).into_any_element()), body)
                .into_any_element();
        }

        let draft = DRAFTS.with_borrow(|drafts| drafts.iter().find(|(k, _)| k == &self.key).map(|(_, d)| d.clone()));
        let draft = draft.unwrap_or_else(|| {
            let spec = self.spec.clone();
            let desktop = self.desktop.clone();
            let draft = cx.new(|cx| Draft::new(&spec, None, desktop.clone(), window, cx));
            // The draft lives outside this element, so its changes repaint the conversation themselves.
            cx.observe(&draft, move |_, cx| {
                let _ = desktop.update(cx, |_, cx| cx.notify());
            })
            .detach();
            DRAFTS.with_borrow_mut(|drafts| keep(drafts, &self.key, draft.clone()));
            draft
        });
        let state = draft.read(cx);
        let waiting = state.waiting.is_some();
        let problem = state.problem.clone();
        let full = state.full;
        let note = state.note.clone();
        let submit: Submit = {
            let (draft, send, spec, key) = (draft.clone(), self.send.clone(), self.spec.clone(), self.key.clone());
            Rc::new(move |out: bool, cx: &mut App| {
                let answer = out.then(|| draft.read(cx).answer(&spec, cx));
                let ok = send(cx, answer.clone());
                draft.update(cx, |draft, cx| {
                    if ok {
                        SENT.with_borrow_mut(|sent| keep(sent, &key, answer));
                        draft.watch(cx);
                    } else {
                        draft.problem = Some(tr("Not connected. Try again in a moment.").into());
                        cx.notify();
                    }
                });
            })
        };
        let locked = waiting || self.partial;
        // While full screen is open the note field lives in that dialog; the card shows its text.
        let note_field = if full {
            div().text_color(self.palette.muted).child(note.read(cx).value().to_string()).into_any_element()
        } else {
            div().child(Textarea::new(&note).small().disabled(locked)).into_any_element()
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(12.))
            .children(self.spec.question.clone().map(|q| div().child(q)))
            .children(self.words())
            // Picking and pinning stay local until Send, so only waiting or a streaming call locks them.
            .child(self.body(&draft, locked, None, Some(submit.clone()), cx))
            .child(note_field)
            .children(problem.map(|text| div().text_color(p.red).text_size(scale.reading_size(TypeRole::Meta)).child(text)))
            .child(self.actions(&draft, submit, "", cx));
        frame(p, scale, "content_review", self.spec.title.clone(), None, body).into_any_element()
    }
}

impl ReviewCard {
    fn enabled(&self, draft: &Draft, cx: &App) -> bool {
        !self.partial && draft.waiting.is_none() && (self.ready)(cx)
    }

    /// The words under review (a caption, a script, an outline), scrolled past a few lines.
    fn words(&self) -> Option<AnyElement> {
        let p = self.palette;
        self.spec.text.clone().filter(|text| !text.is_empty()).map(|text| {
            div()
                .id("content-review-text")
                .max_h(px(320.))
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(p.soft)
                .child(text)
                .into_any_element()
        })
    }

    /// The button says what sending does: choosing alone approves; comments and the note are optional.
    fn send_label(&self, state: &Draft) -> String {
        let said = !state.pins.is_empty() || state.noted;
        match (self.spec.pick, state.chosen) {
            (true, Some(i)) => trf(if said { "Approve {name} with comments" } else { "Approve {name}" }, &[("name", &letter(i))]),
            (true, None) => tr("Choose one to approve").to_owned(),
            (false, _) => tr(if said { "Send comments" } else { "Approve" }).to_owned(),
        }
    }

    /// The count and the buttons; `id` keeps the card's and the full screen dialog's buttons apart.
    fn actions(&self, draft: &Entity<Draft>, submit: Submit, id: &str, cx: &App) -> AnyElement {
        let p = self.palette;
        let scale = self.scale;
        let state = draft.read(cx);
        let enabled = self.enabled(state, cx);
        let count = state.pins.len();
        let need_pick = self.spec.pick && state.chosen.is_none();
        let button = |name: &str| Button::new(SharedString::from(format!("{id}content-review-{name}"))).cursor_pointer().small();
        let confirm = |on: bool| {
            let draft = draft.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| draft.update(cx, |d, cx| {
                d.confirming = on;
                cx.notify();
            })
        };
        let buttons = if state.confirming {
            let submit = submit.clone();
            row()
                .child(button("keep").ghost().label(tr("Keep reviewing")).on_click(confirm(false)))
                .child(button("drop").ghost().text_color(p.red).label(tr("Cancel review")).disabled(!enabled)
                    .on_click(move |_, _, cx| submit(false, cx)))
        } else {
            row()
                .child(button("cancel").ghost().label(tr("Cancel")).disabled(!enabled).on_click(confirm(true)))
                .child(button("send").primary().label(self.send_label(state)).disabled(!enabled || need_pick)
                    .on_click(move |_, _, cx| submit(true, cx)))
        };
        row()
            .justify_between()
            .child(muted(p, if state.waiting.is_some() {
                tr("Sending…").to_owned()
            } else {
                trf(if count == 1 { "{n} comment" } else { "{n} comments" }, &[("n", &count)])
            }).text_size(scale.reading_size(TypeRole::Meta)))
            .child(buttons)
            .into_any_element()
    }

    /// Steps, a letter per candidate (the chosen one filled, the shown one ringed) and the position.
    /// Plain divs, so a click leaves focus on the slide and the arrow keys keep paging.
    fn nav(&self, draft: &Entity<Draft>, state: &Draft, id: &str) -> Option<AnyElement> {
        let n = state.candidates.len();
        if n < 2 {
            return None;
        }
        let p = self.palette;
        let scale = self.scale;
        let cell = |name: String| div().id(SharedString::from(format!("{id}content-nav:{name}"))).flex_none().h(px(28.)).min_w(px(28.))
            .flex().items_center().justify_center().rounded(px(7.));
        let step = |dir: isize, icon: IconName, label: &'static str| {
            let draft = draft.clone();
            let off = if dir < 0 { state.at == 0 } else { state.at + 1 >= n };
            cell(format!("step{dir}"))
                .role(Role::Button)
                .aria_label(tr(label))
                .text_color(if off { p.faint } else { p.ink })
                .child(crate::dock::chrome_icon(icon).size(px(14.)))
                .when(!off, |el| el.cursor_pointer().hover(|el| el.bg(p.soft)).on_click(move |_, _, cx| draft.update(cx, |d, cx| d.page(dir, cx))))
        };
        let tabs = state.candidates.iter().enumerate().map(|(i, _)| {
            let draft = draft.clone();
            let (current, chosen) = (i == state.at, state.chosen == Some(i));
            cell(format!("tab{i}"))
                .px(px(6.))
                .role(Role::Tab)
                .aria_label(if chosen { trf("{name}, chosen", &[("name", &letter(i))]) } else { letter(i).to_string() })
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(scale.reading_size(TypeRole::Meta))
                .border_1()
                .map(|el| match (chosen, current) {
                    (true, _) => el.bg(p.accent).text_color(p.bg).border_color(if current { p.ink } else { p.accent }),
                    (false, true) => el.bg(p.soft).text_color(p.ink).border_color(p.ink),
                    (false, false) => el.text_color(p.muted).border_color(p.line).hover(|el| el.bg(p.soft).text_color(p.ink)),
                })
                .child(letter(i).to_string())
                .on_click(move |_, _, cx| draft.update(cx, |d, cx| d.go(i, cx)))
        });
        Some(
            row()
                .gap(px(4.))
                .child(step(-1, IconName::ChevronLeft, "Previous"))
                .child(row().id(SharedString::from(format!("{id}content-nav-tabs"))).gap(px(4.)).role(Role::TabList).aria_label(tr("Candidates")).children(tabs))
                .child(step(1, IconName::ChevronRight, "Next"))
                .child(div().flex_1())
                .child(div().font_family(CODE_FONT).text_color(p.muted).text_size(scale.reading_size(TypeRole::Meta))
                    .child(format!("{} / {n}", state.at + 1)))
                .into_any_element(),
        )
    }

    /// The caption under a slide: letter, title, revision, full screen and the Choose button.
    fn caption(&self, draft: &Entity<Draft>, state: &Draft, i: usize, read_only: bool, submit: Option<Submit>, id: &str) -> AnyElement {
        let p = self.palette;
        let c = &state.candidates[i];
        let chosen = state.chosen == Some(i);
        let pick = self.spec.pick;
        let choose = (pick && !read_only).then(|| {
            let draft = draft.clone();
            Button::new(SharedString::from(format!("{id}content-review-pick"))).cursor_pointer()
                .when(chosen, |b| b.primary().icon(IconName::Check)).when(!chosen, |b| b.outline())
                .label(if chosen { tr("Chosen").to_owned() } else { trf("Choose {name}", &[("name", &letter(i))]) })
                .on_click(move |_, _, cx| draft.update(cx, |d, cx| {
                    d.chosen = if d.chosen == Some(i) { None } else { Some(i) };
                    cx.notify();
                }))
        });
        let expand = (!state.full && id.is_empty()).then(|| {
            let (card, draft) = (self.clone(), draft.clone());
            let button = Button::new(SharedString::from(format!("{id}content-review-full"))).cursor_pointer().small().ghost()
                .icon(IconName::Maximize).accessibility_label(tr("Full screen"))
                .on_click(move |_, window, cx| card.open_full(&draft, read_only, submit.clone(), window, cx));
            crate::theme::tooltip::Tip::new("content-review-full-tip", tr("Full screen"), button)
        });
        row()
            .px(px(10.))
            .py(px(6.))
            .border_t_1()
            .border_color(p.line)
            .text_size(self.scale.reading_size(TypeRole::Meta))
            .child(div().size(px(20.)).flex_none().rounded(px(6.)).bg(if chosen { p.accent } else { p.soft })
                .text_color(if chosen { p.bg } else { p.ink }).flex().items_center().justify_center()
                .font_weight(FontWeight::SEMIBOLD).child(letter(i).to_string()))
            .child(div().flex_1().min_w_0().truncate().child(asset_title(c)))
            .child(div().font_family(CODE_FONT).text_color(p.muted).child(format!("r{}", c.revision)))
            .children(expand)
            .when(pick && read_only && chosen, |el| el.child(div().text_color(p.accent_text).child(tr("Chosen"))))
            .children(choose)
            .into_any_element()
    }

    // The slide on screen (one candidate, its steps above it), then the numbered pins.
    fn body(&self, draft: &Entity<Draft>, read_only: bool, note: Option<String>, submit: Option<Submit>, cx: &App) -> AnyElement {
        let p = self.palette;
        let scale = self.scale;
        let state = draft.read(cx);
        let slide = (!state.candidates.is_empty()).then(|| {
            let i = state.at.min(state.candidates.len() - 1);
            let chosen = state.chosen == Some(i);
            let (keys, handle) = (draft.clone(), state.keys.clone());
            div()
                .id("content-slide")
                .track_focus(&state.keys)
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    // Exact focus: a field, the video player or a button inside handles its own keys.
                    if key.modifiers.control || key.modifiers.platform || key.modifiers.alt || !handle.is_focused(window) {
                        return;
                    }
                    let step = match key.key.as_str() {
                        "left" => -1,
                        "right" => 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    keys.update(cx, |d, cx| d.page(step, cx));
                })
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(self.nav(draft, state, ""))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if chosen { p.accent } else { p.line })
                        .overflow_hidden()
                        .child(self.stage(draft, state, i, read_only))
                        .child(self.caption(draft, state, i, read_only, submit, "")),
                )
        });
        let pins = (!state.pins.is_empty() || note.is_some()).then(|| {
            div().flex().flex_col().gap(px(6.)).children(state.pins.iter().enumerate().map(|(n, pin)| {
                let place = format!("{} · {}", letter(pin.candidate), pin.anchors.iter().map(anchor_text).collect::<Vec<_>>().join(" · "));
                let text = match &pin.text {
                    PinText::Input(input) if !read_only && !state.full => div().flex_1().min_w_0().child(Input::new(input)).into_any_element(),
                    PinText::Input(input) => div().flex_1().min_w_0().child(input.read(cx).value().to_string()).into_any_element(),
                    PinText::Fixed(text) => div().flex_1().min_w_0().child(text.clone()).into_any_element(),
                };
                let remove = (!read_only).then(|| {
                    let draft = draft.clone();
                    let id = pin.id.clone();
                    Button::new(SharedString::from(format!("content-pin-remove:{}", pin.id))).cursor_pointer().xsmall().ghost()
                        .icon(IconName::Close).tooltip(tr("Remove")).accessibility_label(tr("Remove"))
                        .on_click(move |_, _, cx| draft.update(cx, |d, cx| {
                            d.pins.retain(|pin| pin.id != id);
                            cx.notify();
                        }))
                });
                let go = {
                    let draft = draft.clone();
                    let i = pin.candidate;
                    move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| draft.update(cx, |d, cx| d.go(i, cx))
                };
                row()
                    .child(number(p, n + 1))
                    .child(div().id(SharedString::from(format!("content-pin-place:{}", pin.id))).flex_none().max_w(px(260.)).truncate()
                        .font_family(CODE_FONT).text_color(p.muted).text_size(scale.reading_size(TypeRole::Meta))
                        .cursor_pointer().hover(|el| el.text_color(p.ink)).on_click(go).child(place))
                    .child(text)
                    .children(remove)
            })).children(note.map(|note| div().pl(px(28.)).text_color(p.muted).child(note)))
        });
        let compare = match state.candidates.as_slice() {
            [a, b] if !read_only => {
                let sources = [a, b].map(media::Source::revision);
                sources.iter().all(|source| source.kind == media::Kind::Image).then(|| {
                    let sinks = [0, 1].map(|i| Draft::anchor_sink(draft, i));
                    let names = [a, b].map(|candidate| asset_title(candidate).into());
                    let desktop = self.desktop.clone();
                    let button = Button::new("review-compare").small().ghost().cursor_pointer()
                        .icon(crate::theme::tooltip::media_icon(IconName::SquareSplitHorizontal))
                        .accessibility_label(tr("Compare images"))
                        .on_click(move |_, window, cx| {
                            let inputs = sources.each_ref().map(|source| source.image(&desktop, cx));
                            compare::open(inputs, names.clone(), desktop.clone(), p, Some(sinks.clone()), None, window, cx);
                        });
                    crate::theme::tooltip::Tip::new("review-compare-tip", tr("Compare images"), button)
                })
            }
            _ => None,
        };
        div().flex().flex_col().gap(px(12.)).children(slide).children(compare).children(pins).into_any_element()
    }

    fn stage(&self, draft: &Entity<Draft>, state: &Draft, i: usize, read_only: bool) -> AnyElement {
        let candidate = &state.candidates[i];
        let source = media::Source::revision(candidate);
        if source.kind == media::Kind::Image {
            return match &state.images[i] {
                ImageStage::Ready(image, aspect) => picture_stage(draft, state, i, *aspect, image.clone(), read_only, self.palette, state.bounds[i].clone(), None),
                stage => self.image_wait(stage),
            };
        }
        media::Media {
            key: format!("review:{}:{}:{i}", self.key, candidate.revision).into(),
            source,
            title: asset_title(candidate).into(),
            desktop: self.desktop.clone(),
            palette: self.palette,
            anchor_target: if read_only { AnchorTarget::Disabled } else { AnchorTarget::Sink(Draft::anchor_sink(draft, i)) },
            marks: state.pins.iter().enumerate().filter(|(_, pin)| pin.candidate == i)
                .map(|(n, pin)| (n + 1, pin.anchors.clone())).collect(),
        }.into_any_element()
    }

    fn image_wait(&self, stage: &ImageStage) -> AnyElement {
        div().w_full().aspect_ratio(16. / 9.).bg(self.palette.soft)
            .flex().items_center().justify_center().text_color(self.palette.muted)
            .child(tr(if matches!(stage, ImageStage::Failed) { "The images could not be loaded." } else { "Loading images…" }))
            .into_any_element()
    }

    /// Full screen for the whole card: the slide large, and under it the steps, Choose, the comments, the note and
    /// the send row, so nothing needs the card behind it.
    fn open_full(&self, draft: &Entity<Draft>, read_only: bool, submit: Option<Submit>, window: &mut Window, cx: &mut App) {
        let p = self.palette;
        let card = self.clone();
        // Its own bounds, so a pin dropped in full screen is measured against the big picture.
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let body_draft = draft.clone();
        let body_card = card.clone();
        let body = move |stage: FocusStage, _: &mut Window, cx: &mut App| {
            let state = body_draft.read(cx);
            let Some(c) = state.candidates.get(state.at) else { return div().into_any_element() };
            let i = state.at;
            let room = stage.size;
            let source = media::Source::revision(c);
            let inner = match (source.kind, &state.images[i]) {
                (media::Kind::Image, ImageStage::Ready(image, aspect)) => {
                    let width = room.width.min(room.height * *aspect);
                    picture_stage(&body_draft, state, i, *aspect, image.clone(), read_only, p, bounds.clone(), Some(width))
                }
                (media::Kind::Image, stage) => div().w(px(480.)).child(body_card.image_wait(stage)).into_any_element(),
                (kind, _) => {
                    let aspect = match (c.width, c.height) {
                        (Some(w), Some(h)) if w > 0. && h > 0. => (w / h) as f32,
                        _ => 16. / 9.,
                    };
                    // The player's controls sit under the picture, so the picture gets the height less theirs.
                    let width = if kind == media::Kind::Audio { room.width.min(px(760.)) } else { room.width.min((room.height - px(72.)).max(px(120.)) * aspect) };
                    div().w(width).child(media::Media {
                        key: format!("review-full:{}:{}:{i}", body_card.key, c.revision).into(),
                        source,
                        title: asset_title(c).into(),
                        desktop: body_card.desktop.clone(),
                        palette: p,
                        anchor_target: if read_only { AnchorTarget::Disabled } else { AnchorTarget::Sink(Draft::anchor_sink(&body_draft, i)) },
                        marks: state.pins.iter().enumerate().filter(|(_, pin)| pin.candidate == i)
                            .map(|(n, pin)| (n + 1, pin.anchors.clone())).collect(),
                    }).into_any_element()
                }
            };
            div().size_full().flex().items_center().justify_center().child(inner).into_any_element()
        };
        let (footer, closing) = (draft.clone(), draft.clone());
        let full_keys = draft.update(cx, |d, cx| {
            d.full = true;
            cx.notify();
            d.full_keys.clone()
        });
        open_focus(
            FocusOverlay::new(self.spec.title.clone(), p, FocusMode::Fill, body)
                // A pin dropped here focuses its comment field, so the fields live in this dialog.
                .footer(move |_, cx| card.full_footer(&footer, read_only, submit.clone(), cx))
                .on_close(move |_, cx| closing.update(cx, |d, cx| {
                    d.full = false;
                    cx.notify();
                })),
            window,
            cx,
        );
        window.focus(&full_keys, cx);
    }

    /// The full screen dialog's controls, keyed like the card's but apart from them.
    fn full_footer(&self, draft: &Entity<Draft>, read_only: bool, submit: Option<Submit>, cx: &App) -> AnyElement {
        let p = self.palette;
        let state = draft.read(cx);
        let i = state.at.min(state.candidates.len().saturating_sub(1));
        let (keys, handle) = (draft.clone(), state.full_keys.clone());
        let pins = state.pins.iter().enumerate().filter(|(_, pin)| pin.candidate == i).map(|(n, pin)| {
            let place = pin.anchors.iter().map(anchor_text).collect::<Vec<_>>().join(" · ");
            let text = match &pin.text {
                PinText::Input(input) if !read_only => div().flex_1().min_w_0().child(Input::new(input)).into_any_element(),
                PinText::Input(input) => div().flex_1().min_w_0().child(input.read(cx).value().to_string()).into_any_element(),
                PinText::Fixed(text) => div().flex_1().min_w_0().child(text.clone()).into_any_element(),
            };
            row()
                .child(number(p, n + 1))
                .child(div().flex_none().max_w(px(260.)).truncate().font_family(CODE_FONT).text_color(p.muted).child(place))
                .child(text)
        });
        let live = submit.filter(|_| !read_only);
        div()
            .id("content-review-full-controls")
            .track_focus(&state.full_keys)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.control || key.modifiers.platform || key.modifiers.alt || !handle.is_focused(window) {
                    return;
                }
                let step = match key.key.as_str() {
                    "left" => -1,
                    "right" => 1,
                    _ => return,
                };
                cx.stop_propagation();
                keys.update(cx, |d, cx| d.page(step, cx));
            })
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(20.))
            .pb(px(12.))
            .children(self.nav(draft, state, "full-"))
            .children((!state.candidates.is_empty()).then(|| self.caption(draft, state, i, read_only, None, "full-")))
            .children(pins)
            .when_some(live, |el, submit| {
                el.child(Textarea::new(&state.note).small().disabled(state.waiting.is_some()))
                    .children(state.problem.clone().map(|text| div().text_color(p.red).child(text)))
                    .child(self.actions(draft, submit, "full-", cx))
            })
            .into_any_element()
    }
}

/// One review picture with its pins; a press drops a point, a drag a region. `width` fixes the size in full screen.
#[allow(clippy::too_many_arguments)]
fn picture_stage(
    draft: &Entity<Draft>,
    state: &Draft,
    i: usize,
    aspect: f32,
    image: Arc<RenderImage>,
    read_only: bool,
    p: Palette,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    width: Option<Pixels>,
) -> AnyElement {
        let marks = state.pins.iter().enumerate().filter(|(_, pin)| pin.candidate == i).flat_map(|(n, pin)| pin.anchors.iter().filter_map(move |a| match a {
            ReviewAnchor::Point { x, y, w: Some(w), h: Some(h) } => Some(
                div().absolute().left(relative(*x as f32)).top(relative(*y as f32)).w(relative(*w as f32)).h(relative(*h as f32))
                    .border_2().border_color(p.accent).rounded(px(3.)).bg(p.accent.opacity(0.12))
                    .child(number(p, n + 1).absolute().top(px(-10.)).left(px(-10.))),
            ),
            ReviewAnchor::Point { x, y, .. } => Some(
                div().absolute().left(relative(*x as f32)).top(relative(*y as f32)).child(number(p, n + 1).ml(px(-10.)).mt(px(-10.))),
            ),
            _ => None,
        })).collect::<Vec<_>>();
        let rubber = state.drag.as_ref().filter(|d| Rc::ptr_eq(&d.bounds, &bounds) && far(d.start, d.now)).map(|d| {
            let (a, b) = (norm(bounds.get(), d.start), norm(bounds.get(), d.now));
            div().absolute().left(relative(a.0.min(b.0) as f32)).top(relative(a.1.min(b.1) as f32))
                .w(relative((a.0 - b.0).abs() as f32)).h(relative((a.1 - b.1).abs() as f32))
                .border_1().border_color(p.accent).bg(p.accent.opacity(0.18))
        });
        let measure = bounds.clone();
        let press = bounds.clone();
        let el = div()
            .id(SharedString::from(format!("content-stage:{i}:{}", width.is_some())))
            .relative()
            .when_some(width, |el, width| el.w(width).flex_none())
            .when(width.is_none(), |el| el.w_full())
            .aspect_ratio(aspect)
            .bg(p.soft)
            .child(div().absolute().inset_0().child(img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Fill)))
            .child(canvas(move |b, _, _| measure.set(b), |_, (), _, _| {}).absolute().inset_0())
            .children(marks)
            .children(rubber);
        if read_only {
            return el.into_any_element();
        }
        let (down, moving, up, out) = (draft.clone(), draft.clone(), draft.clone(), draft.clone());
        el.cursor(gpui::CursorStyle::Crosshair)
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                down.update(cx, |d, cx| d.press(i, e.position, press.clone(), cx))
            })
            .on_mouse_move(move |e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    moving.update(cx, |d, cx| d.drag_to(i, e.position, cx));
                }
            })
            .on_mouse_up(MouseButton::Left, move |e: &MouseUpEvent, window, cx| up.update(cx, |d, cx| d.release(i, e.position, window, cx)))
            .on_mouse_up_out(MouseButton::Left, move |e: &MouseUpEvent, window, cx| out.update(cx, |d, cx| d.release(i, e.position, window, cx)))
            .into_any_element()
}

fn number(p: Palette, n: usize) -> gpui::Div {
    div().size(px(20.)).flex_none().rounded_full().bg(p.accent).text_color(p.bg).text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD).flex().items_center().justify_center().child(n.to_string())
}
