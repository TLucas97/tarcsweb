use crate::i18n::tr;
use crate::shell::{CloseConversationFind, Desktop, ToggleReading};
use crate::theme::{
    TypeRole,
    focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
};
use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, Pixels, Point, RenderOnce, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, point,
    prelude::FluentBuilder as _, px,
};
use gpui_base::text::{
    MarkdownExtensions, RenderedText,
    editor_host::{
        BlockNode, FlowPosition, LeafGeometry, LinkMark, RenderContext, collect_leaf_geometry,
        parse_markdown,
    },
};
use gpui_component::text::{MarkdownNode, TextView, TextViewState, markdown_ast};
use gpui_component::{Selectable as _, button::ButtonVariants as _};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct ReadingWords {
    document: Option<RenderedText>,
    ranges: Vec<Range<usize>>,
}

impl ReadingWords {
    pub(super) fn prepare(&mut self, document: &RenderedText) {
        if self.document.as_ref() == Some(document) {
            return;
        }
        let mut skipped = Vec::new();
        if let Ok(blocks) =
            parse_markdown(document.source(), Arc::new(MarkdownExtensions::default()))
        {
            Self::skip_frames(&blocks, document, &mut skipped);
        }
        let text = document.as_str();
        self.ranges = text
            .split_whitespace()
            .map(|word| {
                let start = word.as_ptr() as usize - text.as_ptr() as usize;
                start..start + word.len()
            })
            .filter(|word| {
                let index = skipped.partition_point(|frame| frame.end <= word.start);
                skipped.get(index).is_none_or(|frame| word.end <= frame.start)
            })
            .collect();
        self.document = Some(document.clone());
    }

    fn skip_frames(
        blocks: &[BlockNode],
        document: &RenderedText,
        skipped: &mut Vec<Range<usize>>,
    ) {
        for block in blocks {
            match block {
                BlockNode::CodeBlock(_) | BlockNode::Table(_) => {
                    if let Some(range) = block
                        .span()
                        .and_then(|span| document.range_for_source(span.start..span.end))
                    {
                        skipped.push(range);
                    }
                }
                BlockNode::Root { children, .. }
                | BlockNode::Blockquote { children, .. }
                | BlockNode::List { children, .. }
                | BlockNode::ListItem { children, .. } => {
                    Self::skip_frames(children, document, skipped);
                }
                _ => {}
            }
        }
    }

    pub(super) fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }
}

pub(super) struct ReadingPaint {
    pub document: RenderedText,
    pub word: Range<usize>,
    pub ink: gpui::Hsla,
    pub dim: gpui::Hsla,
    pub fill: gpui::Hsla,
    pub soft: gpui::Hsla,
    pub scale: f32,
    pub leaves: Entity<ReadingLeaves>,
}

type ReadingBlock = (BlockNode, Vec<LinkMark>);

#[derive(Default)]
pub(super) struct ReadingLeaves(RefCell<BTreeMap<usize, LeafGeometry>>);

impl ReadingLeaves {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    pub(super) fn index_at(&self, point: Point<Pixels>) -> Option<usize> {
        self.0.borrow().iter().find_map(|(start, leaf)| {
            leaf.bounds()
                .contains(&point)
                .then(|| start + leaf.index_for_position(point))
        })
    }
}

impl ReadingPaint {
    pub(super) fn progress(started: Instant, window: &Window, cx: &App) -> f32 {
        let elapsed = started.elapsed().as_secs_f32();
        if cx.reduce_motion() || elapsed >= 0.2 {
            return 1.;
        }
        window.request_animation_frame();
        crate::theme::bezier(crate::theme::EASE, elapsed / 0.2)
    }

    pub(super) fn dim(
        ink: gpui::Hsla,
        dot: gpui::Hsla,
        t: f32,
    ) -> gpui::Hsla {
        if t >= 1. {
            return dot;
        }
        let from = ink.to_rgb();
        let to = dot.to_rgb();
        gpui::Rgba {
            r: from.r + (to.r - from.r) * t,
            g: from.g + (to.g - from.g) * t,
            b: from.b + (to.b - from.b) * t,
            a: 1.,
        }
        .into()
    }

    fn sentence(source: &str, word: usize) -> Range<usize> {
        let mut start = 0;
        let mut end = source.len();
        for token in source.split_whitespace() {
            let offset = token.as_ptr() as usize - source.as_ptr() as usize;
            let last = token
                .strip_suffix(['"', '”', '\'', ')', ']'])
                .unwrap_or(token);
            if last.ends_with(['.', '!', '?']) {
                if offset >= word {
                    end = offset + token.len();
                    break;
                }
                start = offset + token.len();
            }
        }
        start += source[start..end].len() - source[start..end].trim_start().len();
        start..end
    }

