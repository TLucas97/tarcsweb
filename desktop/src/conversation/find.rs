use crate::i18n::{tr, trf};
use crate::{
    protocol::{ClientMessage, ExplainTurn, FindHit, ServerMessage},
    shell::{CloseConversationFind, Desktop, Interrupt},
    theme::TypeRole,
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, AssetSource as _, Bounds, ClipboardItem,
    Context, Entity, HighlightStyle, InteractiveElement, IntoElement, ListOffset, MouseButton, MouseDownEvent,
    MouseUpEvent, ParentElement, Pixels, Point, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Task, Window, anchored, deferred, div, point,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    text::{RangeHighlight, TextView, TextViewState},
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

gpui_kit_assets::icon_assets!(SelectionAssets, [CircleQuestionMark, Check, Copy, Send]);

#[derive(Default)]
pub(crate) struct ConversationFind {
    input: Option<Entity<InputState>>,
    query: SharedString,
    matches: Vec<FindHit>,
    selected: usize,
    more: bool,
    status: Option<&'static str>,
    load_target: Option<String>,
    debounce: Option<Task<()>>,
    reveal: usize,
    last_request: Option<Instant>,
    recounting: bool,
    source_selection: Option<gpui::WeakEntity<TextViewState>>,
    restore_focus: Option<gpui::FocusHandle>,
    // The match line last parked, so the probe and Kit's reveal handler scroll once per frame.
    parked: Option<gpui::Bounds<gpui::Pixels>>,
    pub(super) block_reveal: Option<usize>,
    awaiting: Option<usize>,
    fallback: Option<Task<()>>,
    // The selected reply's text bounds and the match's share of its text, for matches Kit reveals as a block.
    probe: Option<(gpui::Bounds<gpui::Pixels>, f32)>,
    selection: TranscriptSelection,
    explain: Option<ExplainPanel>,
}

#[derive(Default)]
struct TranscriptSelection {
    start: Option<Point<Pixels>>,
    // Click count of the last release: a double or triple click selects without a drag.
    clicks: usize,
    // The card or block frame the press landed in, set by `note_card_press`.
    card: Option<std::rc::Weak<std::cell::Cell<Bounds<Pixels>>>>,
    reading: Option<ReadingDrag>,
    code: Option<CodeSelection>,
    spot: Option<SelectionSpot>,
    note: Option<Entity<TextareaState>>,
    status: Option<&'static str>,
    timer: Option<Task<()>>,
}

// What the selection bar follows: the reply's text view or a card frame, with its origin when the bar was placed.
enum SpotAnchor {
    Text(gpui::WeakEntity<TextViewState>, Point<Pixels>),
    Card(std::rc::Weak<std::cell::Cell<Bounds<Pixels>>>, Point<Pixels>),
}

struct ReadingDrag {
    leaves: Entity<super::reading::ReadingLeaves>,
    anchor: usize,
    range: Option<Range<usize>>,
}

type CodeSelection = Box<dyn Fn(&Window) -> Option<SelectionSpot>>;

pub(super) struct SelectionSpot {
    pub(super) text: String,
    pub(super) quote: String,
    start_top: Pixels,
    end: Point<Pixels>,
    anchor: Option<SpotAnchor>,
}

impl SelectionSpot {
    pub(super) fn code(raw: &str, lang: &str, first: Bounds<Pixels>, last: Bounds<Pixels>) -> Self {
        let fence = if raw.contains("```") { "~~~" } else { "```" };
        let lang = if lang == "text" { "" } else { lang };
        Self {
            text: raw.trim().to_owned(),
            quote: format!(
                "{fence}{lang}\n{}\n{fence}",
                raw.trim_start_matches('\n').trim_end()
            ),
            start_top: first.top(),
            end: last.bottom_right(),
            anchor: None,
        }
    }

    fn text(raw: &str, start: Point<Pixels>, end: Point<Pixels>, anchor: Option<SpotAnchor>) -> Self {
        let quote = raw
            .trim()
            .lines()
            .map(|line| if line.trim().is_empty() { ">".to_owned() } else { format!("> {}", line.trim_end()) })
            .collect::<Vec<_>>()
            .join("\n");
        Self { text: raw.trim().to_owned(), quote, start_top: start.y, end, anchor }
    }
}

struct ExplainPanel {
    session: String,
    thread: String,
    excerpt: String,
    deep: bool,
    turns: Vec<ExplainTurn>,
    drawings: std::collections::HashMap<usize, std::sync::Arc<gpui::Image>>,
    pending: Option<String>,
    error: Option<String>,
    input: Entity<InputState>,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy)]
enum SelectionAction {
    Explain,
    Copy,
    Attach,
    WithText,
}

impl ConversationFind {
    fn count(&self) -> usize {
        self.matches.iter().map(|hit| hit.n as usize).sum()
    }

    fn current(&self) -> Option<(&str, usize)> {
        let mut occurrence = self.selected;
        for hit in &self.matches {
            let n = hit.n as usize;
            if occurrence < n {
                return Some((&hit.id, occurrence));
            }
            occurrence -= n;
        }
        None
    }

    pub(super) fn park(&mut self, line: gpui::Bounds<gpui::Pixels>) -> bool {
        self.parked.replace(line) != Some(line)
    }

    pub(super) fn text_mark(&self, id: &str) -> Option<TextMark> {
        if self.input.is_none() || self.query.is_empty() {
            return None;
        }
        let selected = self
            .current()
            .filter(|(row, _)| *row == id)
            .map(|(_, at)| at);
        Some(TextMark::Find {
            query: self.query.clone(),
            selected,
            reveal: selected.map(|_| self.reveal),
        })
    }

    pub(super) fn marked_text(
        &self,
        id: &str,
        text: SharedString,
        palette: crate::theme::Palette,
    ) -> StyledText {
        self.marked_text_with(id, text, palette, Vec::new(), &mut 0)
    }

    pub(crate) fn marked_text_with(
        &self,
        id: &str,
        text: SharedString,
        palette: crate::theme::Palette,
        mut styles: Vec<(Range<usize>, HighlightStyle)>,
        occurrence: &mut usize,
    ) -> StyledText {
        let Some(TextMark::Find {
            query, selected, ..
        }) = self.text_mark(id)
        else {
            return StyledText::new(text).with_highlights(styles);
        };
        let coral = palette
            .appearance
            .color("--coral")
            .unwrap_or(palette.accent);
        let mut matches = matching_ranges(&text, &query);
        let active = selected.and_then(|selected| selected.checked_sub(*occurrence));
        *occurrence += matches.len();
        if matches.is_empty() {
            return StyledText::new(text).with_highlights(styles);
        }
        let accent = palette
            .appearance
            .color("--accent-solid")
            .unwrap_or(palette.accent);
        let on_accent = palette
            .appearance
            .color("--on-accent")
            .unwrap_or(palette.on_fill);
        let mut edges = vec![0, text.len()];
        edges.extend(styles.iter().flat_map(|(r, _)| [r.start, r.end]));
        edges.extend(matches.iter().flat_map(|r| [r.start, r.end]));
        edges.sort_unstable();
        edges.dedup();
        let mut next_style = styles.drain(..).peekable();
        let mut next_match = matches.drain(..).enumerate().peekable();
        let highlights = edges
            .windows(2)
            .filter_map(|edge| {
                let [start, end] = [edge[0], edge[1]];
                if next_style.peek().is_some_and(|(r, _)| r.end <= start) {
                    next_style.next();
                }
                if next_match.peek().is_some_and(|(_, r)| r.end <= start) {
                    next_match.next();
                }
                let base = next_style
                    .peek()
                    .filter(|(r, _)| r.contains(&start))
                    .map(|(_, style)| *style);
                let hit = next_match.peek().filter(|(_, r)| r.contains(&start));
                match hit {
                    Some((i, _)) => {
                        let current = active == Some(*i);
                        Some((
                            start..end,
                            base.unwrap_or_default().highlight(HighlightStyle {
                                background_color: Some(if current {
                                    accent
                                } else {
                                    coral.opacity(0.26)
                                }),
                                color: current.then_some(on_accent),
                                ..Default::default()
                            }),
                        ))
                    }
                    None => base.map(|style| (start..end, style)),
                }
            })
            .collect::<Vec<_>>();
        StyledText::new(text).with_highlights(highlights)
    }
}

impl Desktop {
    pub(crate) fn reset_transcript_selection(&mut self) {
        self.conversation_find.selection = TranscriptSelection::default();
        self.conversation_find.source_selection = None;
    }

    // A press in a card or block frame starts a transcript selection; a reply's text surface, an outer element, claims it after.
    pub(crate) fn note_card_press(
        position: Point<Pixels>,
        card: std::rc::Weak<std::cell::Cell<Bounds<Pixels>>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(desktop) = window
            .root::<gpui_component::Root>()
            .flatten()
            .and_then(|root| root.read(cx).view().clone().downcast::<Desktop>().ok())
        else {
            return;
        };
        desktop.update(cx, |app, _| {
            app.conversation_find.source_selection = None;
            app.conversation_find.selection.start = Some(position);
            // Nested frames bubble outward; the innermost one, reached first, is the card that holds the text.
            app.conversation_find.selection.card.get_or_insert(card);
        });
    }