    pub(super) fn view(self, view: TextView) -> TextView {
        const PROSE: &str = "tarcsweb-reading-prose";
        view.text_color(self.dim)
            .markdown_block_parser(|node, context| {
                if !matches!(node, markdown_ast::Node::Paragraph(_) | markdown_ast::Node::Heading(_)) {
                    return None;
                }
                let raw = context.node_source(node)?;
                if raw.contains("{{") || raw.contains("![") {
                    return None;
                }
                let (mut block, references) = if Self::has_reference_link(node) {
                    let position = node.position()?;
                    let blocks = parse_markdown(
                        context.source(),
                        Arc::new(MarkdownExtensions::default()),
                    ).ok()?;
                    let mut references = Vec::new();
                    let mut block = None;
                    Self::reference_block(&blocks, position.start.offset, &mut block, &mut references);
                    (block?, references)
                } else {
                    let mut blocks = parse_markdown(raw, Arc::new(MarkdownExtensions::default())).ok()?;
                    if blocks.len() != 1 {
                        return None;
                    }
                    (blocks.pop()?, Vec::new())
                };
                let paragraph = match &mut block {
                    BlockNode::Paragraph(paragraph) | BlockNode::Heading { children: paragraph, .. } => paragraph,
                    _ => return None,
                };
                if paragraph
                    .children()
                    .iter()
                    .any(|run| run.as_custom().is_some() || run.as_image().is_some())
                {
                    return None;
                }
                let text: String = paragraph.children().iter().map(|run| run.text()).collect();
                *paragraph = std::mem::take(paragraph).with_leaf_key(0);
                Some(
                    MarkdownNode::new(PROSE, (block, references))
                        .text(text)
                        .markdown(raw.to_owned()),
                )
            })
            .markdown_block_renderer(PROSE, move |node, window, cx| {
                let (block, references) = node.data::<ReadingBlock>().expect("reading prose block");
                let text = node.as_text();
                let range = node
                    .source_range()
                    .and_then(|source| self.document.range_for_source(source))
                    .filter(|range| self.document.as_str().get(range.clone()) == Some(text));
                let active = range.as_ref()
                    .filter(|range| range.contains(&self.word.start))
                    .map(|range| {
                        self.word.start - range.start..self.word.end.min(range.end) - range.start
                    });
                let context = references.iter().fold(RenderContext::from_app(cx), |context, link| {
                    context.with_link_reference(link.identifier.clone().unwrap_or_default(), link.clone())
                });
                let scale = self.scale;
                let style = context
                    .style()
                    .clone()
                    .with_link(self.dim)
                    .with_heading(move |level| {
                        gpui::StyleRefinement::default()
                            .text_size(super::markdown::reply_heading_size(level, scale))
                            .line_height(gpui::relative(1.3))
                            .font_weight(gpui::FontWeight::BOLD)
                    })
                    .with_inline_code(gpui::HighlightStyle {
                        background_color: Some(self.soft),
                        ..Default::default()
                    })
                    .with_inline_code_style(
                        gpui::StyleRefinement::default()
                            .font_family(crate::theme::CODE_FONT)
                            .rounded(px(5.))
                            .px(px(4.)),
                    );
                let mut colors = vec![(0..text.len(), self.dim)];
                if let Some(word) = &active {
                    let sentence = Self::sentence(text, word.start);
                    colors.push((sentence, self.ink));
                }
                let context = context.with_style(style).with_foreground_ranges(0, colors);
                let element = block.render(
                    0,
                    FlowPosition::at(&[block], 0, true),
                    &context,
                    window,
                    cx,
                );
                div()
                    .id(("reading-prose", node.source_range().map_or(0, |range| range.start)))
                    .when(matches!(block, BlockNode::Heading { .. }) && node.source_range().is_some_and(|range| range.start > 0), |heading| {
                        heading.pt(super::markdown::reply_heading_margin(window))
                    })
                    .child(ReadingLeaf {
                        element,
                        highlight: active.map(|word| (word, self.fill)),
                        leaf: range.map(|range| (range.start, self.leaves.clone())),
                    })
            })
    }

    fn has_reference_link(node: &markdown_ast::Node) -> bool {
        matches!(node, markdown_ast::Node::LinkReference(_))
            || node
                .children()
                .is_some_and(|children| children.iter().any(Self::has_reference_link))
    }

    fn reference_block(
        blocks: &[BlockNode],
        start: usize,
        found: &mut Option<BlockNode>,
        references: &mut Vec<LinkMark>,
    ) {
        for block in blocks {
            match block {
                BlockNode::Root { children, .. }
                | BlockNode::Blockquote { children, .. }
                | BlockNode::List { children, .. }
                | BlockNode::ListItem { children, .. } => {
                    Self::reference_block(children, start, found, references);
                }
                BlockNode::Definition { identifier, url, title, .. }
                    if !references.iter().any(|link| link.identifier.as_ref() == Some(identifier)) =>
                {
                    references.push(LinkMark {
                        url: url.clone(),
                        title: title.clone(),
                        identifier: Some(identifier.clone()),
                    });
                }
                BlockNode::Paragraph(_) | BlockNode::Heading { .. }
                    if block.span().is_some_and(|span| span.start == start) =>
                {
                    *found = Some(block.clone());
                }
                _ => {}
            }
        }
    }
}

struct ReadingLeaf {
    element: AnyElement,
    highlight: Option<(Range<usize>, gpui::Hsla)>,
    leaf: Option<(usize, Entity<ReadingLeaves>)>,
}

impl IntoElement for ReadingLeaf {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for ReadingLeaf {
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
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let decorations = self.highlight.clone().map_or_else(Default::default, |highlight| {
            [(0, vec![highlight])].into()
        });
        let (_, mut leaves) = collect_leaf_geometry(decorations, || {
            self.element.prepaint(window, cx);
        });
        let Some(leaf) = leaves.remove(&0) else {
            return;
        };
        if let Some((word, _)) = &self.highlight {
            let line = Bounds::new(
                leaf.position_for_index(word.start),
                gpui::size(px(1.), leaf.line_height()),
            );
            let viewport = window.content_mask().bounds;
            if line.top() < viewport.top() || line.bottom() > viewport.bottom() {
                window.request_autoscroll(line);
            }
        }
        if let Some((start, leaves)) = &self.leaf {
            leaves.read(cx).0.borrow_mut().insert(*start, leaf);
        }
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(window, cx);
    }
}

pub(crate) struct ConversationReading {
    row: Option<SharedString>,
    word: usize,
    wpm: u64,
    finished: bool,
    started: Instant,
    full_screen: bool,
    guided_started: bool,
    one_word: bool,
    lens: bool,
    lens_down: Rc<Cell<Option<Point<Pixels>>>>,
    lens_click: Rc<Cell<Option<Point<Pixels>>>>,
    focus: Option<FocusHandle>,
    playback: Option<Task<()>>,
    inline_visible: Rc<Cell<bool>>,
}

impl Default for ConversationReading {
    fn default() -> Self {
        Self {
            row: None,
            word: 0,
            wpm: 240,
            finished: false,
            started: Instant::now(),
            full_screen: false,
            guided_started: false,
            one_word: false,
            lens: false,
            lens_down: Rc::default(),
            lens_click: Rc::default(),
            focus: None,
            playback: None,
            inline_visible: Rc::default(),
        }
    }
}

impl Desktop {
    pub(crate) fn stop_conversation_reading(&mut self) {
        self.conversation_reading.row = None;
        self.conversation_reading.playback = None;
        self.conversation_reading.focus = None;
        self.conversation_reading.full_screen = false;
        self.conversation_reading.guided_started = false;
        self.conversation_reading.lens = false;
        self.conversation_reading.lens_down.set(None);
        self.conversation_reading.lens_click.set(None);
    }