    fn ask_explain(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.conversation_find.explain.as_ref() else {
            return;
        };
        let input = panel.input.clone();
        let scroll = panel.scroll.clone();
        let sent = self.request(ClientMessage::Explain {
            session_id: panel.session.clone(),
            thread: panel.thread.clone(),
            excerpt: panel.excerpt.clone(),
            turns: panel.turns.clone(),
            question: question.clone(),
            deep: Some(panel.deep),
        });
        if let Some(panel) = self.conversation_find.explain.as_mut() {
            panel.pending = sent.then_some(question);
            panel.error = (!sent).then(|| "Not connected".into());
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        Self::scroll_explain(scroll, window);
        cx.notify();
    }

    fn submit_explain(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) {
        if !question.is_empty()
            && self
                .conversation_find
                .explain
                .as_ref()
                .is_some_and(|panel| panel.pending.is_none() && self.is_selected(&panel.session))
        {
            self.ask_explain(question, window, cx);
        }
    }

    fn retry_deep_explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.conversation_find.explain.as_mut() {
            let question = panel
                .turns
                .pop()
                .map_or_else(String::new, |turn| turn.question);
            panel.drawings.remove(&panel.turns.len());
            panel.thread = format!("{:032x}", rand::random::<u128>());
            panel.deep = true;
            self.ask_explain(question, window, cx);
        }
    }

    fn scroll_explain(scroll: ScrollHandle, window: &mut Window) {
        window.on_next_frame(move |window, _| {
            scroll.set_offset(point(px(0.), -scroll.max_offset().y));
            window.refresh();
        });
    }

    pub(crate) fn observe_explain(
        &mut self,
        message: &ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (session, thread, index) = match message {
            ServerMessage::ExplainAnswer {
                session_id,
                thread,
                index,
                ..
            }
            | ServerMessage::ExplainDrawing {
                session_id,
                thread,
                index,
                ..
            }
            | ServerMessage::ExplainError {
                session_id,
                thread,
                index,
                ..
            } => (session_id, thread, *index),
            _ => return false,
        };
        let selected = self.is_selected(session);
        let Some(panel) = self
            .conversation_find
            .explain
            .as_mut()
            .filter(|p| &p.session == session && &p.thread == thread)
        else {
            return true;
        };
        let next = index == panel.turns.len() as f64;
        match message {
            ServerMessage::ExplainAnswer { text, .. } if next => {
                if let Some(question) = panel.pending.take() {
                    panel.turns.push(ExplainTurn {
                        question,
                        text: text.clone(),
                    });
                    if selected {
                        panel.input.update(cx, |input, cx| input.focus(window, cx));
                    }
                }
            }
            ServerMessage::ExplainDrawing { svg, .. }
                if index >= 0. && index.fract() == 0. && index < panel.turns.len() as f64 =>
            {
                panel.drawings.insert(
                    index as usize,
                    std::sync::Arc::new(gpui::Image::from_bytes(
                        gpui::ImageFormat::Svg,
                        svg.as_bytes().to_vec(),
                    )),
                );
            }
            ServerMessage::ExplainError { error, .. } if next => {
                panel.pending = None;
                panel.error = Some(error.clone());
            }
            _ => return true,
        }
        Self::scroll_explain(panel.scroll.clone(), window);
        cx.notify();
        true
    }

    pub(crate) fn explain_disconnected(&mut self) {
        if let Some(panel) = self.conversation_find.explain.as_mut()
            && panel.pending.take().is_some()
        {
            panel.error = Some("Not connected".into());
        }
    }