    pub(super) fn reading_chip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.conversation_reading.lens {
            return None;
        }
        let p = self.palette;
        Some(
            div()
                .id("reading-lens")
                .role(Role::Status)
                .flex()
                .h(px(32.))
                .items_center()
                .gap(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.line)
                .bg(p.surface)
                .pl(px(12.))
                .pr(px(3.))
                .text_size(self.text_scale.size(crate::theme::TypeRole::Ui))
                .text_color(p.muted)
                .child(div().size(px(7.)).rounded_full().bg(p.accent))
                .child(tr("Reading lens"))
                .child(
                    super::action("dismiss-reading-lens", "Turn off reading lens")
                        .icon(crate::dock::path_icon(12, "M3 3l6 6m0-6L3 9"))
                        .size(px(26.))
                        .rounded(px(7.))
                        .tooltip(tr("Turn off (Esc or middle-click)"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.close_reading_lens(cx);
                        })),
                )
                .relative()
                .child(self.protect_lens_click())
                .into_any_element(),
        )
    }

    pub(super) fn reading_lens_active(&self) -> bool {
        self.conversation_reading.lens
    }

    pub(super) fn toggle_reading_lens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversation_reading.lens {
            self.close_reading_lens(cx);
        } else {
            self.conversation_reading.lens = true;
            self.conversation_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn close_reading_lens(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.conversation_reading.lens) {
            self.conversation_reading.lens_click.set(None);
            cx.notify();
        }
    }

    pub(super) fn protect_lens_click(&self) -> impl IntoElement + use<> {
        let click = self.conversation_reading.lens_click.clone();
        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
            let bounds = bounds.intersect(&window.content_mask().bounds);
            let click = click.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                    && bounds.contains(&event.position)
                {
                    click.set(Some(event.position));
                }
            });
        }).absolute().inset_0()
    }

    pub(super) fn dismiss_lens_on_outside_click(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let down = self.conversation_reading.lens_down.clone();
        let click = self.conversation_reading.lens_click.clone();
        let desktop = cx.weak_entity();
        gpui::canvas(|_, _, _| (), move |_, _, window, _| {
            let start = down.clone();
            let protected = click.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    protected.set(None);
                    start.set((!crate::shell::modal_open(window, cx)).then_some(event.position));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                if let Some(start) = down.take()
                    && (start.x - event.position.x).abs() < px(4.)
                    && (start.y - event.position.y).abs() < px(4.)
                {
                    let position = event.position;
                    let click = click.clone();
                    let desktop = desktop.clone();
                    window.defer(cx, move |window, cx| {
                        if click.get() != Some(position) && !crate::shell::modal_open(window, cx) {
                            let _ = desktop.update(cx, |app, cx| app.close_reading_lens(cx));
                        }
                    });
                }
            });
        }).absolute().inset_0()
    }

    pub(super) fn reader_mark(&self, id: &str) -> Option<super::find::TextMark> {
        let reading = &self.conversation_reading;
        (!reading.full_screen && reading.row.as_deref() == Some(id))
            .then_some(super::find::TextMark::Read { word: reading.word })
    }

    pub(super) fn inline_reading_visibility(&self) -> Option<Rc<Cell<bool>>> {
        let reading = &self.conversation_reading;
        (reading.row.is_some() && !reading.full_screen).then(|| reading.inline_visible.clone())
    }

    pub(super) fn finish_reading(&mut self, id: &str, word: usize, cx: &mut Context<Self>) {
        let reading = &mut self.conversation_reading;
        if reading.row.as_deref() == Some(id) && reading.word == word && !reading.finished {
            reading.playback = None;
            reading.word = word.saturating_sub(1);
            reading.finished = true;
            cx.notify();
        }
    }

    pub(super) fn reading_paint_state(&self) -> (Instant, bool) {
        let reading = &self.conversation_reading;
        (reading.started, reading.full_screen)
    }

    fn play_reading(&mut self, window: &Window, cx: &mut Context<Self>) {
        let reading = &mut self.conversation_reading;
        if reading.playback.take().is_some() {
            cx.notify();
            return;
        }
        if reading.finished {
            reading.word = 0;
            reading.finished = false;
        }
        if !reading.guided_started {
            reading.started = Instant::now();
            reading.guided_started = true;
        }
        self.list.pause_following_tail();
        reading.inline_visible.set(true);
        let interval = Duration::from_millis(60_000 / reading.wpm);
        reading.playback = Some(cx.spawn_in(window, async move |app, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let more = app
                    .update_in(cx, |app, window, cx| {
                        if !app.conversation_reading.full_screen
                            && !app.conversation_reading.inline_visible.get()
                        {
                            app.stop_conversation_reading();
                            cx.notify();
                            return false;
                        }
                        if window.is_window_active()
                            && (app.conversation_reading.full_screen
                                || !crate::shell::modal_open(window, cx))
                        {
                            app.conversation_reading.word += 1;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn reading_toolbar(
        &self,
        id: SharedString,
        source: SharedString,
        entity: &Entity<Self>,
        compact: bool,
    ) -> AnyElement {
        self.reading_controls(id, source, entity, false, compact)
    }

    fn reading_controls(
        &self,
        id: SharedString,
        source: SharedString,
        entity: &Entity<Self>,
        full_screen: bool,
        compact: bool,
    ) -> AnyElement {
        if self.conversation_reading.row.as_ref() != Some(&id)
            || self.conversation_reading.full_screen != full_screen
        {
            let app = entity.downgrade();
            return super::reply_action_style(
                super::action("guided-read", "Guided reading here"),
                self.palette,
            )
                .gap(px(5.))
                .child(div().text_size(px(10.)).child("▸"))
                .when(!compact, |button| button.child(
                    div()
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .child(tr("Read##verb")),
                ))
                .w(px(if compact { 22. } else { 56. }))
                .h(px(22.))
                .px_0()
                .tooltip(tr("Guided reading here"))
                .on_click(move |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.start_reading_at(id.clone(), 0, window, cx);
                    });
                })
                .into_any_element();
        }
        let speed = self.conversation_reading.wpm;
        let play = if self.conversation_reading.finished {
            tr("Read again")
        } else if self.conversation_reading.playback.is_some() {
            tr("Pause")
        } else if full_screen && !self.conversation_reading.guided_started {
            tr("Guided read")
        } else if full_screen {
            tr("Resume")
        } else {
            tr("Play")
        };
        let app = entity.downgrade();
        let close = app.clone();
        let play_app = app.clone();
        let keys = app.clone();
        let continue_reading = app.clone();
        let buttons = div()
            .id("reading-toolbar")
            .role(Role::Toolbar)
            .aria_label(tr("Guided reading"))
            .key_context("ConversationReader")
            .track_focus(
                self.conversation_reading
                    .focus
                    .as_ref()
                    .expect("active reading has focus"),
            )
            .on_action(move |_: &ToggleReading, window, cx: &mut App| {
                let _ = keys.update(cx, |app, cx| app.play_reading(window, cx));
            })
            .on_action(move |_: &CloseConversationFind, window, cx: &mut App| {
                cx.stop_propagation();
                if full_screen {
                    close_focus(window, cx);
                } else {
                    let _ = close.update(cx, |app, cx| {
                        app.stop_conversation_reading();
                        app.conversation_focus.focus(window, cx);
                        cx.notify();
                    });
                }
            })
            .flex()
            .when(!full_screen, |el| el.flex_col())
            .when(full_screen, |el| el.flex_wrap().justify_end().min_w_0())
            .items_center()
            .gap(px(3.));
        let play = super::action("reading-play", play)
            .when(full_screen, |button| {
                button.primary().child(if self.conversation_reading.playback.is_some() { "Ⅱ" } else { "▸" })
            })
            .label(if !full_screen && self.conversation_reading.finished { tr("Again") } else { play })
            .tooltip(format!("{play} (Space)"))
            .on_click(move |_, window, cx| {
                let _ = play_app.update(cx, |app, cx| app.play_reading(window, cx));
            });
        let speed_label = || div()
            .text_size(self.text_scale.reading_size(TypeRole::Caption))
            .whitespace_nowrap()
            .text_color(self.palette.muted)
            .child(format!("{speed} {}", tr("wpm")));
        let (buttons, full_play) = if full_screen {
            let mode = div().flex().rounded(px(8.)).bg(self.palette.soft).children(
                [(false, tr("Follow")), (true, tr("One word"))].into_iter().map(|(one_word, label)| {
                    let app = app.clone();
                    super::action(label, label)
                        .label(label)
                        .selected(self.conversation_reading.one_word == one_word)
                        .on_click(move |_, _, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.conversation_reading.one_word = one_word;
                                cx.notify();
                            });
                        })
                }),
            );
            (buttons.child(mode), Some(play))
        } else {
            (buttons.child(play).child(speed_label()), None)
        };
        let buttons = [(false, tr("Slower"), "−"), (true, tr("Faster"), "+")]
            .into_iter()
            .fold(buttons, |element, (faster, title, label)| {
                let app = app.clone();
                element.when(full_screen && faster, |el| el.child(speed_label())).child(
                    super::action(title, title)
                        .label(label)
                        .tooltip(title)
                        .on_click(move |_, window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                let reading = &mut app.conversation_reading;
                                reading.wpm = if faster {
                                    (reading.wpm + 20).min(1000)
                                } else {
                                    reading.wpm.saturating_sub(20).max(60)
                                };
                                if reading.playback.take().is_some() {
                                    app.play_reading(window, cx);
                                }
                                cx.notify();
                            });
                        }),
                )
            });
        buttons
            .children(full_play)
            .children((!full_screen).then(|| {
                super::action("reading-full", "Continue full screen")
                    .label("⤢")
                    .on_click(move |_, window, cx| {
                        let _ = continue_reading.update(cx, |app, cx| {
                            app.expand_reading(source.clone(), window, cx);
                        });
                    })
            }))
            .children((!full_screen).then(|| {
                super::action("reading-stop", "Stop reading")
                    .label(tr("Stop"))
                    .tooltip(tr("Stop reading (Esc)"))
                    .on_click(move |_, window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            app.stop_conversation_reading();
                            app.conversation_focus.focus(window, cx);
                            cx.notify();
                        });
                    })
            }))
            .into_any_element()
    }

    fn expand_reading(
        &mut self,
        source: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.conversation_reading.row.clone() else {
            return;
        };
        self.show_reply_reader(row, source, true, window, cx);
    }

    pub(super) fn open_reply_reader(
        &mut self,
        row: SharedString,
        source: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_conversation_reading();
        self.conversation_reading.row = Some(row.clone());
        self.conversation_reading.word = 0;
        self.conversation_reading.finished = false;
        self.conversation_reading.focus = Some(cx.focus_handle());
        self.show_reply_reader(row, source, false, window, cx);
    }

    fn show_reply_reader(
        &mut self,
        row: SharedString,
        source: SharedString,
        from_inline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.conversation_reading.full_screen = true;
        let focus = self.conversation_reading.focus.clone();
        let desktop = cx.weak_entity();
        let controls = desktop.clone();
        let close = desktop.clone();
        let toolbar_row = row.clone();
        let toolbar_source = source.clone();
        let palette = self.palette;
        let scroll = ScrollHandle::new();
        let follow = scroll.clone();
        let overlay = FocusOverlay::new(tr("Reading"), palette, FocusMode::Text, move |stage, _, cx| {
            let scale = stage.text_size.map_or(1., |size| f32::from(size) / 16.);
            div().id("guided-reader").role(Role::Document).children(desktop.upgrade().map(|entity| {
                let reading = &entity.read(cx).conversation_reading;
                let started = reading.guided_started;
                let word = reading.word;
                if reading.one_word && started {
                    return OneWord {
                        source: source.clone(),
                        row: row.clone(),
                        desktop: desktop.clone(),
                        word,
                    }.into_any_element();
                }
                let follow = follow.clone();
                super::find::MessageText {
                    tint_source: Vec::new(),
                    stretch_opened: None,
                    source: source.clone(),
                    mark: started.then_some(super::find::TextMark::Read { word }),
                    raw_find_share: None,
                    desktop: desktop.clone(),
                    row: row.clone(),
                    hang: px(0.),
                    view: move |view: TextView, _: &App, _: &RenderedText, reading: Option<f32>| {
                        super::markdown::style_markdown_frames(
                            view, false, palette, scale, 1. - reading.unwrap_or_default() * 0.5,
                        )
                        .on_reveal(move |bounds, window, cx| {
                            let viewport = follow.bounds();
                            let y = bounds.center().y - viewport.top();
                            if y < viewport.size.height * 0.38 || y > viewport.size.height * 0.62 {
                                let mut offset = follow.offset();
                                offset.y = (offset.y + viewport.size.height * 0.5 - y)
                                    .clamp(-follow.max_offset().y, px(0.));
                                if offset != follow.offset() {
                                    let follow = follow.clone();
                                    window.defer(cx, move |window, _| {
                                        follow.set_offset(offset);
                                        window.refresh();
                                    });
                                }
                            }
                        })
                    },
                }.into_any_element()
            }))
        })
        .track_scroll(scroll)
        .actions(move |_, cx| {
            div().children(controls.upgrade().map(|entity| {
                entity.read(cx).reading_controls(
                    toolbar_row.clone(), toolbar_source.clone(), &entity, true, false,
                )
            }))
        })
        .on_close(move |window, cx| {
            let _ = close.update(cx, |app, cx| {
                app.stop_conversation_reading();
                if from_inline {
                    app.conversation_focus.focus(window, cx);
                }
                cx.notify();
            });
        });
        open_focus(overlay, window, cx);
        if let Some(focus) = focus {
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn reveal_reading_line(&self, id: &str, bounds: Bounds<Pixels>) {
        if self.conversation_reading.full_screen
            || self.conversation_reading.row.as_deref() != Some(id)
        {
            return;
        }
        let viewport = self.list.viewport_bounds();
        let relative = bounds.center().y - viewport.top();
        if relative >= viewport.size.height * 0.38 && relative <= viewport.size.height * 0.62 {
            return;
        }
        let delta = relative - viewport.size.height * 0.5;
        let old = self.list.scroll_px_offset_for_scrollbar().y;
        let end = self.list.max_offset_for_scrollbar().y;
        self.list
            .set_offset_from_scrollbar(point(px(0.), (old - delta).clamp(-end, px(0.))));
    }

    // As the web's Find: a current match under the 72 px top fade or near the bottom moves to 35% of the view.
    pub(super) fn reveal_find_line(&mut self, id: &str, bounds: Bounds<Pixels>) -> bool {
        if self.conversation_find.block_reveal.is_some() || !matches!(
            self.conversation_find.text_mark(id),
            Some(super::find::TextMark::Find { selected: Some(_), .. })
        ) || !self.conversation_find.park(bounds)
        {
            return false;
        }
        self.park_find_bounds(bounds)
    }

    pub(super) fn park_find_bounds(&mut self, bounds: Bounds<Pixels>) -> bool {
        let viewport = self.list.viewport_bounds();
        if bounds.top() >= viewport.top() + px(90.) && bounds.bottom() <= viewport.bottom() - px(40.) {
            return false;
        }
        let delta = bounds.top() - viewport.top() - viewport.size.height * 0.35;
        let old = self.list.scroll_px_offset_for_scrollbar().y;
        let end = self.list.max_offset_for_scrollbar().y;
        self.list
            .set_offset_from_scrollbar(point(px(0.), (old - delta).clamp(-end, px(0.))));
        true
    }
}

#[derive(IntoElement)]
struct OneWord {
    source: SharedString,
    row: SharedString,
    desktop: gpui::WeakEntity<Desktop>,
    word: usize,
}

impl RenderOnce for OneWord {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("single-word-document", cx, |_, cx| {
            TextViewState::markdown(&self.source, cx)
        });
        let document = state.read(cx).rendered_text();
        let words = window.use_keyed_state("single-word-ranges", cx, |_, _| ReadingWords::default());
        let (word, exhausted) = words.update(cx, |words, _| {
            words.prepare(&document);
            let ranges = words.ranges();
            let word = ranges.get(self.word).or_else(|| ranges.last());
            (
                word.map_or("", |range| &document.as_str()[range.clone()]).to_owned(),
                self.word >= ranges.len(),
            )
        });
        if exhausted && document.source() == self.source.as_ref() {
            window.defer(cx, move |_, cx| {
                let _ = self.desktop.update(cx, |app, cx| {
                    app.finish_reading(&self.row, self.word, cx);
                });
            });
        }
        div().w_full().text_center().text_size(px(36.)).line_height(px(52.)).child(word)
    }
}