    fn render_explain_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self
            .conversation_find
            .explain
            .as_ref()
            .filter(|p| self.is_selected(&p.session))?;
        let p = self.palette;
        let viewport = window.viewport_size();
        let side = (viewport.width * 0.24).clamp(px(320.), px(460.));
        let available = (viewport.width - side - px(48.)).max(px(0.));
        let width = available.min((available - px(920.)).clamp(px(380.), px(480.)));
        let composer = self.composer_triggers.layout_height();
        let height = (viewport.height - composer - px(100.)).max(px(104.));
        let deep_ok = self
            .store
            .selected()
            .is_none_or(|session| session.caps.deep_explain);
        let loading = panel.pending.is_some();
        let mut excerpt: String = panel.excerpt.chars().take(240).collect();
        if excerpt.len() < panel.excerpt.len() {
            excerpt.push('…');
        }
        let ui = self.text_scale.size(TypeRole::Ui);
        let mut body = div()
            .id("explain-scroll")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&panel.scroll)
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(16.))
            .pb(px(8.))
            .child(
                div()
                    .border_l_2()
                    .border_color(p.line)
                    .pl(px(12.))
                    .py(px(2.))
                    .text_color(p.muted)
                    .text_size(ui)
                    .child(excerpt),
            );
        let question_bubble = |text: &str| {
            div()
                .self_end()
                .max_w(gpui::relative(0.85))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(10.))
                .bg(p.soft)
                .child(text.to_owned())
        };
        let scale = self.text_scale.shell_ratio();
        for (index, turn) in panel.turns.iter().enumerate() {
            let result: String = turn.text.chars().take(10_000).collect();
            body = body.child(
                div()
                    .id(("explain-turn", index))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children((!turn.question.is_empty()).then(|| question_bubble(&turn.question)))
                    .child(super::markdown_view("explain-markdown", result, p, scale))
                    .children(panel.drawings.get(&index).map(|drawing| {
                        let drawing = drawing.clone();
                        let desktop = cx.weak_entity();
                        super::images::ViewerTrigger(
                            ("explain-drawing", index).into(),
                            super::action("explain-drawing", "Open explanation drawing")
                            .w_full()
                            .h_auto()
                            .child(
                                gpui::img(drawing.clone())
                                    .w_full()
                                    .max_h(px(280.))
                                    .rounded(px(8.)),
                            )
                            .on_click(move |_, window, cx| {
                                super::images::open_drawing(drawing.clone(), desktop.clone(), window, cx);
                            }),
                        )
                    })),
            );
        }
        if let Some(question) = &panel.pending {
            body = body
                .children((!question.is_empty()).then(|| question_bubble(question)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(p.muted)
                        .text_size(ui)
                        .child(tr("Thinking…"))
                        .child(div().text_size(self.text_scale.size(TypeRole::Meta)).child(
                            if panel.deep {
                                tr("whole conversation")
                            } else {
                                tr("recent messages")
                            },
                        )),
                );
        }
        if deep_ok && !loading && !panel.deep && (!panel.turns.is_empty() || panel.error.is_some())
        {
            body = body.child(
                Button::new("explain-deeper").cursor_pointer()
                    .ghost()
                    .label(tr("Not quite? Ask with the whole conversation"))
                    .on_click(cx.listener(|app, _, window, cx| app.retry_deep_explain(window, cx))),
            );
        }
        if let Some(error) = &panel.error {
            let error = if error == "Not connected" { tr("Not connected") } else { error };
            body = body.child(
                div()
                    .text_color(p.red)
                    .text_size(ui)
                    .child(trf("No answer: {error}", &[("error", &error)])),
            );
        }
        let input = panel.input.clone();
        let disabled = loading || input.read(cx).value().trim().is_empty();
        let surface = div()
            .id("explain-panel")
            .role(Role::Region)
            .aria_label(tr("Explain"))
            .occlude()
            .w(width)
            .max_h(height)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.surface)
            .text_size(self.text_scale.size(TypeRole::Body))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)),
                gpui::BoxShadow::new(px(0.), px(24.), p.ink.opacity(0.35))
                    .blur_radius(px(60.))
                    .spread_radius(px(-28.)),
            ])
            .capture_action(cx.listener(|app, _: &Interrupt, _, cx| {
                app.conversation_find.explain = None;
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pl(px(16.))
                    .pr(px(8.))
                    .text_size(ui)
                    .child(div().font_weight(gpui::FontWeight::BOLD).child(tr("Explain")))
                    .children(deep_ok.then(|| {
                        Button::new("explain-context").cursor_pointer()
                            .ghost()
                            .small()
                            .label(tr("Whole conversation"))
                            .selected(panel.deep)
                            .disabled(loading)
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(panel) = &mut app.conversation_find.explain {
                                    panel.deep = !panel.deep;
                                    cx.notify();
                                }
                            }))
                    }))
                    .child(
                        Button::new("explain-close").cursor_pointer()
                            .ghost()
                            .small()
                            .icon(gpui_component::IconName::Close)
                            .tooltip(tr("Close"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.conversation_find.explain = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .p(px(10.))
                    .border_t_1()
                    .border_color(p.soft)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .bg(p.soft)
                            .rounded(px(8.))
                            .child(Input::new(&input).appearance(false).disabled(loading)),
                    )
                    .child(
                        Button::new("explain-submit").cursor_pointer()
                            .primary()
                            .label(tr("Send"))
                            .disabled(disabled)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.submit_explain(
                                    input.read(cx).value().trim().to_owned(),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        let surface = if cx.reduce_motion() {
            surface.into_any_element()
        } else {
            surface
                .with_animation(
                    "explain-enter",
                    Animation::new(Duration::from_millis(180)).with_easing(crate::dock::css_out),
                    |surface, progress| {
                        surface
                            .relative()
                            .top(px(6. * (1. - progress)))
                            .opacity(progress)
                    },
                )
                .into_any_element()
        };
        Some(
            div()
                .absolute()
                .child(
                    deferred(
                        anchored()
                            .anchor(gpui::Anchor::BottomRight)
                            .position(point(
                                viewport.width - side - px(24.),
                                viewport.height - composer - px(24.),
                            ))
                            .child(surface),
                    )
                    .with_priority(2),
                )
                .into_any_element(),
        )
    }

    pub(super) fn set_code_selection(&mut self, selection: CodeSelection) {
        self.conversation_find.selection.code = Some(selection);
    }

    pub(super) fn refresh_transcript_selection(
        &mut self,
        release: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = &mut self.conversation_find.selection;
        if selection.status.is_some() || selection.note.is_some() {
            return;
        }
        if release.is_some() && selection.start.is_none() && selection.code.is_none() {
            return;
        }
        if let Some((reading, end)) = selection.reading.as_mut().zip(release)
            && let Some(cursor) = reading.leaves.read(cx).index_at(end)
            && cursor != reading.anchor
        {
            reading.range = Some(reading.anchor.min(cursor)..reading.anchor.max(cursor));
        }
        let delay = if release.is_some() { 0 } else { 150 };
        selection.timer = Some(cx.spawn_in(window, async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = app.update_in(cx, |app, window, cx| {
                let line = px(12. * app.text_scale.multiplier());
                let selection = &mut app.conversation_find.selection;
                let pressed = selection.start.take();
                let ends = pressed.zip(release).map(|(a, b)| {
                    let (first, last) = if a.y + line < b.y || (b.y + line >= a.y && a.x <= b.x) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    (first - point(px(0.), line), last + point(px(0.), line))
                });
                selection.spot = selection.code.as_ref().and_then(|pick| pick(window));
                // Text in blocks and cards lives in views of its own, which only the window's selection spans.
                // A plain click on a card control is no gesture, so it cannot bring the bar back.
                let dragged = pressed
                    .zip(release)
                    .is_some_and(|(a, b)| f32::from((a.x - b.x).abs() + (a.y - b.y).abs()) > 4.);
                let window_text = (ends.is_some() && (dragged || selection.clicks > 1))
                    .then(|| gpui_base::TextSelection::selected_text(window, cx))
                    .filter(|text| !text.trim().is_empty());
                let source = app.conversation_find.source_selection.clone();
                if selection.spot.is_none()
                    && let Some(source) = source.clone()
                    && let Some(entity) = source.upgrade()
                {
                    let view = entity.read(cx);
                    if (release.is_some() || view.focus_handle().is_focused(window))
                        && !view.is_selecting()
                    {
                        // The view alone serializes a block it crosses as its whole source, so a pointer
                        // selection reads the window's text, which walks into the block's own views.
                        let raw = selection
                            .reading
                            .as_ref()
                            .and_then(|reading| reading.range.clone())
                            .and_then(|range| view.rendered_text().as_str().get(range).map(str::to_owned))
                            .or_else(|| window_text.clone())
                            .unwrap_or_else(|| view.selected_text());
                        if !raw.trim().is_empty() {
                            let bounds = view.bounds();
                            let (start, end) = ends.unwrap_or((bounds.origin, bounds.bottom_right()));
                            let anchor = SpotAnchor::Text(source, bounds.origin);
                            selection.spot = Some(SelectionSpot::text(&raw, start, end, Some(anchor)));
                        }
                    }
                }
                if selection.spot.is_none()
                    && let Some((start, end)) = ends
                    && let Some(raw) = window_text
                {
                    // The bar follows the card the press landed in, else the reply around it, and never stays put.
                    let card = selection.card.as_ref().and_then(|card| Some(SpotAnchor::Card(card.clone(), card.upgrade()?.get().origin)));
                    let anchor = card.or_else(|| {
                        let origin = source.as_ref()?.upgrade()?.read(cx).bounds().origin;
                        Some(SpotAnchor::Text(source?, origin))
                    });
                    if anchor.is_some() {
                        selection.spot = Some(SelectionSpot::text(&raw, start, end, anchor));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn transcript_selection_action(
        &mut self,
        action: SelectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spot) = self.conversation_find.selection.spot.as_ref() else {
            return;
        };
        match action {
            SelectionAction::Explain => {
                let Some(session) = self.store.current.clone() else {
                    return;
                };
                let excerpt = spot.text.chars().take(4000).collect();
                let input =
                    cx.new(|cx| InputState::new(window, cx).placeholder(tr("Still unsure? Ask here")));
                cx.subscribe_in(
                    &input,
                    window,
                    |app, input, event: &InputEvent, window, cx| match event {
                        InputEvent::PressEnter { .. } => {
                            app.submit_explain(
                                input.read(cx).value().trim().to_owned(),
                                window,
                                cx,
                            );
                        }
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                )
                .detach();
                self.conversation_find.explain = Some(ExplainPanel {
                    session,
                    excerpt,
                    input,
                    thread: format!("{:032x}", rand::random::<u128>()),
                    deep: false,
                    turns: Vec::new(),
                    drawings: Default::default(),
                    pending: None,
                    error: None,
                    scroll: ScrollHandle::new(),
                });
                self.clear_transcript_selection(cx);
                self.conversation_find.selection = TranscriptSelection::default();
                self.ask_explain(String::new(), window, cx);
            }
            SelectionAction::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(spot.text.clone()));
                self.flash_transcript_selection("Copied", window, cx);
            }
            SelectionAction::Attach => {
                let quote = spot.quote.clone();
                if self.attach_transcript_quote(quote, None, window, cx) {
                    self.flash_transcript_selection("Attached", window, cx);
                }
            }
            SelectionAction::WithText => {
                let input = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 5)
                        .submit_on_enter(true)
                        .placeholder(tr("What do you want to ask about it?"))
                });
                cx.subscribe_in(
                    &input,
                    window,
                    |app, _, event: &InputEvent, window, cx| match event {
                        InputEvent::PressEnter { shift: false, .. } => {
                            app.submit_transcript_note(window, cx)
                        }
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                )
                .detach();
                self.clear_transcript_selection(cx);
                self.conversation_find.selection.note = Some(input.clone());
                input.update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }
        }
    }

    fn clear_transcript_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(source) = self.conversation_find.source_selection.as_ref() {
            let _ = source.update(cx, |view, cx| view.clear_selection(cx));
        }
        self.conversation_find.selection.code = None;
    }

    fn flash_transcript_selection(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_transcript_selection(cx);
        let selection = &mut self.conversation_find.selection;
        selection.status = Some(label);
        selection.timer = Some(cx.spawn_in(window, async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            let _ = app.update(cx, |app, cx| {
                app.conversation_find.selection = TranscriptSelection::default();
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn submit_transcript_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = &self.conversation_find.selection;
        if let Some((input, spot)) = selection.note.as_ref().zip(selection.spot.as_ref()) {
            let value = input.read(cx).value();
            if !value.trim().is_empty()
                && self.attach_transcript_quote(spot.quote.clone(), Some(value.trim()), window, cx)
            {
                self.conversation_find.selection = TranscriptSelection::default();
                cx.notify();
            }
        }
    }

    pub(crate) fn render_transcript_overlays(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if let Some(input) = &self.conversation_find.input {
            super::refresh_placeholder(input, tr("Find in conversation"), window, cx);
        }
        if let Some(panel) = &self.conversation_find.explain {
            super::refresh_placeholder(&panel.input, tr("Still unsure? Ask here"), window, cx);
        }
        if let Some(input) = &self.conversation_find.selection.note {
            super::refresh_placeholder(input, tr("What do you want to ask about it?"), window, cx);
        }
        let p = self.palette;
        let selection = &self.conversation_find.selection;
        let toolbar_bounds = std::rc::Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>));
        let weak = cx.weak_entity();
        let events = gpui::canvas(|_, _, _| (), {
            let toolbar_bounds = toolbar_bounds.clone();
            move |_, _, window, _| {
                window.on_mouse_event({
                    let weak = weak.clone();
                    let toolbar_bounds = toolbar_bounds.clone();
                    move |event: &MouseDownEvent, phase, _, cx| {
                        if phase.capture()
                            && !toolbar_bounds
                                .get()
                                .is_some_and(|bounds| bounds.contains(&event.position))
                        {
                            let _ = weak.update(cx, |app, cx| {
                                let selection = &mut app.conversation_find.selection;
                                selection.card = None;
                                if selection.spot.is_some()
                                    || selection.start.is_some()
                                    || selection.timer.is_some()
                                {
                                    *selection = TranscriptSelection::default();
                                    cx.notify();
                                }
                            });
                        }
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture()
                        && event.button == MouseButton::Left
                        && !toolbar_bounds
                            .get()
                            .is_some_and(|bounds| bounds.contains(&event.position))
                    {
                        let _ = weak.update(cx, |app, cx| {
                            app.conversation_find.selection.clicks = event.click_count;
                            app.refresh_transcript_selection(Some(event.position), window, cx)
                        });
                    }
                });
            }
        })
        .absolute()
        .size(px(0.));
        let mut overlays = vec![events.into_any_element()];
        if let Some(panel) = self.render_explain_panel(window, cx) {
            overlays.push(panel);
        }
        let Some(saved) = selection.spot.as_ref() else {
            return overlays;
        };
        let live_code = selection.code.as_ref().and_then(|pick| pick(window));
        let spot = live_code.as_ref().unwrap_or(saved);
        // The bar moves with what it was placed on and hides once that leaves the window.
        let delta = match &spot.anchor {
            Some(SpotAnchor::Text(source, origin)) => {
                let Some(source) = source.upgrade() else { return overlays };
                source.read(cx).bounds().origin - *origin
            }
            Some(SpotAnchor::Card(card, origin)) => {
                let Some(card) = card.upgrade() else { return overlays };
                card.get().origin - *origin
            }
            None => Point::default(),
        };
        let view = self.list.viewport_bounds();
        let end = spot.end + delta;
        let start = spot.start_top + delta.y;
        if end.y < view.top() || start > view.bottom() {
            return overlays;
        }
        let width = window.viewport_size().width;
        let below = end.y + px(8.);
        let top = if below + px(32.) < view.bottom() {
            below
        } else {
            view.top().max(start - px(40.))
        };
        let left = (end.x - px(230.)).min(width - px(468.)).max(px(8.));
        let mut bar = div()
            .id("transcript-selection")
            .relative()
            .occlude()
            .flex()
            .items_center()
            .h(px(30.))
            .px(px(3.))
            .rounded(px(9.))
            .role(Role::Toolbar)
            .aria_label(tr("Selected text"))
            .bg(p.fill)
            .text_color(p.on_fill)
            .text_size(self.text_scale.shell(14.))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(8.), p.ink.opacity(0.55))
                    .blur_radius(px(20.))
                    .spread_radius(px(-10.)),
            ])
            .child(
                gpui::canvas(
                    move |bounds, _, _| toolbar_bounds.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        if let Some(input) = &selection.note {
            let enabled = !input.read(cx).value().trim().is_empty() && self.can_write();
            bar =
                bar.role(Role::Group)
                    .aria_label(tr("Text to send with the attachment"))
                    .w((width - px(16.)).min(px(460.)))
                    .h_auto()
                    .min_h(px(38.))
                    .rounded(px(11.))
                    .pl(px(12.))
                    .pr(px(5.))
                    .py(px(5.))
                    .gap(px(4.))
                    .items_end()
                    .capture_action(cx.listener(|app, _: &Interrupt, _, cx| {
                        app.conversation_find.selection = TranscriptSelection::default();
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Textarea::new(input).appearance(false)),
                    )
                    .child(
                        Button::new("submit-transcript-note").cursor_pointer()
                            .label(tr("Attach"))
                            .disabled(!enabled)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.submit_transcript_note(window, cx)
                            })),
                    );
        } else {
            let status = selection.status;
            let writable = self.can_write();
            let ready = self
                .panel_ui
                .connect
                .as_ref()
                .is_none_or(|state| state.logged_in);
            for (index, (id, label, icon, action, enabled)) in [
                (
                    "explain-selection",
                    "Explain",
                    Some(gpui_kit_assets::IconName::CircleQuestionMark),
                    SelectionAction::Explain,
                    true,
                ),
                (
                    "copy-selection",
                    if status == Some("Copied") {
                        "Copied"
                    } else {
                        "Copy"
                    },
                    Some(if status == Some("Copied") {
                        gpui_kit_assets::IconName::Check
                    } else {
                        gpui_kit_assets::IconName::Copy
                    }),
                    SelectionAction::Copy,
                    true,
                ),
                (
                    "attach-selection",
                    if status == Some("Attached") {
                        "Attached"
                    } else {
                        "Attach to chat"
                    },
                    Some(gpui_kit_assets::IconName::Send),
                    SelectionAction::Attach,
                    writable,
                ),
                (
                    "note-selection",
                    "Attach with text",
                    None,
                    SelectionAction::WithText,
                    writable,
                ),
            ]
            .into_iter()
            .enumerate()
            .filter(|(i, _)| *i != 0 || ready)
            {
                if index > usize::from(!ready) {
                    bar = bar.child(
                        div()
                            .w(px(1.))
                            .h(px(14.))
                            .mx(px(2.))
                            .bg(p.on_fill.opacity(0.22)),
                    );
                }
                bar = bar.child(
                    div()
                        .id(id)
                        .role(Role::Button)
                        .aria_label(tr(label))
                        .when(enabled, |el| el.focusable().tab_stop(true))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pl(px(7.))
                        .pr(px(8.))
                        .rounded(px(6.))
                        .when(enabled, |el| {
                            el.cursor_pointer().hover(|style| style.bg(p.on_fill.opacity(0.14)))
                        })
                        .when(!enabled, |el| el.opacity(0.4))
                        .children(icon.and_then(|icon| {
                            let data = SelectionAssets.load(&icon.path()).ok()??;
                            Some(gpui::svg().data(&data).size(px(13.)).text_color(p.on_fill))
                        }))
                        .child(tr(label))
                        .when(enabled, |el| {
                            el.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.transcript_selection_action(action, window, cx)
                                }))
                        }),
                );
            }
        }
        let bar = if cx.reduce_motion() {
            bar.into_any_element()
        } else {
            bar.with_animation(
                "transcript-selection-enter",
                Animation::new(Duration::from_millis(140)).with_easing(crate::dock::css_out),
                |bar, progress| bar.top(px(-3. * (1. - progress))).opacity(progress),
            )
            .into_any_element()
        };
        overlays.push(
            div()
                .absolute()
                .child(deferred(anchored().position(point(left, top)).child(bar)).with_priority(3))
                .into_any_element(),
        );
        overlays
    }

    pub(crate) fn conversation_find_open(&self) -> bool {
        self.conversation_find.input.is_some()
    }

    /// The selected match (1-based) and the match count, for the behavior suite.
    pub(crate) fn conversation_find_position(&self) -> Option<(usize, usize)> {
        let find = &self.conversation_find;
        let count = find.count();
        (find.input.is_some() && count > 0).then_some((find.selected + 1, count))
    }

    pub(crate) fn capture_conversation_find(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(query) = std::env::var("TARCSWEB_GPUI_CAPTURE_FIND") else {
            return;
        };
        self.capture_action(window, cx, move |app, window, cx| {
            app.open_conversation_find(window, cx);
            if let Some(input) = &app.conversation_find.input {
                input.update(cx, |input, cx| input.set_value(query.clone(), window, cx));
                app.conversation_find_query(query.into(), window, cx);
            }
        });
    }

    pub(crate) fn open_conversation_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.selected().is_none() {
            return;
        }
        if let Some(input) = &self.conversation_find.input {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            return;
        }
        self.stop_conversation_reading();
        self.close_chrome_menu(window, cx);
        self.close_project_commands();
        self.dismiss_composer_overlay(cx);
        self.close_heads_up_stack(cx);
        self.conversation_find.restore_focus = window.focused(cx);
        let selection = self
            .conversation_find
            .source_selection
            .as_ref()
            .and_then(gpui::WeakEntity::upgrade)
            .map(|state| state.read(cx).selected_text())
            .filter(|text| {
                !text.trim().is_empty()
                    && !text.contains(['\n', '\r'])
                    && text.chars().take(121).count() <= 120
            });
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Find in conversation")));
        cx.subscribe_in(
            &input,
            window,
            |app, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    app.conversation_find_query(input.read(cx).value(), window, cx)
                }
                InputEvent::PressEnter { shift, .. } => {
                    app.step_find(if *shift { -1 } else { 1 }, window, cx)
                }
                _ => {}
            },
        )
        .detach();
        self.conversation_find.input = Some(input.clone());
        input.update(cx, |input, cx| {
            if let Some(selection) = &selection {
                input.set_value(selection.clone(), window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn conversation_find_query(
        &mut self,
        value: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let find = &mut self.conversation_find;
        find.query = value.trim().to_lowercase().into();
        find.matches.clear();
        find.selected = 0;
        find.more = false;
        find.load_target = None;
        find.block_reveal = None;
        find.status = None;
        find.debounce = None;
        find.last_request = None;
        find.recounting = false;
        cx.notify();
        if find.input.is_none() || find.query.is_empty() {
            return;
        }
        let Some(session_id) = self.store.current.clone() else {
            return;
        };
        let query = find.query.to_string();
        find.status = Some("Searching…");
        find.debounce = Some(cx.spawn_in(window, async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = weak.update_in(cx, |app, _, cx| {
                app.conversation_find.last_request = Some(Instant::now());
                if !app.request(ClientMessage::HistoryFind { session_id, query }) {
                    app.conversation_find.status = Some("Search unavailable");
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn recount_conversation_find(&mut self) {
        let find = &self.conversation_find;
        if find.input.is_none()
            || find.query.is_empty()
            || find.status.is_some()
            || find.recounting
            || find
                .last_request
                .is_none_or(|at| at.elapsed() < Duration::from_secs(3))
        {
            return;
        }
        if let Some(session_id) = self.store.current.clone() {
            self.conversation_find.recounting = self.request(ClientMessage::HistoryFind {
                session_id,
                query: find.query.to_string(),
            });
            self.conversation_find.last_request = Some(Instant::now());
        }
    }

    pub(crate) fn reset_find_session(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(input) = &self.conversation_find.input {
            self.conversation_find_query(input.read(cx).value(), window, cx);
        }
    }

    pub(crate) fn found_in_conversation(
        &mut self,
        query: &str,
        hits: Vec<FindHit>,
        more: bool,
        error: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let find = &mut self.conversation_find;
        if find.input.is_none() || find.query.as_ref() != query {
            return;
        }
        if std::mem::take(&mut find.recounting) {
            if !error {
                let mut offset = 0;
                let mut preserved = None;
                if let Some((id, occurrence)) = find.current() {
                    for hit in &hits {
                        if hit.id == id {
                            preserved =
                                Some(offset + occurrence.min((hit.n as usize).saturating_sub(1)));
                            break;
                        }
                        offset += hit.n as usize;
                    }
                }
                find.matches = hits;
                find.more = more;
                find.selected = preserved
                    .unwrap_or(find.selected)
                    .min(find.count().saturating_sub(1));
            }
            return;
        }
        find.status = error.then_some("Search unavailable");
        let index = self.list.logical_scroll_top().item_ix;
        let top = self.list.viewport_bounds().top() + px(90.);
        let transcript = &self.store.active.transcript;
        let mut skipped = 0;
        for hit in &hits {
            if transcript.reveal_index(&hit.id).is_some_and(|row| {
                self.list
                    .bounds_for_item(row)
                    .map_or(row >= index, |bounds| bounds.bottom() > top)
            }) {
                break;
            }
            skipped += hit.n as usize;
        }
        let count = hits.iter().map(|hit| hit.n as usize).sum::<usize>();
        find.selected = skipped.min(count.saturating_sub(1));
        find.matches = hits;
        find.more = more;
        self.reveal_find(window, cx);
    }

    fn step_find(&mut self, direction: isize, window: &Window, cx: &mut Context<Self>) {
        let find = &mut self.conversation_find;
        let count = find.count();
        if count > 0 {
            find.selected =
                (find.selected as isize + direction).rem_euclid(count as isize) as usize;
            self.reveal_find(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn complete_find_history(
        &mut self,
        ok: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let requested = self.conversation_scroll.history_target.take();
        let Some(id) = self.conversation_find.load_target.take() else {
            return;
        };
        if ok
            && (requested.as_ref() != Some(&id)
                || self.store.active.transcript.reveal_index(&id).is_some())
        {
            self.reveal_find(window, cx);
        } else {
            self.conversation_find.status = Some("Couldn't open this match");
        }
    }

    fn reveal_find(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((id, _)) = self.conversation_find.current() else {
            return;
        };
        if let Some(index) = self.store.active.transcript.reveal_index(id) {
            let row = &mut self.store.active.transcript.rows[index];
            if row.kind == super::Kind::Tool {
                row.open.insert("activity".into());
                let mut item = Some(SharedString::from(id));
                for _ in 0..row.activities.len() {
                    let Some(id) = item else { break };
                    row.open.insert(id.clone());
                    item = row.activities.iter().find_map(|activity| match activity {
                        super::rows::Activity::Tool(tool) if tool.id == id => tool.parent.clone(),
                        _ => None,
                    });
                }
                self.list.remeasure_items(index..index + 1);
            }
            self.conversation_find.status = None;
            self.conversation_find.load_target = None;
            self.conversation_find.reveal = self.conversation_find.reveal.wrapping_add(1);
            self.conversation_find.parked = None;
            self.conversation_find.block_reveal = None;
            self.conversation_find.probe = None;
            self.conversation_scroll.clear_pin();
            self.conversation_scroll.edge_resume =
                Some(Instant::now() + Duration::from_millis(700));
            self.list.pause_following_tail();
            // A laid-out reply moves only by its match line, which `FindProbe` parks as the web does.
            // The probe clears `awaiting`; a reply off screen gets its top parked after a few frames.
            if self.store.active.transcript.rows[index].kind == super::Kind::Assistant {
                self.conversation_find.awaiting = Some(index);
                self.conversation_find.fallback = Some(cx.spawn(async move |weak, cx| {
                    cx.background_executor().timer(Duration::from_millis(80)).await;
                    let parked_row = weak.update(cx, |app, cx| {
                        let off_screen = app.conversation_find.awaiting.take() == Some(index);
                        if off_screen {
                            app.park_find_row(index);
                            cx.notify();
                        }
                        off_screen
                    });
                    if parked_row.unwrap_or(true) {
                        return;
                    }
                    // A heading or other custom block gets no line from Kit; estimate it from its share of the text.
                    cx.background_executor().timer(Duration::from_millis(120)).await;
                    let _ = weak.update(cx, |app, cx| {
                        let find = &app.conversation_find;
                        if find.parked.is_none()
                            && find.block_reveal.is_none()
                            && let Some((bounds, share)) = find.probe
                            && let Some(row) = app.store.active.transcript.rows.get(index)
                        {
                            let top = bounds.top() + bounds.size.height * share;
                            let line = gpui::Bounds::new(
                                gpui::point(bounds.left(), top),
                                gpui::size(px(1.), px(26.)),
                            );
                            if app.reveal_find_line(&row.id.clone(), line) {
                                cx.notify();
                            }
                        }
                    });
                }));
                return;
            }
            self.park_find_row(index);
        } else {
            let id = id.to_owned();
            self.conversation_find.load_target = Some(id.clone());
            self.conversation_find.status = Some("Loading match…");
            self.load_history_page(Some(id), window, cx);
            if !self.store.active.history_loading {
                self.conversation_find.load_target = None;
                self.conversation_find.status = Some("Couldn't open this match");
            }
        }
    }

    fn park_find_row(&mut self, index: usize) {
        let lift = self.list.viewport_bounds().size.height * 0.35;
        self.list.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: -lift,
        });
    }

    pub(crate) fn close_conversation_find(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.conversation_find.input.is_none() {
            return false;
        }
        let find = std::mem::take(&mut self.conversation_find);
        find.restore_focus.unwrap_or_else(|| self.conversation_focus.clone()).focus(window, cx);
        cx.notify();
        true
    }

    pub(crate) fn render_find(&self, _narrow: bool, cx: &Context<Self>) -> Option<impl IntoElement> {
        let find = &self.conversation_find;
        let input = find.input.as_ref()?;
        let count = find.count();
        let label = match find.status {
            Some(status) => tr(status).to_owned(),
            None if find.query.is_empty() => String::new(),
            None if count == 0 => tr("No results").into(),
            None => format!(
                "{} / {count}{}",
                find.selected + 1,
                if find.more { "+" } else { "" }
            ),
        };
        // The web Find `Svg`: 14px, stroke 1.4, in `--muted`.
        let muted = self.palette.muted;
        let result_color = if find.status.is_none() && !find.query.is_empty() && count == 0 { self.palette.red } else { muted };
        let icon = |path: &str| {
            gpui_component::Icon::empty().data(format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
            ).as_bytes())
        };
        let step = |id, title, path, direction| {
            super::action(id, title)
                .size(px(26.))
                // A set colour would override Kit's dimmed disabled state.
                .when(count > 0, |button| button.text_color(muted))
                .icon(icon(path))
                 .tooltip(tr(title))
                .disabled(count == 0)
                .on_click(
                    cx.listener(move |app, _, window, cx| app.step_find(direction, window, cx)),
                )
        };
        let bar =
            div()
                .absolute()
                .top(px(50.))
                .left_0()
                .right_0()
                .px(px(12.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("conversation-find")
                        .key_context("ConversationFind")
                        .on_action(cx.listener(|app, _: &CloseConversationFind, window, cx| {
                            app.close_conversation_find(window, cx);
                        }))
                        .role(Role::Search)
                        .aria_label(tr("Find in conversation"))
                        .w(px(337.))
                        .max_w_full()
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .pl(px(12.))
                        .pr(px(3.))
                        .rounded(px(10.))
                        .bg(self.palette.surface)
                        .shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(0.), self.palette.line)
                                .spread_radius(px(1.)),
                        ])
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(input)
                                    .appearance(false)
                                    .px(px(0.))
                                    .aria_label(tr("Find in conversation")),
                            ),
                        )
                        .child(
                            div()
                                .id("find-count")
                                .min_w(px(48.))
                                .px(px(6.))
                                .text_right()
                                .role(Role::Status)
                                .text_sm()
                                .text_color(result_color)
                                .child(label),
                        )
                        .child(step(
                            "find-previous",
                            "Previous (Shift Enter)",
                            "M3 8.5 7 4.5l4 4",
                            -1,
                        ))
                        .child(step("find-next", "Next (Enter)", "M3 5.5l4 4 4-4", 1))
                        .child(
                            super::action("find-close", "Close (Esc)")
                                .size(px(26.))
                                .text_color(muted)
                                .icon(icon("M4 4l6 6M10 4l-6 6"))
                                .tooltip(tr("Close (Esc)"))
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.close_conversation_find(window, cx);
                                })),
                        ),
                );
        Some(if cx.reduce_motion() {
            bar.into_any_element()
        } else {
            bar.with_animation(
                "conversation-find-enter",
                Animation::new(Duration::from_millis(160)).with_easing(crate::dock::css_out),
                |bar, progress| bar.top(px(50. - 4. * (1. - progress))).opacity(progress),
            ).into_any_element()
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum TextMark {
    Find {
        query: SharedString,
        selected: Option<usize>,
        reveal: Option<usize>,
    },
    Read {
        word: usize,
    },
}

#[derive(Clone)]
pub(super) struct BlockFind {
    pub desktop: gpui::WeakEntity<Desktop>,
    pub row: SharedString,
    pub query: SharedString,
    pub reveal: usize,
    pub palette: crate::theme::Palette,
}

impl BlockFind {
    pub(super) fn decorate(self, card: gpui::AnyElement, show_query: bool) -> gpui::AnyElement {
        let color = self.palette.appearance.color("--accent-solid").unwrap_or(self.palette.accent);
        let ink = self.palette.appearance.color("--on-accent").unwrap_or(self.palette.on_fill);
        div()
            .relative()
            .max_w_full()
            .when(show_query, |el| {
                el.flex().flex_col().items_start().gap(px(3.)).child(
                    div()
                        .id("current-card-match")
                        .role(Role::Status)
                        .aria_label(trf("Current match: {query}", &[("query", &self.query)]))
                        .max_w_full()
                        .truncate()
                        .rounded(px(4.))
                        .px(px(5.))
                        .bg(color)
                        .text_color(ink)
                        .text_xs()
                        .child(self.query.clone()),
                )
            })
            .child(card)
            .child(gpui::canvas(
                move |bounds, window, cx| {
                    window.defer(cx, move |_, cx| {
                        let _ = self.desktop.update(cx, |app, cx| {
                            let active = matches!(app.conversation_find.text_mark(&self.row),
                                Some(TextMark::Find { reveal: Some(reveal), .. }) if reveal == self.reveal);
                            if active && app.conversation_find.block_reveal != Some(self.reveal) {
                                app.conversation_find.block_reveal = Some(self.reveal);
                                app.park_find_bounds(bounds);
                                cx.notify();
                            }
                        });
                    });
                },
                |_, _, _, _| {},
            ).absolute().inset_0())
            .into_any_element()
    }
}

thread_local! {
    static RETAINED_TEXT: std::cell::RefCell<super::markdown::Retained<(Entity<TextViewState>, Entity<PaintedMark>)>> =
        std::cell::RefCell::new(super::markdown::Retained::new(80, 8 << 20));
}

struct TextSlot {
    state: Entity<TextViewState>,
    painted: Entity<PaintedMark>,
    _observe: gpui::Subscription,
}

// Keep the text and its stretch tint together when the list remounts the row.
fn retained_text(
    source: &SharedString,
    unmarked: bool,
    tint_source: &[(usize, Range<usize>)],
    window: &mut Window,
    cx: &mut App,
) -> (Entity<TextViewState>, Entity<PaintedMark>) {
    let key = window.with_global_id("message-text".into(), |id, _| id.clone());
    let lookup = key.clone();
    let slot = window.use_keyed_state("message-text", cx, |_, cx| {
        let kept = unmarked
            .then(|| RETAINED_TEXT.with_borrow(|retained| retained.get(&lookup).cloned()))
            .flatten()
            .filter(|(state, painted)| {
                let (state, painted) = (state.read(cx), painted.read(cx));
                painted.supplied == *source
                    && painted.mark.is_none()
                    && painted.read_fill.is_none()
                    && painted.ranges.is_empty()
                    && painted.tint_source.as_slice() == tint_source
                    && painted.injected.is_none()
                    && state.selected_text().is_empty()
                    && {
                        let document = state.rendered_text();
                        document.source() == source.as_ref()
                            && (tint_source.is_empty() || painted.document.as_ref() == Some(&document))
                    }
            });
        let (state, painted) = match kept {
            Some((state, painted)) => {
                painted.update(cx, |painted, _| {
                    painted.revealed = None;
                    painted.revealed_at = None;
                });
                (state, painted)
            }
            None => (
                cx.new(|cx| TextViewState::markdown(source, cx)),
                cx.new(|_| PaintedMark { supplied: source.clone(), ..Default::default() }),
            ),
        };
        TextSlot {
            _observe: cx.observe(&state, |_, _, cx| cx.notify()),
            state,
            painted,
        }
    });
    let (state, painted) = {
        let slot = slot.read(cx);
        (slot.state.clone(), slot.painted.clone())
    };
    let bytes = source.len() + super::markdown::RETAINED_OVERHEAD;
    RETAINED_TEXT.with_borrow_mut(|retained| retained.keep(key, (state.clone(), painted.clone()), bytes));
    (state, painted)
}

#[derive(Default)]
struct PaintedMark {
    mark: Option<TextMark>,
    read_fill: Option<gpui::Hsla>,
    ranges: Vec<Range<usize>>,
    tint_source: Vec<(usize, Range<usize>)>,
    tints: Vec<(Range<usize>, f32)>,
    tint_color: Option<gpui::Hsla>,
    supplied: SharedString,
    document: Option<gpui_component::text::RenderedText>,
    revealed: Option<TextMark>,
    revealed_at: Option<Instant>,
    injected: Option<Injected>,
}

// The source fed to Kit with the current Find match wrapped in `<mark>`, which gives it on-accent text.
#[derive(Clone)]
struct Injected {
    source: SharedString,
    at: Range<usize>,
    open: usize,
    close: usize,
}

impl Injected {
    fn new(plain: &str, at: Range<usize>, color: gpui::Hsla, text: gpui::Hsla) -> Self {
        // Kit picks black or white mark text by contrast; nudge the fill until it picks the on-accent side.
        let luminance = |color: gpui::Hsla| {
            let rgb = color.to_rgb();
            let channel = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b)
        };
        let light_text = luminance(text) > 0.5;
        let mut color = color;
        for _ in 0..40 {
            let contrast = (luminance(color) + 0.05).powi(2);
            if (light_text && contrast < 0.0515) || (!light_text && contrast > 0.0535) {
                break;
            }
            color.l = (color.l + if light_text { -0.004 } else { 0.004 }).clamp(0., 1.);
        }
        let rgb = color.to_rgb();
        let [r, g, b] = [rgb.r, rgb.g, rgb.b].map(|c| (c * 255.).round() as u8);
        let open = format!("<mark color=\"#{r:02x}{g:02x}{b:02x}\">");
        let close = "</mark>";
        let source = format!(
            "{}{open}{}{close}{}",
            &plain[..at.start],
            &plain[at.clone()],
            &plain[at.end..]
        );
        Self {
            source: source.into(),
            at,
            open: open.len(),
            close: close.len(),
        }
    }

    fn to_plain(&self, offset: usize) -> Option<usize> {
        let [a, b] = [self.at.start, self.at.end];
        let inner = a + self.open;
        let after = inner + (b - a);
        match offset {
            o if o <= a => Some(o),
            o if o < inner => None,
            o if o <= after => Some(o - self.open),
            o if o < after + self.close => None,
            o => Some(o - self.open - self.close),
        }
    }
}

// Wraps the source occurrence that renders as `target`. Code, headings, links and math keep the plain fill.
fn inject_match(
    plain: &str,
    document: &gpui_component::text::RenderedText,
    previous: Option<&Injected>,
    query: &str,
    target: &Range<usize>,
    color: gpui::Hsla,
    text: gpui::Hsla,
) -> Option<Injected> {
    let shown = document.source();
    let previous = previous.filter(|injected| injected.source.as_ref() == shown);
    if previous.is_none() && shown != plain {
        return None;
    }
    let at = matching_ranges(shown, query).into_iter().find_map(|range| {
        if document.range_for_source(range.clone()).as_ref() != Some(target) {
            return None;
        }
        let at = match previous {
            Some(injected) => injected.to_plain(range.start)?..injected.to_plain(range.end)?,
            None => range.clone(),
        };
        // The marked source may predate the current text, so the plain range must still read the same.
        (plain.get(at.clone())? == shown.get(range)?).then_some(at)
    })?;
    let line_start = plain[..at.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = plain[at.end..].find('\n').map_or(plain.len(), |i| at.end + i);
    let line = &plain[line_start..line_end];
    let before = &plain[line_start..at.start];
    let word_start = before.rfind(char::is_whitespace).map_or(line_start, |i| line_start + i);
    let word_end = plain[at.end..line_end]
        .find(char::is_whitespace)
        .map_or(line_end, |i| at.end + i);
    let mut fence = None;
    for text in plain[..line_start].lines() {
        let trimmed = text.trim_start();
        let marker = trimmed.chars().next().filter(|ch| matches!(ch, '`' | '~'));
        if let Some(marker) = marker {
            let count = trimmed.chars().take_while(|ch| *ch == marker).count();
            if count >= 3 {
                fence = match fence {
                    None => Some((marker, count)),
                    Some((open, length)) if marker == open && count >= length => None,
                    open => open,
                };
            }
        }
    }
    let blocked = fence.is_some()
        || line.trim_start().starts_with(['#', '`', '~'])
        || line.starts_with("    ")
        || line.starts_with('\t')
        || line.contains('$')
        || plain[at.clone()].contains(['`', '*', '_', '<', '>', '[', ']', '\\', '|', '~', '{', '}'])
        || before.matches('`').count() % 2 == 1
        || before.matches("{{").count() > before.matches("}}").count()
        || plain[word_start..word_end].contains("://")
        || plain[word_start..word_end].contains("www.");
    (!blocked).then(|| Injected::new(plain, at, color, text))
}

#[derive(IntoElement)]
pub(super) struct MessageText<
    F: FnOnce(TextView, &App, &gpui_component::text::RenderedText, Option<f32>) -> TextView + 'static,
> {
    pub(super) source: SharedString,
    pub(super) tint_source: Vec<(usize, Range<usize>)>,
    pub(super) stretch_opened: Option<(usize, Instant)>,
    pub(super) mark: Option<TextMark>,
    pub(super) raw_find_share: Option<f32>,
    pub(super) desktop: gpui::WeakEntity<Desktop>,
    pub(super) row: SharedString,
    // Kit counts a line's trailing space against the wrap width; CSS lets it hang past the edge.
    pub(super) hang: gpui::Pixels,
    pub(super) view: F,
}

impl<F: FnOnce(TextView, &App, &gpui_component::text::RenderedText, Option<f32>) -> TextView + 'static>
    RenderOnce for MessageText<F>
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let accessible = window.is_a11y_active();
        let selection_desktop = self.desktop.clone();
        let read_row = self.row.clone();
        let probe = matches!(&self.mark, Some(TextMark::Find { selected: Some(_), .. }))
            .then(|| (self.desktop.clone(), self.row.clone()));
        let (state, painted) = retained_text(
            &self.source,
            self.mark.is_none(),
            &self.tint_source,
            window,
            cx,
        );
        let document = state.read(cx).rendered_text();
        let (ranges, selected, reveal, exhausted) = match &self.mark {
            Some(TextMark::Find {
                query,
                selected,
                reveal,
            }) => (
                matching_ranges(document.as_str(), query),
                *selected,
                *reveal,
                None,
            ),
            Some(TextMark::Read { word }) => {
                let words = window.use_keyed_state("reading-words", cx, |_, _| {
                    super::reading::ReadingWords::default()
                });
                let (range, exhausted) = words.update(cx, |words, _| {
                    words.prepare(&document);
                    let ranges = words.ranges();
                    (
                        ranges.get(*word).or_else(|| ranges.last()).cloned(),
                        *word >= ranges.len(),
                    )
                });
                let exhausted = exhausted
                    .then_some(*word)
                    .filter(|_| document.source() == self.source.as_ref());
                (
                    range.into_iter().collect(),
                    Some(0),
                    exhausted.is_none().then_some(*word),
                    exhausted,
                )
            }
            None => (Vec::new(), None, None, None),
        };
        let mut tints = Vec::new();
        if self.mark.is_none() && document.source() == self.source.as_ref() {
            let motion = self.stretch_opened.filter(|(_, at)| {
                at.elapsed() < Duration::from_millis(420) && !cx.reduce_motion()
            });
            let mut stagger = 0;
            tints = self
                .tint_source
                .iter()
                .filter_map(|(key, source)| {
                    let range = document.range_for_source(source.clone()).filter(|range| !range.is_empty())?;
                    let opacity = if let Some((_, at)) = motion.filter(|(active, _)| active == key) {
                        // Web stretch/motion.ts: 280 ms per added run, 35 ms apart, capped at 140 ms.
                        let progress = (at.elapsed().as_secs_f32() - 0.035 * stagger as f32) / 0.28;
                        stagger = (stagger + 1).min(4);
                        if progress < 1. {
                            window.request_animation_frame();
                        }
                        crate::theme::bezier(crate::theme::OUT, progress.clamp(0., 1.))
                    } else {
                        1.
                    };
                    Some((range, opacity))
                })
                .collect();
            tints.sort_unstable_by_key(|(range, _)| (range.start, range.end));
            tints.dedup();
        }
        let (coral, selected_fill, on_accent) = self.desktop.upgrade().map_or(
            (gpui::rgb(0xf29b41).into(), gpui::rgb(0xf29b41).into(), gpui::white()),
            |desktop| {
                let palette = desktop.read(cx).palette;
                let token = |name: &str| palette.appearance.color(name);
                (
                    token("--coral").unwrap_or(palette.accent),
                    token("--accent-solid").unwrap_or(palette.accent),
                    token("--on-accent").unwrap_or(palette.on_fill),
                )
            },
        );
        let read_fill =
            matches!(self.mark, Some(TextMark::Read { .. })).then(|| coral.opacity(0.13));
        let (full_screen, reading_progress, reading_style) = read_fill
            .and_then(|fill| {
                let desktop = self.desktop.upgrade()?;
                let app = desktop.read(cx);
                let palette = app.palette;
                let (started, full_screen) = app.reading_paint_state();
                let progress = super::reading::ReadingPaint::progress(started, window, cx);
                let paint = ranges.first().and_then(|word| {
                    let dot = palette.appearance.color("--dot")?;
                    Some((word.clone(), palette, dot, fill, app.text_scale.multiplier()))
                });
                Some((full_screen, Some(progress), paint))
            })
            .unwrap_or_default();
        let reading_paint = reading_style.map(|(word, palette, dot, fill, scale)| {
            let leaves = window.use_keyed_state("reading-leaves", cx, |_, _| {
                super::reading::ReadingLeaves::default()
            });
            leaves.read(cx).clear();
            super::reading::ReadingPaint {
                document: document.clone(),
                word,
                ink: palette.ink,
                dim: super::reading::ReadingPaint::dim(palette.ink, dot, reading_progress.unwrap_or(1.)),
                fill,
                soft: palette.soft,
                scale,
                leaves,
            }
        });
        let previous = painted.read(cx);
        let supplied = previous.supplied.clone();
        let injected = match &self.mark {
            Some(TextMark::Find { query, .. }) => selected
                .and_then(|index| ranges.get(index))
                .and_then(|target| {
                    inject_match(
                        &self.source,
                        &document,
                        previous.injected.as_ref(),
                        query,
                        target,
                        selected_fill,
                        on_accent,
                    )
                }),
            _ => None,
        };
        let effective = injected
            .as_ref()
            .map_or_else(|| self.source.clone(), |injected| injected.source.clone());
        // Find waits for the marked parse, so the reveal lands on the text Kit will keep.
        let settled = !matches!(self.mark, Some(TextMark::Find { .. }))
            || document.source() == effective.as_ref();
        let reveal_now = reveal.is_some() && settled && previous.revealed != self.mark;
        let share = selected
            .and_then(|index| ranges.get(index))
            .map_or_else(
                || self.raw_find_share.unwrap_or_default(),
                |range| range.start as f32 / document.len().max(1) as f32,
            );
        // Kit drops a reveal after a second; the probe only takes autoscrolls while one may be pending.
        let probe = probe.filter(|_| {
            reveal_now
                || !settled
                || previous
                    .revealed_at
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(1200))
        });
        let tint_color = (!tints.is_empty()).then_some(coral);
        let changed = previous.mark != self.mark
            || previous.read_fill != read_fill
            || previous.ranges != ranges
            || previous.tint_source != self.tint_source
            || previous.tints != tints
            || previous.tint_color != tint_color
            || ((self.mark.is_some() || !self.tint_source.is_empty())
                && previous.document.as_ref() != Some(&document));
        let reinjected = previous.injected.as_ref().map(|injected| &injected.source)
            != injected.as_ref().map(|injected| &injected.source);
        if changed || reveal_now {
            let paint_now =
                self.mark.is_none() && previous.mark.is_none() && !self.tint_source.is_empty();
            let search = self.mark;
            let state = state.downgrade();
            let painted = painted.downgrade();
            let marked_document = document.clone();
            let paint = move |_: &mut Window, cx: &mut App| {
                if changed && let Some(word) = exhausted {
                    let _ = self
                        .desktop
                        .update(cx, |app, cx| app.finish_reading(&self.row, word, cx));
                }
                if state
                    .update(cx, |text, cx| {
                        let current = text.rendered_text();
                        if current != marked_document {
                            return false;
                        }
                        let _ =
                            text.set_range_highlights(
                                ranges
                                    .iter()
                                    .enumerate()
                                    .map(|(index, range)| {
                                        RangeHighlight::new(
                                            range.clone(),
                                            if selected == Some(index) {
                                                read_fill.unwrap_or(selected_fill)
                                            } else {
                                                coral.opacity(0.26)
                                            },
                                        )
                                    })
                                    .chain(tints.iter().cloned().map(|(range, opacity)| {
                                        RangeHighlight::new(range, coral.opacity(0.10 * opacity))
                                    })),
                                cx,
                            );
                        if reveal_now
                            && let Some(range) = selected.and_then(|index| ranges.get(index))
                        {
                            let _ = text.reveal_range(range.clone(), cx);
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    let _ = painted.update(cx, |previous, _| {
                        if reveal_now {
                            previous.revealed = search.clone();
                            previous.revealed_at = Some(Instant::now());
                        }
                        previous.mark = search;
                        previous.read_fill = read_fill;
                        previous.ranges = ranges;
                        previous.tint_source = self.tint_source;
                        previous.tints = tints;
                        previous.tint_color = tint_color;
                        previous.document = Some(marked_document);
                    });
                }
            };
            if paint_now {
                // A cache miss still needs its tint on the first frame.
                paint(window, cx);
            } else {
                window.defer(cx, paint);
            }
        }
        if supplied != effective || reinjected {
            let source = effective;
            let weak = state.downgrade();
            let revision = painted.downgrade();
            window.defer(cx, move |_, cx| {
                if supplied != source {
                    let _ = weak.update(cx, |state, cx| {
                        if let Some(tail) = source.strip_prefix(supplied.as_ref()) {
                            state.push_str(tail, cx);
                        } else {
                            state.set_text(&source, cx);
                        }
                    });
                }
                let _ = revision.update(cx, |previous, _| {
                    previous.supplied = source;
                    previous.injected = injected;
                });
            });
        }
        let mut view = (self.view)(TextView::new(&state), cx, &document, reading_progress);
        let leaves = reading_paint.as_ref().map(|paint| paint.leaves.clone());
        if let Some(paint) = reading_paint {
            view = paint.view(view);
        }
        let view = match probe {
            Some((desktop, row)) => FindProbe {
                child: view.into_any_element(),
                desktop,
                row,
                share,
            }
            .into_any_element(),
            None => view.into_any_element(),
        };
        let selection = state.downgrade();
        let desktop = selection_desktop;
        let read_text = selection.clone();
        let read_desktop = desktop.clone();
        let copy_desktop = desktop.clone();
        let copy_text = selection.clone();
        let surface = div()
            .id("message-text-surface")
            .relative()
            .when(full_screen, |surface| surface.w_full())
            .on_mouse_down(gpui::MouseButton::Left, move |event, _, cx| {
                let reading = leaves.as_ref().and_then(|leaves| {
                    Some(ReadingDrag {
                        anchor: leaves.read(cx).index_at(event.position)?,
                        leaves: leaves.clone(),
                        range: None,
                    })
                });
                let _ = desktop.update(cx, |app, _| {
                    app.conversation_find.source_selection = Some(selection.clone());
                    app.conversation_find.selection.start = Some(event.position);
                    app.conversation_find.selection.reading = reading;
                });
            })
            .when(reading_progress.is_some(), |surface| {
                let select_all_desktop = copy_desktop.clone();
                surface
                    .capture_action(move |_: &gpui_component::input::SelectAll, _, cx| {
                        let _ = select_all_desktop.update(cx, |app, _| {
                            app.conversation_find.selection.reading = None;
                        });
                        cx.propagate();
                    })
                    .capture_action(move |_: &gpui_component::input::Copy, window, cx| {
                        let raw = copy_desktop.upgrade().and_then(|desktop| {
                            let drag = desktop.read(cx).conversation_find.selection.reading.as_ref()?;
                            let range = drag.range.clone()?;
                            let state = copy_text.upgrade()?;
                            state.read(cx).rendered_text().as_str().get(range).map(str::to_owned)
                        });
                        if let Some(raw) = raw
                            && gpui_base::TextSelection::has_selection(window, cx)
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(raw.trim().to_owned()));
                            cx.stop_propagation();
                        }
                    })
            })
            // Markdown links consume the right-button release before it reaches the reply.
            .on_mouse_up(gpui::MouseButton::Right, move |event, window, cx| {
                if !event.modifiers.shift {
                    super::reading::read_from_click(
                        read_desktop.clone(),
                        read_text.clone(),
                        read_row.clone(),
                        event.position,
                        window,
                        cx,
                    );
                }
            });
        if !accessible {
            return surface
                .mr(-self.hang)
                .child(view)
                .into_any_element();
        }
        surface
            .mr(-self.hang)
            .role(Role::Document)
            .a11y_synthetic_children(move |tree| {
                let mut source_offset = 0;
                let mut headings = std::collections::BTreeMap::new();
                let mut fence = None;
                for line in document.source().split_inclusive('\n') {
                    let trimmed = line.trim_start();
                    if let Some(marker) =
                        trimmed.chars().next().filter(|ch| matches!(ch, '`' | '~'))
                    {
                        let count = trimmed.chars().take_while(|ch| *ch == marker).count();
                        if count >= 3 {
                            if fence.is_none() {
                                fence = Some((marker, count));
                            } else if fence.is_some_and(|(open, length)| {
                                marker == open
                                    && count >= length
                                    && trimmed[count..].trim().is_empty()
                            }) {
                                fence = None;
                            }
                        }
                    }
                    let level = trimmed.bytes().take_while(|byte| *byte == b'#').count();
                    if fence.is_none()
                        && (1..=6).contains(&level)
                        && trimmed[level..].starts_with(' ')
                        && let Some(range) =
                            document.range_for_source(source_offset..source_offset + line.len())
                    {
                        headings.insert(range.start, level);
                    }
                    source_offset += line.len();
                }
                let plain = document.as_str();
                for block in plain
                    .lines()
                    .map(str::trim)
                    .filter(|block| !block.is_empty())
                {
                    let offset = block.as_ptr() as usize - plain.as_ptr() as usize;
                    let heading = headings.get(&offset);
                    let mut node = gpui::accesskit::Node::new(if heading.is_some() {
                        Role::Heading
                    } else {
                        Role::Paragraph
                    });
                    node.set_label(block.to_owned());
                    if let Some(level) = heading {
                        node.set_level(*level);
                    }
                    tree.push_child(tree.synthetic_node_id(offset), node);
                }
            })
            .child(view)
            .into_any_element()
    }
}

// Takes the list autoscroll Kit asks for on the current match, so `reveal_find_line` parks it as the web does.
struct FindProbe {
    child: gpui::AnyElement,
    desktop: gpui::WeakEntity<Desktop>,
    row: SharedString,
    share: f32,
}

impl IntoElement for FindProbe {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for FindProbe {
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
        bounds: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
        let line = window.take_autoscroll();
        let desktop = self.desktop.clone();
        let row = self.row.clone();
        let share = self.share;
        window.defer(cx, move |_, cx| {
            let _ = desktop.update(cx, |app, cx| {
                app.conversation_find.awaiting = None;
                app.conversation_find.probe = Some((bounds, share));
                if line.is_some_and(|line| app.reveal_find_line(&row, line)) {
                    cx.notify();
                }
            });
        });
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

pub(super) fn matching_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    if text.is_ascii() {
        return text
            .to_ascii_lowercase()
            .match_indices(query)
            .take(2000)
            .map(|(start, _)| start..start + query.len())
            .collect();
    }
    let mut folded = String::with_capacity(text.len());
    let mut offsets = Vec::new();
    for (start, ch) in text.char_indices() {
        offsets.push((folded.len(), start));
        folded.extend(ch.to_lowercase());
    }
    offsets.push((folded.len(), text.len()));
    folded
        .match_indices(query)
        .take(2000)
        .map(|(start, _)| {
            let first = offsets.partition_point(|(offset, _)| *offset <= start) - 1;
            let end = offsets.partition_point(|(offset, _)| *offset < start + query.len());
            offsets[first].1..offsets[end].1
        })
        .collect()
}