// The web's `.say` shrinks to its widest block and floats Read at that edge. None keeps the column edge.
pub(super) fn reply_content_width(source: &str, scale: f32, window: &mut Window) -> Option<Pixels> {
    let body = window.text_style().font();
    let mono = gpui::font(crate::theme::CODE_FONT);
    let size = 18. * scale;
    let measure = |text: &str, font: &gpui::Font, bold: bool, size: f32| {
        if text.is_empty() {
            return 0.;
        }
        let mut font = font.clone();
        if bold {
            font.weight = gpui::FontWeight::BOLD;
        }
        let run = gpui::TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None).width;
        f32::from(width)
    };
    let mut inline = |text: &str, size: f32, heading: bool| {
        let (mut width, mut plain, mut bold) = (0., String::new(), heading);
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => plain.extend(chars.next()),
                '`' => {
                    width += measure(&std::mem::take(&mut plain), &body, bold, size);
                    let code: String = chars.by_ref().take_while(|ch| *ch != '`').collect();
                    width += measure(&code, &mono, false, size * 0.875) + size * 0.6;
                }
                '*' | '_' if chars.peek() == Some(&ch) => {
                    chars.next();
                    width += measure(&std::mem::take(&mut plain), &body, bold, size);
                    bold = !bold || heading;
                }
                '*' => {}
                '[' => {
                    let label: String = chars.by_ref().take_while(|ch| *ch != ']').collect();
                    plain.push_str(&label);
                    if chars.peek() == Some(&'(') {
                        chars.by_ref().take_while(|ch| *ch != ')').for_each(drop);
                    }
                }
                ch => plain.push(ch),
            }
        }
        width + measure(&plain, &body, bold, size)
    };
    let (mut widest, mut paragraph, mut indent) = (0f32, String::new(), 0f32);
    let mut fence: Option<(char, usize, usize)> = None;
    let code_width = |chars: usize| {
        let font = (13. * scale).max(12.);
        (chars as f32 * 0.6 * font + 66.).max(520.)
    };
    let flush = |paragraph: &mut String, indent: f32, widest: &mut f32, inline: &mut dyn FnMut(&str, f32, bool) -> f32| {
        if !paragraph.is_empty() {
            *widest = widest.max(indent + inline(paragraph, size, false));
            paragraph.clear();
        }
    };
    for line in source.lines() {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|ch| matches!(ch, '`' | '~'));
        let run = marker.map_or(0, |marker| trimmed.chars().take_while(|ch| *ch == marker).count());
        if let Some((open, length, longest)) = &mut fence {
            if marker == Some(*open) && run >= *length && trimmed[run..].trim().is_empty() {
                widest = widest.max(code_width(*longest));
                fence = None;
            } else {
                *longest = (*longest).max(line.chars().count());
            }
            continue;
        }
        if run >= 3 {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            fence = marker.map(|marker| (marker, run, 1));
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            continue;
        }
        // A Markdown image on its own line renders at most 320 px wide.
        if trimmed.starts_with("![") && trimmed.ends_with(')') && trimmed.matches("![").count() == 1 {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            widest = widest.max(320.);
            continue;
        }
        if trimmed.starts_with(['<', '!', '$'])
            || trimmed.contains("{{")
            || trimmed.contains("![")
            || line.starts_with('\t')
        {
            return None;
        }
        if trimmed.starts_with('|') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            widest = widest.max(520.);
            continue;
        }
        let level = trimmed.bytes().take_while(|byte| *byte == b'#').count();
        if (1..=6).contains(&level) && trimmed[level..].starts_with(' ') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            let heading = [24., 21., 18., 16., 16., 16.][level - 1] * scale;
            widest = widest.max(inline(trimmed[level..].trim(), heading, true));
            continue;
        }
        if trimmed.len() >= 3 && trimmed.chars().all(|ch| matches!(ch, '-' | '*' | '_' | ' ')) {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            continue;
        }
        let depth = (line.len() - trimmed.len()) as f32 / 2.;
        let item = trimmed
            .strip_prefix(['-', '*', '+'])
            .or_else(|| {
                let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
                (digits > 0).then(|| trimmed[digits..].strip_prefix(['.', ')'])).flatten()
            })
            .filter(|rest| rest.starts_with(' '));
        if let Some(rest) = item {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            indent = (depth + 1.) * 28. * scale;
            paragraph.push_str(rest.trim());
        } else if let Some(rest) = trimmed.strip_prefix('>') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            indent = 20. * scale;
            paragraph.push_str(rest.trim());
        } else {
            if paragraph.is_empty() {
                indent = if depth > 0. { (depth + 1.) * 28. * scale } else { 0. };
            } else {
                paragraph.push(' ');
            }
            paragraph.push_str(trimmed);
        }
        if line.ends_with("  ") || line.ends_with('\\') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
        }
    }
    if let Some((_, _, longest)) = fence {
        widest = widest.max(code_width(longest));
    }
    flush(&mut paragraph, indent, &mut widest, &mut inline);
    (widest > 0.).then(|| px(widest.ceil() + 2.))
}

impl Desktop {
    pub(super) fn start_reading_at(
        &mut self,
        id: SharedString,
        word: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conversation_reading.row.as_ref() != Some(&id) {
            self.conversation_reading.started = Instant::now();
        }
        self.close_conversation_find(window, cx);
        self.stop_conversation_reading();
        self.conversation_reading.row = Some(id);
        self.conversation_reading.word = word;
        self.conversation_reading.finished = false;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.conversation_reading.focus = Some(focus);
        self.play_reading(window, cx);
    }
}

// Right-click on a finished reply reads from the word under the pointer, as the web's bindInlineMenu.
// Kit has no point-to-text API, so a synthetic double-click lets the text view pick the word.
pub(super) fn read_from_click(
    desktop: gpui::WeakEntity<Desktop>,
    text: gpui::WeakEntity<gpui_component::text::TextViewState>,
    id: SharedString,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    window.defer(cx, move |window, cx| {
        let Some(text) = text.upgrade() else {
            return;
        };
        let readable = desktop.upgrade().is_some_and(|app| {
            let app = app.read(cx);
            let transcript = &app.store.active.transcript;
            !app.conversation_reading.full_screen
                && transcript.reveal_index(&id).is_some_and(|index| {
                    transcript.rows[index].kind == super::Kind::Assistant
                        && transcript.live != Some(index)
                })
        });
        if !readable
            || gpui_base::TextSelection::has_selection(window, cx)
            || !text.read(cx).selected_text().trim().is_empty()
        {
            return;
        }
        let modifiers = gpui::Modifiers::default();
        window.dispatch_event(
            gpui::PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 2,
                first_mouse: false,
            }),
            cx,
        );
        let word = {
            let view = text.read(cx);
            let document = view.rendered_text();
            let mut words = ReadingWords::default();
            words.prepare(&document);
            let selected = view
                .selected_source_range()
                .and_then(|source| document.range_for_source(source));
            let mut hits = words.ranges().iter().enumerate().filter(|(_, word)| {
                selected.as_ref().is_none_or(|range| {
                    word.start < range.end && range.start < word.end
                })
            });
            match (hits.next(), hits.next()) {
                (Some((index, _)), None) if selected.is_some() => Some(index),
                _ => {
                    // The inline flow can report the selected word before its source range.
                    let selected_text = view.selected_text();
                    let needle = selected_text.trim();
                    let mut matches = words
                        .ranges()
                        .iter()
                        .enumerate()
                        .filter(|(_, word)| {
                            selected.as_ref().is_none_or(|range| {
                                word.start < range.end && range.start < word.end
                            }) && document.as_str()[(*word).clone()]
                                .trim_matches(|ch: char| ch.is_ascii_punctuation())
                                == needle
                        });
                    (!needle.is_empty()).then(|| matches.next()).flatten()
                        .filter(|_| matches.next().is_none())
                        .map(|(index, _)| index)
                }
            }
        };
        // Cleared before the release, so the quote toolbar never sees the word selected.
        text.update(cx, |view, cx| view.clear_selection(cx));
        // The release lands off-window so no button under the pointer sees a click.
        window.dispatch_event(
            gpui::PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: point(px(-10_000.), px(-10_000.)),
                modifiers,
                click_count: 2,
            }),
            cx,
        );
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers,
            }),
            cx,
        );
        if let Some(word) = word {
            let _ = desktop.update(cx, |app, cx| app.start_reading_at(id, word, window, cx));
        }
    });
}
