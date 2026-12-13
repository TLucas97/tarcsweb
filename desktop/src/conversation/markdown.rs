use crate::i18n::{tr, trf};
use super::{
    Row, copy_button,
    images::{ConversationImage, Images},
    stretch, toggle_button,
};
use crate::{
    blocks::{BlockContext, InPlaceFind, render_occurrence, render_table_card},
    protocol::{Align, TableSpec},
    shell::Desktop,
    theme::{CODE_FONT, Palette, TypeRole, block_motion, focus_overlay::{FocusMode, FocusOverlay, open_focus}},
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClipboardItem, ElementId, Entity, Font, HighlightStyle, HitboxBehavior,
    ImageSource, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, Overflow, ParentElement, Pixels, Point, RenderOnce, Role, ShapedLine,
    SharedString, Size, StatefulInteractiveElement, StyleRefinement, Styled, StyledImage, TextRun,
    WeakEntity, Window, canvas, div, fill, img, point, px, rems, size,
};
use gpui_component::{
    ActiveTheme as _,
    button::{Button, ButtonVariants},
    text::{
        InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
        MarkdownPlugin, RenderedText, TextView, TextViewState, TextViewStyle, markdown_ast,
    },
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    fmt::Write as _,
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Arc,
};

#[path = "figures.rs"]
mod figures;

const MARKDOWN_PARAGRAPH_GAP: f32 = 0.75;
const CODE_GUTTER: Pixels = px(46.);

struct MarkdownSource {
    session: String,
    id: SharedString,
    raw: SharedString,
    open: HashSet<SharedString>,
    live: bool,
    prepared: PreparedSource,
}

#[derive(Clone)]
pub(super) struct PreparedSource {
    text: SharedString,
    tints: Vec<(usize, std::ops::Range<usize>)>,
    pub(super) shown: SharedString,
    features: MarkdownFeatures,
    shorts: Option<Arc<std::collections::HashMap<usize, String>>>,
}

/// Values kept after their element unmounts, keyed by the element's path, so a row scrolled back
/// into view or a session switched back to reuses its parse and highlights.
pub(super) struct Retained<V> {
    entries: std::collections::HashMap<gpui::GlobalElementId, (V, u64, usize)>,
    clock: u64,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl<V: Clone> Retained<V> {
    pub(super) fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { entries: Default::default(), clock: 0, bytes: 0, max_entries, max_bytes }
    }

    pub(super) fn get(&self, key: &gpui::GlobalElementId) -> Option<&V> {
        self.entries.get(key).map(|(value, _, _)| value)
    }

    pub(super) fn keep(&mut self, key: gpui::GlobalElementId, value: V, bytes: usize) {
        self.clock += 1;
        if let Some((_, _, old)) = self.entries.insert(key, (value, self.clock, bytes)) {
            self.bytes -= old;
        }
        self.bytes += bytes;
        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, (_, at, _))| *at).map(|(key, _)| key.clone()) else {
                break;
            };
            if let Some((_, _, size)) = self.entries.remove(&oldest) {
                self.bytes -= size;
            }
        }
    }
}

// A retained text view state holds its parsed document and layout on top of the source.
pub(super) const RETAINED_OVERHEAD: usize = 4096;

thread_local! {
    static RETAINED_CODE: RefCell<Retained<(SharedString, Entity<TextViewState>)>> =
        RefCell::new(Retained::new(64, 4 << 20));
}

struct CodeState {
    source: SharedString,
    state: Entity<TextViewState>,
    _observe: gpui::Subscription,
}

/// A highlighted code block's text view state, kept across unmounts while its code is unchanged.
fn retained_code(source: SharedString, window: &mut Window, cx: &mut App) -> Entity<TextViewState> {
    let key = window.with_global_id("highlighted-code".into(), |id, _| id.clone());
    let lookup = key.clone();
    let initial = source.clone();
    let slot = window.use_keyed_state("highlighted-code", cx, move |_, cx| {
        let kept = RETAINED_CODE.with_borrow(|retained| {
            retained.get(&lookup).filter(|(text, _)| *text == initial).map(|(_, state)| state.clone())
        });
        let state = kept.unwrap_or_else(|| cx.new(|cx| TextViewState::markdown(&initial, cx)));
        CodeState {
            _observe: cx.observe(&state, |_, _, cx| cx.notify()),
            source: initial,
            state,
        }
    });
    let state = slot.update(cx, |slot, cx| {
        if slot.source != source {
            slot.state.update(cx, |state, cx| state.set_text(&source, cx));
            slot.source = source.clone();
        }
        slot.state.clone()
    });
    let bytes = source.len() + RETAINED_OVERHEAD;
    RETAINED_CODE.with_borrow_mut(|retained| retained.keep(key, (source, state.clone()), bytes));
    state
}

#[derive(Clone, Copy)]
struct MarkdownFeatures {
    stretch: bool,
    images: bool,
    embedded_images: bool,
    cards: bool,
    long_code: bool,
    code: bool,
}

impl MarkdownFeatures {
    fn scan(source: &str) -> Self {
        let fence = source.contains("```") || source.contains("~~~");
        Self {
            stretch: source.contains(stretch::LINK),
            images: source.contains("![")
                || source.match_indices('.').any(|(at, _)| {
                    [".png", ".jpeg", ".jpg", ".webp", ".gif"]
                        .iter()
                        .any(|ext| {
                            source
                                .get(at..at + ext.len())
                                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(ext))
                        })
                }),
            embedded_images: source.contains("data:image/"),
            cards: fence
                && source.lines().any(|line| {
                    let line = line.trim_start();
                    (line.starts_with("```") || line.starts_with("~~~"))
                        && matches!(
                            line.trim_start_matches(['`', '~']).trim(),
                            "ui" | "show_table" | "mcp__app__show_table"
                        )
                }),
            long_code: fence && source.lines().nth(42).is_some(),
            code: fence,
        }
    }
}

enum UiFence {
    Pending(Option<String>),
    Topic(String),
    Ready(Value),
    Invalid(String),
}

// The words a card shows, one value per line in spec order; style keys such as `type` or `tone` are left out.
fn ui_plain_text(data: &Value) -> String {
    fn walk(value: &Value, key: Option<&str>, lines: &mut Vec<String>) {
        const STYLE: &[&str] = &["type", "tone", "state", "status", "kind", "direction", "accent", "lang", "unit", "color"];
        match value {
            Value::String(text) if !key.is_some_and(|key| STYLE.contains(&key)) && !text.trim().is_empty() => {
                lines.push(text.trim().to_owned());
            }
            Value::Number(number) => lines.push(number.to_string()),
            Value::Array(items) => items.iter().for_each(|item| walk(item, key, lines)),
            Value::Object(map) => map.iter().for_each(|(key, value)| walk(value, Some(key), lines)),
            _ => {}
        }
    }
    let mut lines = Vec::new();
    walk(data, None, &mut lines);
    lines.join("\n")
}

thread_local! {
    // The list only requests visible rows and its overscan. GPUI drops their layout states on unmount.
    static RECENT_MARKDOWN: RefCell<VecDeque<MarkdownSource>> = const { RefCell::new(VecDeque::new()) };
}

pub(super) fn visible_source(session: &str, row: &Row, live: bool) -> PreparedSource {
    let prepare = || {
        let raw: SharedString = row.text.clone().into();
        let mut open = row.open.clone();
        if row.text.contains("{{") {
            stretch::restore_open(session, &row.id, &mut open);
        }
        let mut tints = Vec::new();
        let text: SharedString = if row.kind == super::Kind::User {
            typed_source(split_sent_skills(&row.text).0).into()
        } else if row.text.contains("{{") {
            stretch::compose_with_tints(&row.text, &open, true, live, &mut tints).into()
        } else {
            raw.clone()
        };
        let shown = if !live && row.kind == super::Kind::Assistant && row.text.contains("{{") {
            stretch::compose(&row.text, &open, false, false).into()
        } else {
            raw
        };
        let features = MarkdownFeatures::scan(&text);
        let shorts = features.stretch.then(|| Arc::new(stretch::shorts(&row.text)));
        PreparedSource {
            text,
            tints,
            shown,
            features,
            shorts,
        }
    };
    // A streaming row stays cached so frames between deltas skip the rebuild.
    RECENT_MARKDOWN.with_borrow_mut(|recent| {
        let hit = recent.iter().position(|entry| {
            entry.id == row.id
                && entry.session == session
                && entry.live == live
                && entry.raw.as_ref() == row.text
                && entry.open == row.open
        });
        let entry = match hit {
            Some(index) => recent.remove(index).expect("index from position"),
            None => {
                // Older versions of this row would only push other rows out.
                recent.retain(|entry| entry.id != row.id || entry.session != session);
                MarkdownSource {
                    id: row.id.clone(),
                    session: session.to_owned(),
                    raw: row.text.clone().into(),
                    open: row.open.clone(),
                    live,
                    prepared: prepare(),
                }
            }
        };
        let source = entry.prepared.clone();
        recent.push_back(entry);
        let mut bytes: usize = recent.iter().map(|entry| entry.raw.len()).sum();
        while recent.len() > 128 || bytes > 8 << 20 {
            let Some(oldest) = recent.pop_front() else { break };
            bytes -= oldest.raw.len();
        }
        source
    })
}

pub(super) fn typed_source(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut fence = None;
    for line in source.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let trimmed = content.trim_start();
        let marker = trimmed.chars().next().filter(|ch| matches!(ch, '`' | '~'));
        if let Some(marker) = marker {
            let run = trimmed.chars().take_while(|&ch| ch == marker).count();
            if run >= 3 {
                match fence {
                    None => fence = Some((marker, run)),
                    Some((open, n))
                        if open == marker && n <= run && trimmed[run..].trim().is_empty() =>
                    {
                        fence = None
                    }
                    _ => {}
                }
                output.push_str(line);
                continue;
            }
        }
        if fence.is_some() {
            output.push_str(line);
            continue;
        }
        if let Some(bullet) = trimmed.strip_prefix("• ") {
            let indent = &content[..content.len() - trimmed.len()];
            let _ = write!(output, "{indent}- ");
            write_mentions(&mut output, bullet);
        } else {
            write_mentions(&mut output, content);
        }
        if line.ends_with('\n') {
            output.push_str(if trimmed.is_empty() { "\n" } else { "  \n" });
        }
    }
    output
}

pub(super) fn mention_spans(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut until = 0;
    text.match_indices('@').filter_map(move |(start, _)| {
        if start < until || start > 0 && !text[..start].ends_with(char::is_whitespace) {
            return None;
        }
        let next = &text[start + 1..];
        let len = if let Some(path) = next.strip_prefix('"') {
            let (path, _) = path.split_once('"')?;
            (!path.is_empty() && !path.contains('\n')).then_some(path.len() + 2)?
        } else {
            let path = next
                .split(|ch: char| ch.is_whitespace() || ch == '"')
                .next()?
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
            path.contains(['.', '/', '~']).then_some(path.len())?
        };
        until = start + 1 + len;
        Some(start..until)
    })
}

fn write_mentions(output: &mut String, text: &str) {
    let mut last = 0;
    for span in mention_spans(text) {
        let before = &text[..span.start];
        if before.matches('`').count() % 2 == 1
            || before
                .rfind('[')
                .is_some_and(|start| !before[start..].contains(']'))
        {
            continue;
        }
        let mention = &text[span.clone()];
        let fence = "`".repeat(
            1 + mention
                .split(|ch| ch != '`')
                .map(str::len)
                .max()
                .unwrap_or(0),
        );
        output.push_str(&text[last..span.start]);
        let _ = write!(output, "{fence}{mention}{fence}");
        last = span.end;
    }
    output.push_str(&text[last..]);
}

pub(super) fn split_sent_skills(source: &str) -> (&str, Vec<(&str, &str)>) {
    if !source.contains("Use the skill \"") {
        return (source, Vec::new());
    }
    let mut rest = source.trim_end();
    let mut skills = Vec::new();
    while let Some((name, path)) = rest
        .rsplit('\n')
        .next()
        .and_then(|line| line.strip_prefix("Use the skill \""))
        .and_then(|line| line.split_once("\": read and follow "))
        .filter(|(name, path)| {
            !name.is_empty()
                && name.chars().take(121).count() <= 120
                && !name.contains('"')
                && path.starts_with('/')
                && path.ends_with("SKILL.md")
        })
    {
        skills.push((name, path));
        rest = rest.rsplit_once('\n').map_or("", |(earlier, _)| earlier);
    }
    if skills.is_empty() {
        (source, skills)
    } else {
        skills.reverse();
        (rest.trim_end(), skills)
    }
}

pub(super) fn plain_relay_source(source: &str) -> String {
    let mut text = String::with_capacity(source.len());
    let mut fence = None;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(marker) = trimmed.chars().next().filter(|ch| matches!(ch, '`' | '~')) {
            let run = trimmed.chars().take_while(|ch| *ch == marker).count();
            if run >= 3 {
                let rest = trimmed[run..].trim();
                if let Some((open, length, omit)) = fence {
                    if open == marker && run >= length && rest.is_empty() {
                        fence = None;
                    }
                    if omit {
                        continue;
                    }
                } else {
                    let omit = matches!(rest, "ui" | "show_table" | "mcp__app__show_table");
                    fence = Some((marker, run, omit));
                    if omit {
                        continue;
                    }
                }
            }
        }
        if !fence.is_some_and(|(_, _, omit)| omit) {
            text.push_str(line);
        }
    }
    text
}

impl Desktop {
    pub(super) fn markdown(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
        source: PreparedSource,
        live: bool,
    ) -> gpui::AnyElement {
        let mark = self
            .conversation_find
            .text_mark(&row.id)
            .or_else(|| self.reader_mark(&row.id));
        let raw_find_share = match &mark {
            Some(super::find::TextMark::Find { query, selected: Some(selected), .. }) => {
                super::find::matching_ranges(&row.text, query)
                    .get(*selected)
                    .map(|hit| hit.start as f32 / row.text.len().max(1) as f32)
            }
            _ => None,
        };
        let desktop = entity.downgrade();
        let probe_desktop = desktop.clone();
        let id = row.id.clone();
        let entity = entity.clone();
        let features = source.features;
        let shorts = source.shorts;
        let view = move |view: TextView, cx: &App, document: &RenderedText, reading| {
            let app = entity.read(cx);
            let row = &app.store.active.transcript.rows[index];
            app.markdown_document(row, index, &entity, features, shorts, live, view, document, reading)
        };
        let text = super::find::MessageText {
            source: source.text,
            tint_source: source.tints,
            stretch_opened: row.stretch_opened,
            mark,
            raw_find_share,
            desktop,
            row: id,
            hang: if row.kind == super::Kind::Assistant {
                px(18. * 0.25 * self.text_scale.multiplier())
            } else {
                px(0.)
            },
            view,
        };
        if let Some(reveal) = &self.conversation_scroll.stretch_reveal
            && reveal.row == row.id
        {
            StretchProbe {
                namespace: std::any::type_name_of_val(&text),
                text: text.into_any_element(),
                reveal: reveal.clone(),
                desktop: probe_desktop,
            }
            .into_any_element()
        } else {
            text.into_any_element()
        }
    }

    fn markdown_document(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
        features: MarkdownFeatures,
        shorts: Option<Arc<std::collections::HashMap<usize, String>>>,
        live: bool,
        view: TextView,
        document: &RenderedText,
        reading: Option<f32>,
    ) -> TextView {
        let session = self.store.current.clone().unwrap_or_default();
        let weak = entity.downgrade();
        let palette = self.palette;
        let text_scale = self.text_scale;
        let multiplier = text_scale.multiplier();
        let frame_opacity = 1. - reading.unwrap_or_default() * 0.5;
        let row_id = row.id.clone();
        let report_failed = row.kind == super::Kind::Assistant && !live;
        let web_url = features.images.then(|| self.web_url()).flatten();
        let render_weak = weak.clone();
        let render_session = session.clone();
        let needs_stretch = features.stretch;
        let code_search = match self.conversation_find.text_mark(&row.id) {
            Some(super::find::TextMark::Find {
                query, selected, ..
            }) => {
                let first_hits = super::find::matching_ranges(document.as_str(), &query);
                Some((query, selected, document.clone(), first_hits))
            }
            _ => None,
        };
        let block_search = match self.conversation_find.text_mark(&row.id) {
            Some(super::find::TextMark::Find {
                query, selected: Some(selected), reveal: Some(reveal),
            }) => {
                let raw_hit = super::find::matching_ranges(&row.text, &query).into_iter().nth(selected);
                let visible_hit = super::find::matching_ranges(document.as_str(), &query)
                    .into_iter().nth(selected);
                Some(CardSearch {
                    find: super::find::BlockFind {
                    desktop: weak.clone(),
                    row: row_id.clone(),
                    query,
                    reveal,
                    palette,
                    },
                    document: document.clone(),
                    raw: row.text.clone().into(),
                    raw_hit,
                    visible_hit,
                })
            }
            _ => None,
        };
        let stretch_search = code_search.as_ref().map(|(_, _, document, hits)| {
            (document.clone(), hits.clone())
        });
        let may_fold_code =
            !live && features.long_code && self.conversation_find.text_mark(&row.id).is_none();
        let link_desktop = weak.clone();
        let code_desktop = weak.clone();
        let code_session = session.clone();
        let gfm_desktop = weak.clone();
        let gfm_session = session.clone();
        let reader = weak.clone();
        let reading_row = row.id.clone();
        let measuring_stretch = self
            .conversation_scroll
            .stretch_reveal
            .as_ref()
            .is_some_and(|reveal| {
                reveal.row == row.id && reveal.phase.get() != StretchRevealPhase::AwaitingLayout
            });
        let view = style_markdown_frames(view, features.embedded_images, palette, multiplier, frame_opacity)
            .on_reveal(move |bounds, window, cx| {
                if measuring_stretch {
                    return;
                }
                let reader = reader.clone();
                let row = reading_row.clone();
                window.defer(cx, move |_, cx| {
                    let _ = reader.update(cx, |app, cx| {
                        if app.reader_mark(&row).is_some() {
                            app.reveal_reading_line(&row, bounds);
                            cx.notify();
                        } else if app.reveal_find_line(&row, bounds) {
                            cx.notify();
                        }
                    });
                });
            })
            .code_block_actions(move |block, _, _| {
                code_actions(
                    block.lang(),
                    block.code(),
                    &code_session,
                    &code_desktop,
                    palette,
                    multiplier,
                    live,
                )
            })
            .table_actions(move |table, window, _| {
                let source: SharedString = table.markdown.clone().into();
                let inline_size = size(px(520.).min(window.viewport_size().width), px(30. * (table.rows.len() + 1) as f32));
                let draft = super::DraftText {
                    session: gfm_session.clone(),
                    desktop: gfm_desktop.clone(),
                    text: source,
                    prefix: "",
                    tooltip: tr("Attach this table to your message"),
                    icon_only: false,
                    font_size: text_scale.reading_size(TypeRole::Meta),
                };
                div()
                    .id("markdown-table-actions")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .opacity(0.)
                    .group_hover("assistant-reply", |style| style.opacity(1.))
                    .in_focus(|style| style.opacity(1.))
                    .child(draft.clone())
                    .child(
                        markdown_focus_button("read-table", tr("Table").into(), draft, palette, multiplier,
                            move |_| inline_size, None)
                        // The web toolbar shows the ⤢ glyph, with the label as its tooltip.
                        .label("")
                        .child(div().text_size(px(16.)).child("⤢"))
                        .size(px(22.))
                        .px_0(),
                    )
            })
            .on_link_click(move |url, event, window, cx| {
                if event.is_right_click() {
                    return;
                }
                if let Some(path) = local_image_path(url) {
                    super::images::open_viewer(
                        path,
                        tr("Image").into(),
                        link_desktop.clone(),
                        window,
                        cx,
                    );
                    return;
                }
                if open_app_link(url, &link_desktop, window, cx) {
                    return;
                }
                if !url.starts_with(['#', '?'])
                    && !url.starts_with("//")
                    && !url.starts_with("/files/")
                {
                    let (path, line) = super::file_location(url);
                    if !path.contains("://")
                        && !path.contains(':')
                        && let Some(path) = decode_path(&path)
                        && link_desktop
                            .update(cx, |app, cx| app.open_file_view(&path, line, window, cx))
                            .unwrap_or(false)
                    {
                        return;
                    }
                }
                let web_url = link_desktop.upgrade().and_then(|app| app.read(cx).web_url());
                if let Some(url) = browser_url(url, web_url.as_deref()) {
                    cx.open_url(&url);
                }
            })
            .motion(if live && !self.lite_mode() {
                gpui_component::text::TextViewMotion::default()
                    .with_stream_fade(std::time::Duration::from_millis(180))
            } else {
                Default::default()
            });
        let extensions =
            MarkdownExtensions::default().parser_revision(u64::from(live && features.cards));
        let extensions = if row.kind == super::Kind::Assistant && reading.is_none() {
            extensions.plugin(ReplyHeading {
                palette,
                multiplier,
                find: code_search
                    .as_ref()
                    .map(|(query, selected, document, _)| (query.clone(), *selected, document.clone())),
            })
        } else {
            extensions
        };
        if !needs_stretch && !features.cards && !features.images && !features.code {
            return view.markdown_extensions(figures::extensions(
                extensions, weak, (index, row_id), palette, multiplier, live,
            ));
        }
        let extensions = if needs_stretch {
            extensions.block_parser(|node, context| {
                let position = node.position()?;
                let source = context.source().as_ptr() as usize;
                let start = context.offset() + position.start.offset;
                let end = context.offset() + position.end.offset;
                STRETCH_BLOCK.with(|block| {
                    if !block.get().is_some_and(|(previous, from, to)| {
                        previous == source && from <= start && end <= to
                    }) {
                        block.set(Some((source, start, end)));
                    }
                });
                None
            })
            .plugin(StretchLink {
                desktop: weak,
                session,
                row_id: row_id.clone(),
                index,
                palette,
                shorts: shorts.unwrap_or_else(|| Arc::new(stretch::shorts(&row.text))),
                find: stretch_search,
            })
        } else {
            extensions
        };

        let extensions = if features.images {
            extensions.plugin(InlineMedia {
                desktop: render_weak.clone(),
                web_url: web_url.clone(),
                palette,
                find: block_search.clone(),
            })
        } else {
            extensions
        };
        let fold_entity = render_weak.clone();
        let fold_session = render_session.clone();
        let fold_row_id = row.id.clone();
        let plain_desktop = render_weak.clone();
        let plain_session = render_session.clone();
        let view = view
            .markdown_extensions(figures::extensions(
                extensions, render_weak.clone(), (index, row_id.clone()), palette, multiplier, live,
            ))
            .markdown_block_parser(move |node, context| {
                let markdown_ast::Node::Code(code) = node else {
                    return None;
                };
                let raw = context.node_source(node)?;
                let closed = fence_closed(raw);
                if matches!(
                    code.lang.as_deref(),
                    Some("show_table" | "mcp__app__show_table")
                ) {
                    let table = closed.then(|| fenced_table(&code.value)).flatten()?;
                    return Some(
                        MarkdownNode::new("tarcsweb-table", table)
                            .text(code.value.clone())
                            .markdown(raw.to_owned())
                            .accessibility_label(tr("Table")),
                    );
                }
                if code.lang.as_deref() != Some("ui") {
                    let prose = wraps_code(code.lang.as_deref().unwrap_or_default());
                    if !may_fold_code || code.value.split('\n').count() <= 40 || (live && !closed) {
                        return Some(
                            MarkdownNode::new(
                                "tarcsweb-plain-code",
                                (
                                    code.lang.clone().map(SharedString::from),
                                    SharedString::from(code.value.clone()),
                                    prose,
                                    live && !closed,
                                ),
                            )
                            .text(code.value.clone())
                            .markdown(raw.to_owned())
                            .accessibility_label(tr("Code")),
                        );
                    }
                    return None;
                }
                let fence = if live && !closed {
                    let kind = streaming_ui_field(&code.value, "\"type\"")
                        .and_then(|value| value.split_once('"'))
                        .map(|(kind, _)| kind);
                    match kind {
                        Some("topic") => UiFence::Topic(streaming_topic_title(&code.value)),
                        kind => UiFence::Pending(kind.map(str::to_owned)),
                    }
                } else if !closed {
                    UiFence::Invalid("The closing fence is missing.".into())
                } else {
                    match serde_json::from_str::<Value>(&code.value) {
                        Ok(data) => UiFence::Ready(data),
                        Err(error) => UiFence::Invalid(error.to_string()),
                    }
                };
                // A selection that crosses the card takes it whole; it copies as the card's words, not its JSON.
                let text = match &fence {
                    UiFence::Ready(data) => ui_plain_text(data),
                    _ => code.value.clone(),
                };
                Some(
                    MarkdownNode::new("tarcsweb-ui", fence)
                        .text(text)
                        .markdown(raw.to_owned())
                        .accessibility_label(tr("Inline card")),
                )
            })
            .markdown_block_renderer("tarcsweb-plain-code", move |node, _, _| {
                let Some((lang, code, wrap, live)) =
                    node.data::<(Option<SharedString>, SharedString, bool, bool)>()
                else {
                    return div().into_any_element();
                };
                let mut highlights = Vec::new();
                if let Some((query, selected, document, hits)) = &code_search {
                    let offset = node
                        .source_range()
                        .and_then(|range| document.range_for_source(range))
                        .map_or(0, |range| {
                            hits.partition_point(|hit| hit.start < range.start)
                        });
                    let coral = palette
                        .appearance
                        .color("--coral")
                        .unwrap_or(palette.accent);
                    let ranges = super::find::matching_ranges(code, query);
                    highlights.extend(ranges.into_iter().enumerate().map(
                        |(index, range)| {
                            let current = *selected == Some(index + offset);
                            (
                                range,
                                HighlightStyle {
                                    background_color: Some(if current {
                                        coral
                                    } else {
                                        coral.opacity(0.26)
                                    }),
                                    color: current.then_some(palette.on_fill),
                                    ..Default::default()
                                },
                            )
                        },
                    ));
                }
                let font_size = f32::from(text_scale.reading_size(TypeRole::Meta));
                let line_height = px(font_size * 1.75);
                let width = code_width(code, px(font_size), 1.).max(px(520.));
                let content = if *wrap {
                    wrapped_code(code, &highlights, palette, px(font_size), line_height, 1.).into_any_element()
                } else if *live || !highlights.is_empty() {
                    gpui::StyledText::new(code.clone()).with_highlights(highlights).into_any_element()
                } else {
                    let fence = "`".repeat(
                        code.split(|ch| ch != '`')
                            .map(str::len)
                            .max()
                            .unwrap_or_default()
                            .max(2)
                            + 1,
                    );
                    let source =
                        format!("{fence}{}\n{code}\n{fence}", lang.as_deref().unwrap_or(""));
                    RetainedCode {
                        source: source.into(),
                        palette,
                        font: px(font_size),
                        line: line_height,
                    }
                    .into_any_element()
                };
                let offset = node.source_range().map_or(0, |range| range.start);
                let frame_bounds = Rc::new(Cell::new(Bounds::default()));
                let frame = div()
                    .id(("code-frame", offset))
                    .group("code-frame")
                    .w(width)
                    .max_w_full()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(palette.line)
                    .opacity(frame_opacity)
                    .overflow_hidden()
                    .child(
                        canvas(
                            {
                                let frame_bounds = frame_bounds.clone();
                                move |bounds, _, _| frame_bounds.set(bounds.dilate(px(1.)))
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    );
                let (header, actions) = code_header(
                    lang.clone(),
                    code.clone(),
                    &plain_session,
                    &plain_desktop,
                    palette,
                    multiplier,
                    *live,
                    Some(frame_bounds.clone()),
                );
                let header = header
                    .min_h(px(37.5))
                    .px(px(12.))
                    .border_b_1()
                    .border_color(palette.line)
                    .bg(palette
                        .appearance
                        .color("--surface2")
                        .unwrap_or(palette.surface));
                let lines = if *wrap {
                    content
                } else {
                    let lines = numbered_code(code, content, palette, line_height, 1.)
                        .min_w(width - px(2.));
                    CodeSelect {
                        key: ("code-select", offset).into(),
                        code: code.clone(),
                        lang: lang.clone().unwrap_or_default(),
                        desktop: plain_desktop.clone(),
                        frame: frame_bounds,
                        min_width: width - px(2.),
                        content: lines.into_any_element(),
                    }
                    .into_any_element()
                };
                let body = div()
                    .id("plain-code-body")
                    .bg(palette.surface)
                    .when(!*wrap, |body| body.overflow_x_scroll().whitespace_nowrap())
                    .font_family(CODE_FONT)
                    .text_size(px(font_size))
                    .line_height(line_height)
                    .py(px(8.))
                    .child(lines);
                crate::blocks::HoverFrame {
                    key: ("code-frame-hover", offset).into(),
                    frame,
                    replay: false,
                    motion: None,
                    trailing_action: None,
                    header: Some(header),
                    actions,
                    body: body.into_any_element(),
                }
                .into_any_element()
            });
        let view = if may_fold_code {
            view.markdown_block_parser(|node, context| {
                let markdown_ast::Node::Code(code) = node else {
                    return None;
                };
                let lines = code.value.split('\n').count();
                if lines <= 40 || matches!(code.lang.as_deref(), Some("ui" | "math" | "mermaid")) {
                    return None;
                }
                let raw = context.node_source(node)?;
                let preview = code.value.lines().take(24).collect::<Vec<_>>().join("\n");
                let fence = "`".repeat(
                    preview
                        .split(|ch| ch != '`')
                        .map(str::len)
                        .max()
                        .unwrap_or_default()
                        .max(2)
                        + 1,
                );
                let lang = code.lang.as_deref().unwrap_or_default();
                let prose = wraps_code(lang);
                let preview = if prose {
                    preview
                } else {
                    format!("{fence}{lang}\n{preview}\n{fence}")
                };
                Some(
                    MarkdownNode::new(
                        "tarcsweb-folded-code",
                        (
                            lines,
                            preview,
                            SharedString::from(code.value.clone()),
                            prose,
                            lang.to_owned(),
                        ),
                    )
                    .text(code.value.clone())
                    .markdown(raw.to_owned())
                    .accessibility_label(tr("Code")),
                )
            })
            .markdown_block_renderer("tarcsweb-folded-code", move |node, _, cx| {
                let Some((lines, preview, full_code, prose, language)) =
                    node.data::<(usize, String, SharedString, bool, String)>()
                else {
                    return div().into_any_element();
                };
                let Some(entity) = fold_entity.upgrade() else {
                    return div().into_any_element();
                };
                let app = entity.read(cx);
                let Some(row) = app
                    .store
                    .active
                    .transcript
                    .rows
                    .get(index)
                    .filter(|row| row.id == fold_row_id && app.is_selected(&fold_session))
                else {
                    return div().into_any_element();
                };
                let key: SharedString = format!(
                    "code-{}",
                    node.source_range().map_or(0, |range| range.start)
                )
                .into();
                let open = row.open.contains(&key);
                let source = if open && !prose {
                    node.as_markdown().to_owned()
                } else if open {
                    full_code.to_string()
                } else {
                    preview.clone()
                };
                let full = full_code.clone();
                let contents = if *prose {
                    div()
                        .w_full()
                        .min_w_0()
                        .rounded(px(9.))
                        .border_1()
                        .border_color(palette.line)
                        .bg(palette.surface)
                        .child(div().px(px(10.)).child(code_actions(
                            (!language.is_empty()).then(|| language.clone().into()),
                            full,
                            &fold_session,
                            &fold_entity,
                            palette,
                            multiplier,
                            false,
                        )))
                        .child(wrapped_code(&source, &[], palette, TypeRole::Meta.scaled(multiplier),
                            TypeRole::Meta.scaled(multiplier) * 1.75, 1.).py(px(8.)))
                        .into_any_element()
                } else {
                    markdown_view("folded-code-body", source, palette, multiplier)
                        .code_block_actions({
                            let desktop = entity.downgrade();
                            let session = fold_session.clone();
                            move |block, _, _| {
                                code_actions(
                                    block.lang(),
                                    full.clone(),
                                    &session,
                                    &desktop,
                                    palette,
                                    multiplier,
                                    false,
                                )
                            }
                        })
                        .into_any_element()
                };
                div()
                    .id((ElementId::from("folded-code"), key.clone()))
                    .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .items_start()
                    .w_full()
                    .child(div().w_full().opacity(frame_opacity).child(contents))
                    .child(toggle_button(
                        key,
                        if open {
                            tr("Show less").to_owned()
                        } else {
                            trf("Show all {n} lines", &[("n", &lines)])
                        },
                        open,
                        row,
                        index,
                        &entity,
                    ))
                    .into_any_element()
            })
        } else {
            view
        };
        let table_session = render_session.clone();
        let table_desktop = render_weak.clone();
        let image_desktop = render_weak.clone();
        let table_find = block_search.clone();
        let image_find = block_search.clone();
        let ui_find = block_search;
        let visual_row = SharedString::from(format!("ui-occurrence:{render_session}:{row_id}"));
        let lite_visuals = self.lite_mode();
        view.markdown_block_renderer("tarcsweb-table", move |node, _, _| {
            let context = BlockContext {
                session_id: &table_session,
                palette,
                text_scale,
                desktop: table_desktop.clone(),
                find: None,
            };
            node.data::<TableSpec>().map_or_else(
                || div().into_any_element(),
                |table| {
                    let card = div()
                        .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .child(render_table_card(table, &context))
                        .into_any_element();
                    if let Some(find) = card_find(&table_find, node) {
                        find.decorate(card, true)
                    } else {
                        card
                    }
                },
            )
        })
        .markdown_block_renderer("tarcsweb-ui", move |node, window, cx| {
            let find = card_find(&ui_find, node);
            let occurrence = ElementId::named_usize(
                visual_row.clone(),
                node.source_range().map_or(0, |range| range.start),
            );
            let context = BlockContext {
                session_id: &render_session,
                palette,
                text_scale,
                desktop: render_weak.clone(),
                find: find.as_ref().map(|find| InPlaceFind {
                    query: find.query.clone(),
                    found: Default::default(),
                }),
            };
            let reason = match node.data::<UiFence>() {
                Some(UiFence::Pending(None)) => return div().into_any_element(),
                Some(UiFence::Topic(title)) => {
                    return div()
                        .id("streaming-topic")
                        .role(Role::Heading)
                        .text_size(px(21. * multiplier))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.clone())
                        .into_any_element();
                }
                Some(UiFence::Pending(Some(kind))) => {
                    return div()
                        .id(occurrence)
                        .child(block_motion::pending("pending-visual-led".into(), kind, palette, false, lite_visuals, cx))
                        .into_any_element();
                }
                Some(UiFence::Ready(data)) => {
                    match render_occurrence(data, &context, occurrence.clone(), live, lite_visuals) {
                        Ok(element) => {
                            let element = div()
                                .id(occurrence)
                                .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                                .child(element)
                                .into_any_element();
                            // A label marked in place needs no separate query tag.
                            return if let Some(find) = find {
                                let in_place = context.find.as_ref().is_some_and(|find| find.found.get());
                                find.decorate(element, !in_place)
                            } else {
                                element
                            };
                        }
                        Err(reason) => reason,
                    }
                }
                Some(UiFence::Invalid(reason)) => reason.clone(),
                None => return div().into_any_element(),
            };
            let reason: String = reason.chars().take(500).collect();
            if report_failed {
                let source = node.as_markdown().to_owned();
                let why = reason.chars().take(200).collect::<String>();
                let desktop = render_weak.clone();
                let session = render_session.clone();
                let row = row_id.clone();
                window.defer(cx, move |_, cx| {
                    let _ = desktop.update(cx, |app, _| {
                        app.report_visual_failure(session, row, &source, why)
                    });
                });
            }
            let reason = match reason.as_str() {
                "Render error" => tr("Render error").to_owned(),
                "The closing fence is missing." => tr("The closing fence is missing.").to_owned(),
                raw => {
                    if let Some(value) = raw.strip_prefix("Unknown type ") {
                        trf("Unknown type {value}", &[("value", &value)])
                    } else if let Some((field, problem)) = raw.split_once(": ") {
                        const PROBLEMS: &[&str] = &[
                            "Expected an object", "Expected a string", "Expected text", "Expected nonempty text",
                            "Expected text or an array of text", "Expected nonempty text or a title",
                            "Expected a status value", "Expected a step number or label", "Expected text or a boolean",
                            "Invalid fact rows", "Expected a list or object", "Expected at least one fact",
                            "Expected a list of points", "Expected an option object", "Expected a list of nonnegative weights",
                            "Expected a positive number", "Expected a nonnegative weight", "Expected scores",
                            "Invalid score", "Expected a path or file object", "Expected at least one file path",
                            "Expected text or a code object", "Expected a list of paths",
                            "Expected a nonnegative whole number", "Expected at least one tree node", "Invalid block",
                            "Expected 1 to 12 criteria", "Expected 1 to 4 options", "Expected 1 to 6 options",
                            "Expected 2 to 4 options", "Expected a list of up to 60 files",
                        ];
                        if let Some(max) = problem.strip_prefix("Expected 1 to ").and_then(|value| value.strip_suffix(" entries")) {
                            trf("{field}: Expected 1 to {max} entries", &[("field", &field), ("max", &max)])
                        } else {
                            let problem = PROBLEMS.iter().find(|&&key| key == problem).map_or(problem, |key| tr(key));
                            format!("{field}: {problem}")
                        }
                    } else {
                        reason
                    }
                }
            };
            let code_session = render_session.clone();
            let code_desktop = render_weak.clone();
            div()
                .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    markdown_view("raw-ui", node.as_markdown().to_owned(), palette, multiplier)
                        .code_block_actions(move |block, _, _| {
                            code_actions(
                                Some("ui".into()),
                                block.code(),
                                &code_session,
                                &code_desktop,
                                palette,
                                multiplier,
                                false,
                            )
                        }),
                )
                .child(
                    div()
                        .px(px(2.))
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x(px(8.))
                        .text_color(palette.muted)
                        .text_size(text_scale.reading_size(TypeRole::Meta))
                        .child(tr("This visual could not be drawn"))
                        .child(div().min_w_0().text_color(palette.faint).child(reason)),
                )
                .into_any_element()
        })
        .markdown_block_parser(move |node, context| {
            let raw = context.node_source(node)?.trim();
            let (media, label) = image_block(raw, web_url.as_deref())?;
            Some(
                MarkdownNode::new("tarcsweb-image", media)
                    .text(label.clone())
                    .markdown(raw.to_owned())
                    .accessibility_label(label),
            )
        })
        .markdown_block_renderer("tarcsweb-image", move |node, _, _| {
            let Some(media) = node.data::<ConversationImage>() else {
                return div().into_any_element();
            };
            let alt: SharedString = node.accessibility_name().to_owned().into();
            let image = div()
                .flex()
                .justify_start()
                .child(media_thumbnail(
                    node.source_range().map_or(0, |range| range.start),
                    media,
                    alt,
                    image_desktop.clone(),
                    palette,
                    false,
                ))
                .into_any_element();
            if let Some(find) = card_find(&image_find, node) {
                find.decorate(image, true)
            } else {
                image
            }
        })
    }

    fn report_visual_failure(
        &mut self,
        session: String,
        row: SharedString,
        source: &str,
        why: String,
    ) {
        if self.stress.is_some() || !self.is_selected(&session) {
            return;
        }
        let Some(index) = self
            .store
            .active
            .transcript
            .lookup(super::Kind::Assistant, &row)
        else {
            return;
        };
        if self.store.active.transcript.rows[index + 1..]
            .iter()
            .any(|row| {
                row.kind == super::Kind::User
                    && row
                        .user
                        .as_ref()
                        .is_none_or(|user| user.state != Some("Queued"))
            })
        {
            return;
        }
        let text = &self.store.active.transcript.rows[index].text;
        let offset = text.find(source.trim_end());
        let ordinal = offset.map_or_else(
            || {
                let hash = source.encode_utf16().fold(0_i32, |hash, unit| {
                    hash.wrapping_mul(31).wrapping_add(i32::from(unit))
                });
                100 + hash.unsigned_abs() as usize % 900
            },
            |offset| {
                text[..offset]
                    .lines()
                    .filter(|line| {
                        let line = line.trim_start();
                        (line.starts_with("```") || line.starts_with("~~~"))
                            && line.trim_start_matches(['`', '~']).trim() == "ui"
                    })
                    .count()
            },
        );
        let reports = &self.conversation_scroll.visual_reports;
        if reports
            .iter()
            .any(|(seen, id, item)| *seen == session && *id == row && *item == ordinal)
        {
            return;
        }
        let kind = streaming_ui_field(source, "\"type\"")
            .and_then(|value| value.split_once('"'))
            .map_or("ui", |(kind, _)| kind)
            .chars()
            .take(40)
            .collect::<String>();
        if !self.can_write() {
            let queue = &mut self.conversation_scroll.queued_visual_reports;
            queue.retain(|(seen, id, item, _, _)| {
                !(*seen == session && *id == row && *item == ordinal)
            });
            if queue.len() == 20 {
                queue.pop_front();
            }
            queue.push_back((session, row, ordinal, kind, why));
            return;
        }
        self.send_visual_report(session, row, ordinal, kind, why);
    }

    pub(super) fn flush_visual_reports(&mut self) {
        if !self.can_write() {
            return;
        }
        let reports = std::mem::take(&mut self.conversation_scroll.queued_visual_reports);
        for (session, row, ordinal, kind, why) in reports {
            let Some(index) = self
                .store
                .active
                .transcript
                .lookup(super::Kind::Assistant, &row)
            else {
                continue;
            };
            if self.is_selected(&session)
                && !self.store.active.transcript.rows[index + 1..]
                    .iter()
                    .any(|row| {
                        row.kind == super::Kind::User
                            && row
                                .user
                                .as_ref()
                                .is_none_or(|user| user.state != Some("Queued"))
                    })
            {
                self.send_visual_report(session, row, ordinal, kind, why);
            }
        }
    }

    fn send_visual_report(
        &mut self,
        session: String,
        row: SharedString,
        ordinal: usize,
        kind: String,
        why: String,
    ) {
        if self
            .conversation_scroll
            .visual_reports
            .iter()
            .any(|(seen, id, item)| *seen == session && *id == row && *item == ordinal)
        {
            return;
        }
        if self.request(crate::protocol::ClientMessage::UiBlockFailed {
            session_id: session.clone(),
            item_id: row.to_string(),
            index: ordinal as f64,
            block_type: kind,
            why,
        }) {
            let reports = &mut self.conversation_scroll.visual_reports;
            if reports.len() == 200 {
                reports.pop_front();
            }
            reports.push_back((session, row, ordinal));
        }
    }
}

fn media_thumbnail(
    index: usize,
    media: &ConversationImage,
    alt: SharedString,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    inline: bool,
) -> impl IntoElement + use<> {
    let media = media.clone();
    let source = media.thumbnail();
    div()
        .id(("conversation-image", index))
        .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .relative()
        .group("attachable-image")
        .role(Role::Button)
        .focusable()
        .tab_stop(true)
        .aria_label(trf("Open {alt}", &[("alt", &alt)]))
        .cursor_pointer()
        .self_start()
        .max_w_full()
        .rounded(px(10.))
        .border_1()
        .border_color(palette.line)
        .overflow_hidden()
        .child(
            img(source)
                .max_h(px(if inline { 180. } else { 320. }))
                .max_w_full()
                .rounded(px(9.))
                .when(inline, |image| image.max_w(px(320.)))
                .object_fit(ObjectFit::Contain)
                .with_fallback({
                    let alt = alt.clone();
                    move || div().child(alt.clone()).into_any_element()
                }),
        )
        .child(super::images::thumbnail_action(
            media.clone(),
            alt.clone(),
            desktop.clone(),
        ))
        .on_click(move |_, window, cx| media.open(alt.clone(), desktop.clone(), window, cx))
}

pub(crate) fn tool_image_thumbnail(
    path: &str,
    alt: SharedString,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
) -> impl IntoElement + use<> {
    if let Some(path) = local_image_path(path) {
        media_thumbnail(0, &ConversationImage::Local(path), alt, desktop, palette, false)
            .into_any_element()
    } else {
        div().text_color(palette.muted).child(alt).into_any_element()
    }
}

struct InlineMedia {
    desktop: WeakEntity<Desktop>,
    web_url: Option<String>,
    palette: Palette,
    find: Option<CardSearch>,
}

#[derive(Clone)]
struct CardSearch {
    find: super::find::BlockFind,
    document: RenderedText,
    raw: SharedString,
    raw_hit: Option<std::ops::Range<usize>>,
    visible_hit: Option<std::ops::Range<usize>>,
}

fn card_find(search: &Option<CardSearch>, node: &MarkdownNode) -> Option<super::find::BlockFind> {
    let search = search.as_ref()?;
    let range = node.source_range();
    let markdown = node.as_markdown();
    // Find counts the URL and collapsed text in the original reply.
    if let Some(hit) = &search.raw_hit
        && !markdown.is_empty()
    {
        let occurrence = range.as_ref()
            .and_then(|span| search.document.source().get(..span.start))
            .map_or(0, |prefix| prefix.matches(markdown).count());
        if let Some((start, source)) = search.raw.match_indices(markdown).nth(occurrence) {
            return (start <= hit.start && hit.end <= start + source.len()).then(|| search.find.clone());
        }
    }
    let range = search.document.range_for_source(range?)?;
    let hit = search.visible_hit.as_ref()?;
    (range.start <= hit.start && hit.end <= range.end).then(|| search.find.clone())
}

struct ReplyHeading {
    palette: Palette,
    multiplier: f32,
    // The open Find query, the row's current match and the parent document it indexes.
    find: Option<(SharedString, Option<usize>, RenderedText)>,
}

impl ReplyHeading {
    fn supports_inline(node: &markdown_ast::Node) -> bool {
        use markdown_ast::Node;
        match node {
            Node::Text(_) | Node::InlineCode(_) => true,
            Node::Strong(_) | Node::Emphasis(_) | Node::Delete(_) => node
                .children()
                .is_some_and(|children| children.iter().all(Self::supports_inline)),
            _ => false,
        }
    }
}

impl MarkdownPlugin for ReplyHeading {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "tarcsweb-reply-heading"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        context: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Heading(heading) = node else {
            return None;
        };
        let position = heading.position.as_ref()?;
        if position.start.column != 1 || !heading.children.iter().all(Self::supports_inline) {
            return None;
        }
        let first = heading.children.first()?.position()?.start.offset;
        let last = heading.children.last()?.position()?.end.offset;
        let inline = context.source().get(first..last)?;
        if inline.contains('\n') {
            return None;
        }
        // Leading heading text can itself look like a Markdown block marker.
        let inline: SharedString = format!("&#8203;{inline}").into();
        let has_previous =
            context.offset() > 0 || !context.source()[..position.start.offset].trim().is_empty();
        Some(
            MarkdownNode::new(self.name(), (heading.depth, has_previous, inline))
                .text(node.to_string())
                .markdown(context.node_source(node)?.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (level, has_previous, inline) = node
            .data::<(u8, bool, SharedString)>()
            .expect("reply heading payload");
        let size = reply_heading_size(*level, self.multiplier);
        let margin = reply_heading_margin(window);
        // The parent's range highlights skip this nested view, so Find marks the heading text here.
        let marked = self.find.as_ref().and_then(|(query, selected, document)| {
            let range = document.range_for_source(node.source_range()?)?;
            let hits = super::find::matching_ranges(document.as_str(), query);
            let p = self.palette;
            let coral = p.appearance.color("--coral").unwrap_or(p.accent);
            let accent = p.appearance.color("--accent-solid").unwrap_or(p.accent);
            let on_accent = p.appearance.color("--on-accent").unwrap_or(p.on_fill);
            let highlights = hits
                .iter()
                .enumerate()
                .filter(|(_, hit)| hit.start >= range.start && hit.end <= range.end)
                .map(|(index, hit)| {
                    let current = *selected == Some(index);
                    (
                        hit.start - range.start..hit.end - range.start,
                        gpui::HighlightStyle {
                            background_color: Some(if current { accent } else { coral.opacity(0.26) }),
                            color: current.then_some(on_accent),
                            ..Default::default()
                        },
                    )
                })
                .collect::<Vec<_>>();
            (!highlights.is_empty()).then(|| {
                gpui::StyledText::new(SharedString::from(document.as_str()[range].to_owned()))
                    .with_highlights(highlights)
            })
        });
        div()
            .id(("reply-heading", node.source_range().map_or(0, |range| range.start)))
            .when(*has_previous, |heading| heading.pt(margin))
            .role(Role::Heading)
            .text_size(size)
            .line_height(gpui::relative(1.3))
            .font_weight(gpui::FontWeight::BOLD)
            .map(|heading| match marked {
                Some(text) => heading.child(text),
                None => heading.child(
                    style_markdown(
                        TextView::markdown("reply-heading-inline", inline.clone()),
                        false,
                        self.palette,
                        self.multiplier,
                    )
                    .selectable(false),
                ),
            })
    }
}

impl MarkdownPlugin for InlineMedia {
    fn name(&self) -> &str {
        "tarcsweb-inline-media"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        context: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let raw = context.node_source(node)?;
        let (path, label, image, code) = match node {
            markdown_ast::Node::Image(image) => {
                (image.url.as_str(), image.alt.clone(), true, false)
            }
            markdown_ast::Node::Link(link) => (
                link.url.as_str(),
                link.children.iter().map(ToString::to_string).collect(),
                false,
                false,
            ),
            markdown_ast::Node::InlineCode(code) => {
                (code.value.as_str(), code.value.clone(), false, true)
            }
            _ => return None,
        };
        let media = markdown_image(path, image, self.web_url.as_deref())?;
        let label = if label.is_empty() {
            tr("Image").to_owned()
        } else {
            label
        };
        Some(
            MarkdownNode::new(self.name(), (media, code))
                .text(label.clone())
                .accessibility_label(label)
                .markdown(raw.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Some((media, code)) = node.data::<(ConversationImage, bool)>() else {
            return div().into_any_element();
        };
        let label: SharedString = node.accessibility_name().into();
        let find = card_find(&self.find, node);
        let content = div()
            .flex()
            .flex_col()
            .items_start()
            .when(*code && find.is_none(), |view| {
                view.child(div().font_family(CODE_FONT).child(label.clone()))
            })
            .child(media_thumbnail(
                node.source_range().map_or(0, |range| range.start),
                media,
                label,
                self.desktop.clone(),
                self.palette,
                true,
            ))
            .into_any_element();
        if let Some(find) = find {
            find.decorate(content, true)
        } else {
            content
        }
    }
}

struct StretchLink {
    desktop: WeakEntity<Desktop>,
    session: String,
    row_id: SharedString,
    index: usize,
    palette: Palette,
    shorts: Arc<std::collections::HashMap<usize, String>>,
    find: Option<(RenderedText, Vec<std::ops::Range<usize>>)>,
}

pub(super) struct StretchReveal {
    row: SharedString,
    key: usize,
    block: Cell<Option<(usize, usize)>>,
    phase: Cell<StretchRevealPhase>,
}

#[derive(Clone, Copy, PartialEq)]
enum StretchRevealPhase {
    AwaitingLayout,
    Measuring,
    Draining,
}

struct StretchProbe {
    namespace: &'static str,
    text: gpui::AnyElement,
    reveal: Rc<StretchReveal>,
    desktop: WeakEntity<Desktop>,
}

impl IntoElement for StretchProbe {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for StretchProbe {
    type RequestLayoutState = Entity<TextViewState>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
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
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let layout = self.text.request_layout(window, cx);
        // MessageText's RenderOnce keeps its text state in the component's namespace.
        let state = window.with_element_namespace(self.namespace, |window| {
            window.use_keyed_state("message-text", cx, |_, cx| TextViewState::markdown("", cx))
        });
        (layout, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(window, cx);
        let reveal = self.reveal.clone();
        if reveal.phase.get() == StretchRevealPhase::AwaitingLayout {
            let Some((start, end)) = reveal.block.take() else {
                return;
            };
            let document = state.read(cx).rendered_text();
            let Some(range) = document.range_for_source(start..end) else {
                return;
            };
            let state = state.clone();
            reveal.phase.set(StretchRevealPhase::Measuring);
            // Kit exposes line coordinates through the list's autoscroll request.
            window.defer(cx, move |_, cx| {
                let _ = state.update(cx, |state, cx| state.reveal_range(range, cx));
            });
            return;
        }
        let line = window.take_autoscroll();
        let first = reveal.phase.replace(StretchRevealPhase::Draining)
            == StretchRevealPhase::Measuring;
        let desktop = self.desktop.clone();
        window.defer(cx, move |window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if !app.conversation_scroll.stretch_reveal.as_ref().is_some_and(|current| {
                    Rc::ptr_eq(current, &reveal)
                }) {
                    return;
                }
                if let Some(line) = line {
                    if first {
                        app.reveal_stretch(line.top(), window, cx);
                    }
                } else {
                    app.conversation_scroll.stretch_reveal = None;
                }
                cx.notify();
            });
        });
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.paint(window, cx);
    }
}

thread_local! {
    // Block parsers run before their children, so the inline link can retain its outer block.
    static STRETCH_BLOCK: Cell<Option<(usize, usize, usize)>> = const { Cell::new(None) };
    // The hovered stretch, shared by its word parts, and the last part painted (key, part, right, y).
    // Hovered parts are counted so leaving one word after entering the next never clears the stretch.
    static STRETCH_HOVER: RefCell<Option<(SharedString, usize, std::collections::HashSet<usize>)>> = const { RefCell::new(None) };
    static STRETCH_LAST_PART: std::cell::Cell<Option<(usize, usize, gpui::Pixels, gpui::Pixels)>> =
        const { std::cell::Cell::new(None) };
    // The stretch toggled by keyboard keeps its focus handle, since « and the short form are different elements.
    static STRETCH_FOCUS: RefCell<Option<(SharedString, usize, gpui::FocusHandle)>> = const { RefCell::new(None) };
}

impl MarkdownPlugin for StretchLink {
    fn name(&self) -> &str {
        "tarcsweb-stretch"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        let rest = link.url.strip_prefix(stretch::LINK)?;
        let (key, part) = rest.split_once('.').unwrap_or((rest, "0"));
        let key = (key.parse::<usize>().ok()?, part.parse::<usize>().ok()?);
        let label = link
            .children
            .iter()
            .map(ToString::to_string)
            .collect::<String>();
        let code = link.children.iter().any(|child| matches!(child, markdown_ast::Node::InlineCode(_)));
        let block = link.position.as_ref().and_then(|position| {
            STRETCH_BLOCK.get().and_then(|(source, start, end)| {
                (source == cx.source().as_ptr() as usize
                    && start <= cx.offset() + position.start.offset
                    && cx.offset() + position.end.offset <= end)
                    .then_some((start, end))
            })
        });
        Some(
            MarkdownNode::new(self.name(), (key, code, block))
                .text(label)
                .markdown(cx.node_source(node)?.to_owned()),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let ((key, part), code, block) =
            *node.data::<((usize, usize), bool, Option<(usize, usize)>)>()?;
        let label = node.as_text().to_owned();
        let open = label == "«";
        if open
            && let Some(app) = self.desktop.upgrade()
            && let Some(reveal) = &app.read(cx).conversation_scroll.stretch_reveal
            && reveal.row == self.row_id
            && reveal.key == key
        {
            reveal.block.set(block);
        }
        let desktop = self.desktop.clone();
        let session = self.session.clone();
        let row_id = self.row_id.clone();
        let index = self.index;
        let font = context.font_size();
        let line_height = context.line_height();
        let palette = self.palette;
        let hovered = STRETCH_HOVER.with_borrow(|hover| {
            hover.as_ref().is_some_and(|(row, hovered, parts)| row == &row_id && *hovered == key && !parts.is_empty())
        });
        // The web `.st-link:hover` turns the text and the dots coral for the whole short form.
        let underline = palette
            .appearance
            .color(if hovered { "--coral" } else { "--coral-soft" })
            .unwrap_or(palette.accent);
        let hover_row = row_id.clone();
        // `slot` names the hit area: the word itself (2 * part) or the space after it (2 * part + 1).
        let on_hover_at = move |slot: usize| {
            let hover_row = hover_row.clone();
            move |hover: &bool, window: &mut Window, _: &mut App| {
                STRETCH_HOVER.with_borrow_mut(|current| {
                    let same = current.as_ref().is_some_and(|(row, at, _)| row == &hover_row && *at == key);
                    if *hover {
                        if !same {
                            *current = Some((hover_row.clone(), key, Default::default()));
                        }
                        if let Some((_, _, parts)) = current {
                            parts.insert(slot);
                        }
                    } else if same && let Some((_, _, parts)) = current {
                        parts.remove(&slot);
                        if parts.is_empty() {
                            *current = None;
                        }
                    }
                });
                window.refresh();
            }
        };
        let on_hover = on_hover_at(part * 2);
        // The space after a word belongs to the stretch too, so the pointer and colour hold across it.
        let words = self.shorts.get(&key).map_or(1, |short| stretch::words(short).count());
        let gap = (!open && part + 1 < words).then(|| {
            let run = context.text_style().to_run(1);
            window.text_system().shape_line(" ".into(), font, &[run], None).width
        });
        // Web: the « mark fades in over 200 ms, 120 ms after the stretch opens.
        let close_opacity = open
            .then(|| self.desktop.upgrade())
            .flatten()
            .and_then(|app| app.read(cx).store.active.transcript.rows.get(index)?.stretch_opened)
            .filter(|(opened, _)| *opened == key && !cx.reduce_motion())
            .map_or(1., |(_, at)| {
                let progress = (at.elapsed().as_secs_f32() - 0.12) / 0.2;
                if progress < 1. {
                    window.request_animation_frame();
                }
                crate::theme::bezier(crate::theme::OUT, progress.clamp(0., 1.))
            });
        let label_box = div()
            .id("stretch-label")
            .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .opacity(close_opacity)
            .flex()
            .items_center()
            .text_size(font)
            .line_height(line_height)
            .when(open, |label| {
                label
                    .px(px(5.))
                    .text_color(palette.accent_text)
                    .rounded(px(5.))
                    .hover(move |el| el.bg(palette.soft))
            })
            .when(!open, |el| {
                // The shaped width, unrounded: GPUI ceils text boxes, which drifts a run of word parts.
                let mut run = context.text_style().to_run(label.len());
                if code {
                    run.font = gpui::font(CODE_FONT);
                }
                let width = window.text_system().shape_line(label.clone().into(), font, &[run], None).width;
                el.w(width + px(if code { 6. } else { 0. }))
                    .whitespace_nowrap()
                    .text_color(if hovered { palette.accent_text } else { palette.ink })
                    .when(code, |el| el.font_family(CODE_FONT).px(px(3.)).rounded(px(4.)).bg(palette.soft))
            })
            .child(
                self.find.as_ref().and_then(|(document, hits)| {
                    let range = document.range_for_source(node.source_range()?)?;
                    let mut occurrence = hits.partition_point(|hit| hit.start < range.start);
                    let desktop = self.desktop.upgrade()?;
                    Some(desktop.read(cx).conversation_find.marked_text_with(
                        &row_id, label.clone().into(), palette, Vec::new(), &mut occurrence,
                    ))
                }).unwrap_or_else(|| gpui::StyledText::new(label.clone())),
            );
        let focus_row = row_id.clone();
        let toggle = move |cx: &mut App| {
            toggle_stretch(&desktop, &session, &row_id, index, &key.to_string(), cx);
        };
        let gap = gap.map(|width| {
            let toggle = toggle.clone();
            div()
                .id(("stretch-gap", part))
                .absolute()
                .top_0()
                .left(gpui::relative(1.))
                .w(width)
                .h(line_height)
                .cursor_pointer()
                .on_hover(on_hover_at(part * 2 + 1))
                .on_click(move |_, _, cx| toggle(cx))
        });
        // Only the first word is the focusable button; later words are plain click targets.
        let link = if part == 0 {
            let kept = STRETCH_FOCUS.with_borrow(|kept| {
                kept.as_ref()
                    .filter(|(row, at, _)| row == &focus_row && *at == key)
                    .map(|(_, _, focus)| focus.clone())
            });
            let focus = kept.unwrap_or_else(|| {
                window
                    .use_keyed_state(("stretch-focus", key), cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone()
            });
            let kept_row = focus_row.clone();
            let short = self.shorts.get(&key).cloned().unwrap_or_else(|| label.clone());
            Button::new(("stretch", key)).cursor_pointer()
                .text()
                .accessibility_label(if open {
                    tr("Show less").to_owned()
                } else {
                    trf("Show more: {short}", &[("short", &short)])
                })
                .h(line_height)
                .line_height(line_height)
                .track_focus(&focus)
                .child(label_box)
                .when(!open, |button| button.on_hover(on_hover))
                .on_click(move |event, window, cx| {
                    toggle(cx);
                    if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                        let focus = focus.clone();
                        STRETCH_FOCUS.set(Some((kept_row.clone(), key, focus.clone())));
                        window.on_next_frame(move |window, cx| focus.focus(window, cx));
                    }
                })
                .into_any_element()
        } else {
            div()
                .id(("stretch-part", part))
                .h(line_height)
                .cursor_pointer()
                .child(label_box)
                .on_hover(on_hover)
                .on_click(move |_, _, cx| toggle(cx))
                .into_any_element()
        };
        Some(InlineElement::new(
            div().relative().child(link).children(gap).when(!open, |link| {
                link.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let style = window.text_style();
                            let run = style.to_run(label.len());
                            let line = window.text_system().shape_line(label.clone().into(), font, &[run], None);
                            let baseline = (line_height + line.ascent - line.descent) / 2.;
                            let underline_y = baseline + px(4.);
                            let gaps = label.char_indices().filter_map(|(i, glyph)| {
                                matches!(glyph, 'g' | 'j' | 'p' | 'q' | 'y' | 'ç' | 'ş')
                                    .then(|| (line.x_for_index(i) + px(1.), line.x_for_index(i + glyph.len_utf8()) - px(1.)))
                            }).collect::<Vec<_>>();
                            let dot = |x: gpui::Pixels, window: &mut Window| {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds {
                                        origin: gpui::point(x, bounds.top() + underline_y),
                                        size: gpui::size(px(1.5), px(1.5)),
                                    },
                                    underline,
                                ));
                            };
                            // Dot the space before this word when the previous word ends on the same line.
                            if let Some((last_key, last_part, right, top)) = STRETCH_LAST_PART.get()
                                && part > 0
                                && (last_key, last_part + 1) == (key, part)
                                && (top - bounds.top()).abs() < px(0.5)
                            {
                                let mut x = right;
                                while x + px(1.5) < bounds.left() {
                                    dot(x, window);
                                    x += px(3.5);
                                }
                            }
                            STRETCH_LAST_PART.set(Some((key, part, bounds.left() + px((f32::from(bounds.size.width) / 3.5).ceil() * 3.5), bounds.top())));
                            let width = f32::from(bounds.size.width);
                            for index in 0..(width / 3.5).ceil() as usize {
                                let x = px(index as f32 * 3.5);
                                if gaps.iter().any(|(start, end)| x + px(1.5) > *start && x < *end) {
                                    continue;
                                }
                                dot(bounds.left() + x, window);
                            }
                        },
                    )
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(line_height),
                )
            }),
        ))
    }
}

fn toggle_stretch(
    desktop: &WeakEntity<Desktop>,
    session: &str,
    row_id: &SharedString,
    index: usize,
    key: &str,
    cx: &mut gpui::App,
) {
    let _ = desktop.update(cx, |app, cx| {
        if !app.is_selected(session) {
            return;
        }
        let Some(row) = app
            .store
            .active
            .transcript
            .rows
            .get_mut(index)
            .filter(|row| &row.id == row_id)
        else {
            return;
        };
        stretch::restore_open(session, row_id, &mut row.open);
        let opening = !row.open.remove(key);
        if !opening {
            // Collapsing a stretch also forgets expansions within its long form.
            if let Some(end) = stretch::end_of(&row.text, key) {
                let start = key.parse::<usize>().unwrap_or_default();
                row.open.retain(|key| {
                    !key.parse::<usize>()
                        .is_ok_and(|offset| (start..end).contains(&offset))
                });
            }
        } else {
            row.open.insert(key.into());
            row.stretch_opened = key.parse().ok().map(|key| (key, std::time::Instant::now()));
        }
        stretch::save_open(session, row_id, key, &row.open);
        app.hold_conversation_for_stretch();
        if opening && let Ok(key) = key.parse() {
            app.conversation_scroll.stretch_reveal = Some(Rc::new(StretchReveal {
                row: row_id.clone(),
                key,
                block: Cell::new(None),
                phase: Cell::new(StretchRevealPhase::AwaitingLayout),
            }));
        }
        app.list.remeasure_items(index..index + 1);
        cx.notify();
    });
}

fn fence_closed(raw: &str) -> bool {
    let Some((line, rest)) = raw.trim_start().split_once('\n') else {
        return false;
    };
    let Some(&marker) = line.as_bytes().first() else {
        return false;
    };
    if !matches!(marker, b'`' | b'~') {
        return false;
    }
    let run = line.bytes().take_while(|&byte| byte == marker).count();
    let close = rest
        .trim_end()
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .trim();
    run >= 3 && close.len() >= run && close.bytes().all(|byte| byte == marker)
}

fn streaming_ui_field<'a>(source: &'a str, key: &str) -> Option<&'a str> {
    let (_, value) = source.split_once(key)?;
    value
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')
}

fn streaming_topic_title(source: &str) -> String {
    let Some(title) = streaming_ui_field(source, "\"title\"") else {
        return String::new();
    };
    let mut chars = title.char_indices();
    let mut end = 0;
    while let Some((offset, ch)) = chars.next() {
        match ch {
            '"' => break,
            '\\' => {
                let Some((offset, escape)) = chars.next() else {
                    break;
                };
                if escape == 'u' {
                    if (&mut chars)
                        .take(4)
                        .filter(|(_, ch)| ch.is_ascii_hexdigit())
                        .count()
                        != 4
                    {
                        break;
                    }
                    end = offset + 5;
                } else {
                    end = offset + escape.len_utf8();
                }
            }
            _ => end = offset + ch.len_utf8(),
        }
    }
    let raw = &title[..end];
    serde_json::from_str(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_owned())
}

fn fenced_table(body: &str) -> Option<TableSpec> {
    let parsed = serde_json::from_str::<Value>(body).ok()?;
    let cap = |text: &str, max| text.chars().take(max).collect::<String>();
    let text = |key, max| {
        cap(
            parsed.get(key).and_then(Value::as_str).unwrap_or_default(),
            max,
        )
    };
    let cells = |values: &[Value]| {
        values
            .iter()
            .take(12)
            .map(|value| match value {
                Value::Null => String::new(),
                Value::String(text) => cap(text, 300),
                value => cap(&value.to_string(), 300),
            })
            .collect::<Vec<_>>()
    };
    let title = text("title", 121);
    Some(TableSpec {
        title: if title.chars().count() > 120 {
            format!("{}…", cap(&title, 119))
        } else {
            title
        },
        note: text("note", 80),
        columns: cells(parsed.get("columns")?.as_array()?),
        rows: parsed
            .get("rows")?
            .as_array()?
            .iter()
            .take(200)
            .map(|row| row.as_array().map_or_else(Vec::new, |row| cells(row)))
            .collect(),
        align: parsed
            .get("align")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(12)
            .map(|value| match value.as_str() {
                Some("right") => Align::Right,
                Some("center") => Align::Center,
                _ => Align::Left,
            })
            .collect(),
    })
}

pub(crate) fn markdown_view(
    id: impl Into<gpui::ElementId>,
    source: impl Into<SharedString>,
    palette: Palette,
    scale: f32,
) -> TextView {
    let source = source.into();
    let has_embedded_images = source.contains("data:image/");
    style_markdown(
        TextView::markdown(id, source),
        has_embedded_images,
        palette,
        scale,
    )
    .on_link_click(|url, event, window, cx| {
        let open = match event {
            gpui::ClickEvent::Mouse(click) => matches!(click.up.button, MouseButton::Left | MouseButton::Middle),
            gpui::ClickEvent::Keyboard(_) => true,
            gpui::ClickEvent::Touch(click) => !click.long_press,
        };
        if !open {
            return;
        }
        if let Some(root) = window.root::<gpui_component::Root>().flatten()
            && let Ok(desktop) = root.read(cx).view().clone().downcast::<Desktop>()
            && open_app_link(url, &desktop.downgrade(), window, cx)
        {
            return;
        }
        cx.open_url(url);
    })
}

fn code_actions(
    lang: Option<SharedString>,
    code: SharedString,
    session: &str,
    desktop: &WeakEntity<Desktop>,
    palette: Palette,
    scale: f32,
    live: bool,
) -> gpui::Div {
    let (header, actions) = code_header(lang, code, session, desktop, palette, scale, live, None);
    header.group("code-frame").child(actions)
}

fn wraps_code(language: &str) -> bool {
    matches!(language.to_ascii_lowercase().as_str(), "" | "text" | "txt" | "plain" | "plaintext" | "markdown" | "md")
}

fn code_width(code: &str, font: Pixels, zoom: f32) -> Pixels {
    let columns = code.lines().map(|line| line.chars().count()).max().unwrap_or(1);
    font * (columns as f32 * 0.6) + px(66. * zoom)
}

fn highlighted_code(source: SharedString, palette: Palette, font: Pixels, line: Pixels) -> TextView {
    TextView::markdown("highlighted-code", source)
        .style(highlighted_code_style(palette, font, line))
        .code_block_actions(|_, _, _| div())
}

fn highlighted_code_style(palette: Palette, font: Pixels, line: Pixels) -> TextViewStyle {
    let mut style = TextViewStyle::default().code_block(
        StyleRefinement::default()
            .font_family(CODE_FONT)
            .text_size(font)
            .line_height(line)
            .p(px(0.))
            .border_0()
            .bg(gpui::transparent_black()),
    );
    style.highlight_theme = palette.appearance.syntax_theme();
    style
}

/// A reply's highlighted code block, whose parse and highlights outlive the row's unmount.
#[derive(IntoElement)]
struct RetainedCode {
    source: SharedString,
    palette: Palette,
    font: Pixels,
    line: Pixels,
}

impl RenderOnce for RetainedCode {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        TextView::new(&retained_code(self.source, window, cx))
            .style(highlighted_code_style(self.palette, self.font, self.line))
            .code_block_actions(|_, _, _| div())
            .selectable(false)
    }
}

fn numbered_code(
    code: &str,
    content: AnyElement,
    palette: Palette,
    line_height: Pixels,
    zoom: f32,
) -> gpui::Div {
    div().flex().items_start()
        .child(
            div().flex_none().w(CODE_GUTTER * zoom).pr(px(12. * zoom)).text_right()
                .text_color(palette.appearance.color("--dot").unwrap_or(palette.muted))
                .children(
                    (1..=code.split('\n').count())
                        .map(|n| div().h(line_height).child(n.to_string())),
                ),
        )
        .child(div().flex_1().min_w_0().pr(px(18. * zoom)).child(content))
}

fn wrapped_code(
    code: &str,
    highlights: &[(Range<usize>, HighlightStyle)],
    palette: Palette,
    font_size: Pixels,
    line_height: Pixels,
    zoom: f32,
) -> gpui::Div {
    let mut start = 0;
    div()
        .w_full()
        .font_family(CODE_FONT)
        .text_size(font_size)
        .line_height(line_height)
        .children(code.split('\n').enumerate().map(|(index, line)| {
            let end = start + line.len();
            let line_highlights = highlights.iter().filter_map(|(range, style)| {
                let lo = range.start.max(start);
                let hi = range.end.min(end);
                (lo < hi).then(|| (lo - start..hi - start, *style))
            });
            let text = gpui::StyledText::new(if line.is_empty() { " ".to_owned() } else { line.to_owned() })
                .with_highlights(line_highlights.collect::<Vec<_>>());
            start = end + 1;
            div().flex().items_start().min_h(line_height)
                .child(div().w(CODE_GUTTER * zoom).flex_none().pr(px(12. * zoom)).text_right()
                    .text_color(palette.appearance.color("--dot").unwrap_or(palette.muted))
                    .child((index + 1).to_string()))
                .child(div().flex_1().min_w_0().pr(px(18. * zoom)).child(text))
        }))
}

fn code_header(
    lang: Option<SharedString>,
    code: SharedString,
    session: &str,
    desktop: &WeakEntity<Desktop>,
    palette: Palette,
    scale: f32,
    live: bool,
    bounds: Option<Rc<Cell<Bounds<Pixels>>>>,
) -> (gpui::Div, gpui::Stateful<gpui::Div>) {
    let language = lang.unwrap_or_else(|| "text".into());
    let title = if language.as_str() == "text" {
        tr("Code").into()
    } else {
        trf("{language} code", &[("language", &language)]).into()
    };
    let action_size = TypeRole::Meta.scaled(scale);
    let line_count = code.split('\n').count();
    let raw_code = code.clone();
    let draft = (!live).then(|| {
        let longest = code
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat((longest + 1).max(3));
        super::DraftText {
            session: session.to_owned(),
            desktop: desktop.clone(),
            text: format!("{fence}{language}\n{code}\n{fence}").into(),
            prefix: "",
            tooltip: tr("Attach this code to your message"),
            icon_only: false,
            font_size: action_size,
        }
    });
    let header = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .text_color(palette.muted)
        .text_size(TypeRole::Caption.scaled(scale))
        .child(div().flex_1().font_family(CODE_FONT).child(language.clone()))
        .children(draft.clone().map(|draft| {
            div()
                .id("send-code")
                .flex_none()
                .opacity(0.)
                .group_hover("code-frame", |style| style.opacity(1.))
                .in_focus(|style| style.opacity(1.))
                .child(draft)
        }))
        .child(super::CopyButton {
            palette: Some(palette),
            font_size: Some(action_size),
            ..copy_button("copy-code", "Copy the code", code)
        });
    let actions = div()
        .id("code-frame-actions")
        .flex()
        .items_center()
        .children(draft.map(|draft| {
            markdown_focus_button("read-code", title, draft, palette, scale, move |window| {
                bounds.as_ref().map(|bounds| bounds.get().size)
                    .filter(|size| size.width > px(0.))
                    .unwrap_or_else(|| size(
                        px(520.).min(window.viewport_size().width),
                        px(38.) + action_size * 1.75 * line_count.min(24) as f32,
                    ))
            }, Some((language, raw_code)))
                .icon(gpui_component::IconName::Maximize)
                .label("")
                .size(px(22.))
                .px_0()
        }));
    (header, actions)
}

fn markdown_focus_button(
    id: &'static str,
    title: SharedString,
    draft: super::DraftText,
    palette: Palette,
    scale: f32,
    inline_size: impl Fn(&Window) -> Size<Pixels> + 'static,
    code: Option<(SharedString, SharedString)>,
) -> Button {
    Button::new(id)
        .ghost()
        .tooltip(tr("Full screen"))
        .accessibility_label(trf("Open {title} full screen", &[("title", &title)]))
        .on_click(move |_, window, cx| {
            let source = draft.text.clone();
            let body_draft = draft.clone();
            let body_code = code.clone();
            let overlay = FocusOverlay::new(title.clone(), palette, FocusMode::Element(inline_size(window)),
                move |stage, _, _| {
                    let scale = scale * stage.scale;
                    if let Some((language, code)) = body_code.as_ref() {
                        let font = TypeRole::Meta.scaled(scale);
                        let line = font * 1.75;
                        let zoom = stage.scale;
                        let wrap = wraps_code(language);
                        let lines = if wrap {
                            wrapped_code(code, &[], palette, font, line, zoom).into_any_element()
                        } else {
                            numbered_code(
                                code,
                                highlighted_code(source.clone(), palette, font, line).into_any_element(),
                                palette, line, zoom,
                            ).min_w(code_width(code, font, zoom)).into_any_element()
                        };
                        return div().w_full().overflow_hidden().rounded(px(10.))
                            .border_1().border_color(palette.line).bg(palette.surface)
                            .child(
                                div().flex().items_center().gap(px(12.)).px(px(12. * zoom))
                                    .min_h(px(37.5 * zoom)).border_b_1().border_color(palette.line)
                                    .bg(palette.appearance.color("--surface2").unwrap_or(palette.surface))
                                    .child(div().flex_1().min_w_0().truncate().font_family(CODE_FONT)
                                        .text_size(TypeRole::Caption.scaled(scale))
                                        .text_color(palette.muted).child(language.clone()))
                                    .child(
                                        div().flex_none().max_w_full().flex().flex_wrap()
                                            .items_center().justify_end().gap(px(8.))
                                            .child(div().flex_none().child(body_draft.clone()))
                                            .child(div().flex_none().child(super::CopyButton {
                                                palette: Some(palette),
                                                font_size: Some(body_draft.font_size),
                                                ..copy_button("copy-code", "Copy the code", code.clone())
                                            })),
                                    ),
                            )
                            .child(
                                div().id("focus-code-body").w_full().font_family(CODE_FONT)
                                    .text_size(font).line_height(line).py(px(8. * zoom))
                                    .when(!wrap, |body| body.overflow_x_scroll().whitespace_nowrap())
                                    .child(lines),
                            )
                            .into_any_element();
                    }
                    style_markdown_sized(
                        TextView::markdown("focus-markdown-block", source.clone()),
                        false, palette, scale, 1., Some(stage.size.width),
                    ).code_block_actions(|_, _, _| div()).into_any_element()
                });
            let overlay = if code.is_none() {
                let draft = draft.clone();
                overlay.actions(move |_, _| div().flex_none().child(draft.clone()))
            } else {
                overlay
            };
            open_focus(overlay, window, cx);
        })
}

/// Selection inside one unwrapped code block, gutter included. A drag that leaves the frame
/// belongs to the reply's own view, which copies the block whole and in order.
#[derive(IntoElement)]
struct CodeSelect {
    key: ElementId,
    code: SharedString,
    lang: SharedString,
    desktop: WeakEntity<Desktop>,
    frame: Rc<Cell<Bounds<Pixels>>>,
    min_width: Pixels,
    content: gpui::AnyElement,
}

#[derive(Default)]
struct CodePick {
    code: SharedString,
    frame: Rc<Cell<Bounds<Pixels>>>,
    origin: Point<Pixels>,
    font: Option<Font>,
    font_size: Pixels,
    line_height: Pixels,
    anchor: usize,
    cursor: usize,
    dragging: bool,
    shown: bool,
}

impl CodePick {
    fn range(&self) -> Option<Range<usize>> {
        let range = self.anchor.min(self.cursor)..self.anchor.max(self.cursor).min(self.code.len());
        (self.shown && !range.is_empty()).then_some(range)
    }

    fn lines(&self) -> impl Iterator<Item = (usize, &str)> {
        self.code.split('\n').scan(0, |start, line| {
            let at = *start;
            *start += line.len() + 1;
            Some((at, line))
        })
    }

    fn shape(&self, line: &str, window: &Window) -> Option<ShapedLine> {
        let font = self.font.clone()?;
        let run = TextRun {
            len: line.len(),
            font,
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        Some(
            window
                .text_system()
                .shape_line(line.to_owned().into(), self.font_size, &[run], None),
        )
    }

    fn index_at(&self, position: Point<Pixels>, window: &Window) -> usize {
        let row = ((position.y - self.origin.y) / self.line_height).floor();
        if row < 0. {
            return 0;
        }
        let Some((start, line)) = self.lines().nth(row as usize) else {
            return self.code.len();
        };
        let column = self.shape(line, window).map_or(0, |shaped| {
            shaped.closest_index_for_x(position.x - self.origin.x)
        });
        start + column.min(line.len())
    }

    /// The word (double click) or line (triple click) around `index`.
    fn unit_at(&self, index: usize, clicks: usize) -> Range<usize> {
        let Some((start, line)) = self.lines().take_while(|(start, _)| *start <= index).last()
        else {
            return index..index;
        };
        if clicks > 2 {
            return start..start + line.len();
        }
        let at = index - start;
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let Some(ch) = line[at..].chars().next() else {
            return index..index;
        };
        if !word(ch) {
            return index..index + ch.len_utf8();
        }
        let from = line[..at]
            .char_indices()
            .rev()
            .take_while(|(_, ch)| word(*ch))
            .last()
            .map_or(at, |(ix, _)| ix);
        let to = line[at..]
            .char_indices()
            .find(|(_, ch)| !word(*ch))
            .map_or(line.len(), |(ix, _)| at + ix);
        start + from..start + to
    }

    fn paint(&self, color: gpui::Hsla, window: &mut Window) {
        let Some(range) = self.range() else {
            return;
        };
        let newline = self.font_size * 0.5;
        for (row, (start, line)) in self.lines().enumerate() {
            let end = start + line.len();
            if end < range.start || start > range.end {
                continue;
            }
            let Some(shaped) = self.shape(line, window) else {
                return;
            };
            let left = shaped.x_for_index(range.start.saturating_sub(start).min(line.len()));
            let right = if range.end <= end {
                shaped.x_for_index(range.end - start)
            } else {
                shaped.width() + newline
            };
            let top = self.origin.y + self.line_height * row as f32;
            window.paint_quad(fill(
                Bounds::from_corners(
                    point(self.origin.x + left, top),
                    point(self.origin.x + right, top + self.line_height),
                ),
                color,
            ));
        }
    }
}

impl RenderOnce for CodeSelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.key, cx, |_, cx| {
            (
                cx.focus_handle(),
                Rc::new(RefCell::new(CodePick::default())),
            )
        });
        let (focus, pick) = state.read(cx).clone();
        {
            let mut pick = pick.borrow_mut();
            if pick.code != self.code {
                pick.shown &= self.code.starts_with(pick.code.as_ref());
                pick.code = self.code;
            }
            pick.frame = self.frame;
        }
        let color = cx.theme().selection;
        let desktop = self.desktop;
        let lang = self.lang;
        div()
            .relative()
            .min_w(self.min_width)
            .track_focus(&focus)
            .cursor_text()
            // Right-click reading skips code, as the web skips `.frame`.
            .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_action({
                let pick = pick.clone();
                move |_: &gpui_component::input::Copy, _, cx| {
                    let pick = pick.borrow();
                    match pick.range() {
                        Some(range) => cx.write_to_clipboard(ClipboardItem::new_string(
                            pick.code[range].to_owned(),
                        )),
                        None => cx.propagate(),
                    }
                }
            })
            .on_action({
                let pick = pick.clone();
                move |_: &gpui_component::input::SelectAll, window, cx| {
                    pick.borrow_mut().shown = false;
                    window.refresh();
                    cx.propagate();
                }
            })
            .child(
                canvas(
                    {
                        let pick = pick.clone();
                        move |bounds, window, _| {
                            let style = window.text_style();
                            let mut pick = pick.borrow_mut();
                            pick.origin = bounds.origin + point(CODE_GUTTER, px(0.));
                            pick.font_size = style.font_size.to_pixels(window.rem_size());
                            pick.line_height = style.line_height_in_pixels(window.rem_size());
                            pick.font = Some(style.font());
                            window.insert_hitbox(bounds, HitboxBehavior::Normal)
                        }
                    },
                    move |_, hitbox, window, _| {
                        pick.borrow().paint(color, window);
                        window.on_mouse_event({
                            let pick = pick.clone();
                            move |event: &MouseDownEvent, phase, window, _| {
                                if !phase.bubble() || event.button != MouseButton::Left {
                                    return;
                                }
                                let mut pick = pick.borrow_mut();
                                if !hitbox.is_hovered(window) {
                                    if pick.shown || pick.dragging {
                                        pick.shown = false;
                                        pick.dragging = false;
                                        window.refresh();
                                    }
                                    return;
                                }
                                let index = pick.index_at(event.position, window);
                                if event.click_count > 1 {
                                    let unit = pick.unit_at(index, event.click_count);
                                    (pick.anchor, pick.cursor) = (unit.start, unit.end);
                                } else if event.modifiers.shift && pick.shown {
                                    pick.cursor = index;
                                } else {
                                    (pick.anchor, pick.cursor) = (index, index);
                                }
                                pick.dragging = event.click_count == 1;
                                pick.shown = pick.anchor != pick.cursor;
                                window.refresh();
                            }
                        });
                        window.on_mouse_event({
                            let pick = pick.clone();
                            move |event: &MouseMoveEvent, phase, window, _| {
                                let mut pick = pick.borrow_mut();
                                if !phase.bubble() || !pick.dragging {
                                    return;
                                }
                                if event.pressed_button != Some(MouseButton::Left) {
                                    pick.dragging = false;
                                    return;
                                }
                                pick.cursor = pick.index_at(event.position, window);
                                // Past the frame the reply's view selects the block whole.
                                pick.shown = pick.frame.get().contains(&event.position)
                                    && pick.anchor != pick.cursor;
                                window.refresh();
                            }
                        });
                        let selection_pick = pick.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if !phase.bubble() || event.button != MouseButton::Left {
                                return;
                            }
                            let mut pick = pick.borrow_mut();
                            pick.dragging = false;
                            // Copy then reaches this block before the reply's view.
                            if pick.shown {
                                focus.focus(window, cx);
                                drop(pick);
                                let pick = Rc::downgrade(&selection_pick);
                                let lang = lang.clone();
                                let _ = desktop.update(cx, |app, cx| {
                                    app.set_code_selection(Box::new(move |window| {
                                        let pick = pick.upgrade()?;
                                        let pick = pick.borrow();
                                        let range = pick.range()?;
                                        let mut rects = pick.lines().enumerate().filter_map(|(row, (start, line))| {
                                            let end = start + line.len();
                                            if end <= range.start || start >= range.end {
                                                return None;
                                            }
                                            let shaped = pick.shape(line, window)?;
                                            let x = |index: usize| pick.origin.x + shaped.x_for_index(index);
                                            let top = pick.origin.y + pick.line_height * row as f32;
                                            Some(Bounds::from_corners(
                                                point(x(range.start.saturating_sub(start)), top),
                                                point(x(range.end.min(end) - start), top + pick.line_height),
                                            ))
                                        });
                                        let first = rects.next()?;
                                        let last = rects.last().unwrap_or(first);
                                        Some(super::find::SelectionSpot::code(&pick.code[range.clone()], &lang, first, last))
                                    }));
                                    app.refresh_transcript_selection(Some(event.position), window, cx);
                                });
                            }
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(self.content)
    }
}

pub(super) fn style_markdown(
    view: TextView,
    has_embedded_images: bool,
    palette: Palette,
    scale: f32,
) -> TextView {
    style_markdown_frames(view, has_embedded_images, palette, scale, 1.)
}

pub(super) fn reply_heading_size(level: u8, scale: f32) -> Pixels {
    px(match level {
        1 => 24.,
        2 => 21.,
        3 => 18.,
        _ => 16.,
    } * scale)
}

pub(super) fn reply_heading_margin(window: &Window) -> Pixels {
    (px(22.) - window.rem_size() * MARKDOWN_PARAGRAPH_GAP).max(px(0.))
}

pub(super) fn style_markdown_frames(
    view: TextView,
    has_embedded_images: bool,
    palette: Palette,
    scale: f32,
    frame_opacity: f32,
) -> TextView {
    style_markdown_sized(view, has_embedded_images, palette, scale, frame_opacity, None)
}

fn style_markdown_sized(
    view: TextView,
    has_embedded_images: bool,
    palette: Palette,
    scale: f32,
    frame_opacity: f32,
    focus_width: Option<Pixels>,
) -> TextView {
    let code_size = TypeRole::Meta.scaled(scale);
    let mut code = StyleRefinement::default()
        .font_family(CODE_FONT)
        .text_size(code_size)
        .line_height(code_size * 1.75)
        .bg(palette.surface)
        .border_1()
        .border_color(palette.line)
        .opacity(frame_opacity)
        .rounded(px(10.));
    if focus_width.is_none() {
        code = code.max_h(px(360.));
        code.overflow.y = Some(Overflow::Scroll);
    }
    code.overflow.x = Some(Overflow::Scroll);
    let mut table = StyleRefinement::default()
        .bg(palette.surface)
        .border_color(palette.line)
        .w(focus_width.unwrap_or(px(520.)))
        .max_w_full()
        // Kit scales inline code by .875; the web uses .86 of the table text.
        .text_size(TypeRole::Ui.scaled(scale) * (0.86 / 0.875))
        .line_height(gpui::relative(1.6))
        .rounded(px(10.));
    table.overflow.x = Some(Overflow::Scroll);
    let mut style = TextViewStyle::default()
        .paragraph_gap(rems(MARKDOWN_PARAGRAPH_GAP))
        .heading_font_size(move |level, _| reply_heading_size(level, scale))
        .inline_code(HighlightStyle {
            background_color: Some(palette.soft),
            ..Default::default()
        })
        .code_block(code)
        .table(table)
        .table_head(
            StyleRefinement::default()
                .bg(palette.surface)
                .text_color(palette.appearance.color("--faint").unwrap_or(palette.muted))
                .font_weight(gpui::FontWeight::NORMAL)
                .text_size(TypeRole::Caption.scaled(scale)),
        )
        .table_cell(
            StyleRefinement::default()
                .border_color(gpui::transparent_black())
                .px(px(14.))
                .py(px(7.)),
        );
    style.highlight_theme = palette.appearance.syntax_theme();
    let view = view
        .style(style)
        .selectable(true)
        .inline_code_style(
            StyleRefinement::default()
                .font_family(CODE_FONT)
                .rounded(px(5.))
                .px(px(4.)),
        )
        .blockquote_style(
            StyleRefinement::default()
                .border_l_2()
                .border_color(palette.line)
                .text_color(palette.muted)
                .pl(px(14.)),
        )
        .code_block_actions(move |block, _, _| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .opacity(frame_opacity)
                .text_color(palette.muted)
                .text_size(TypeRole::Caption.scaled(scale))
                .child(div().child(block.lang().unwrap_or_else(|| "text".into())))
                .child(super::CopyButton {
                    font_size: Some(TypeRole::Meta.scaled(scale)),
                    ..copy_button("copy-code", "Copy the code", block.code())
                })
        });
    // The toolkit's built-in data URL decoder requires its default image source.
    if has_embedded_images {
        view
    } else {
        view.image_source(|uri| {
            image_source(uri).unwrap_or_else(|| ImageSource::Custom(Arc::new(|_, _| None)))
        })
    }
}

pub(super) fn image_source(src: &str) -> Option<ImageSource> {
    local_image_path(src).map(Images::thumbnail)
}

pub(super) fn thumbnail_size(src: &str, max_height: f32) -> Option<(f32, f32)> {
    let (_, dimensions) = src.rsplit_once("#wh=")?;
    let (width, height) = dimensions.split_once('x')?;
    let width = width.parse::<u32>().ok()? as f32;
    let height = height.parse::<u32>().ok()? as f32;
    if width == 0. || height == 0. {
        return None;
    }
    let scale = (max_height / height).min(1.);
    Some((width * scale, height * scale))
}

fn image_block(raw: &str, web_url: Option<&str>) -> Option<(ConversationImage, String)> {
    if raw.contains('\n') || raw.starts_with('`') {
        return None;
    }
    let raw = raw.trim_start_matches(['-', '*']).trim();
    let (path, label) =
        if let Some((label, path)) = raw.strip_suffix(')').and_then(|raw| raw.split_once("](")) {
            let label = label.trim_start_matches('!').strip_prefix('[')?;
            (path.trim_start_matches('<').trim_end_matches('>'), label)
        } else {
            (raw.trim_matches('`'), "")
        };
    let media = markdown_image(path, raw.starts_with("!["), web_url)?;
    let label = if label.is_empty() {
        match &media {
            ConversationImage::Local(path) => path.file_name()?.to_string_lossy().into_owned(),
            ConversationImage::Remote(_) => tr("Image").to_owned(),
        }
    } else {
        label.to_owned()
    };
    Some((media, label))
}

fn markdown_image(path: &str, embedded: bool, web_url: Option<&str>) -> Option<ConversationImage> {
    let local = local_image_path(path).map(ConversationImage::Local);
    if local.is_some() || !embedded {
        return local;
    }
    ConversationImage::attachment(path, web_url).or_else(|| ConversationImage::remote(path))
}

pub(crate) fn local_image_path(src: &str) -> Option<PathBuf> {
    let path = if let Some(src) = src.strip_prefix("/files/local/") {
        let (_, path) = src.split_once('/')?;
        let path = path.split(['#', '?']).next()?;
        if cfg!(windows) || path.starts_with("%2F") || path.starts_with("%2f") {
            decode_path(path)?
        } else {
            decode_path(&format!("/{path}"))?
        }
    } else if let Some(path) = src.strip_prefix("file://") {
        #[cfg(windows)]
        let path = path.strip_prefix('/').unwrap_or(path);
        decode_path(path)?
    } else if cfg!(windows) && Path::new(src).is_absolute() {
        src.to_owned()
    } else if src.starts_with('/') && !src.starts_with("//") && !src.starts_with("/files/") {
        decode_path(src)?
    } else {
        return None;
    };
    let path = PathBuf::from(path);
    #[cfg(windows)]
    if !matches!(
        path.components().next(),
        Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
    ) {
        return None;
    }
    if path.is_absolute() && is_raster(&path) {
        Some(path)
    } else {
        None
    }
}

fn is_raster(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp"
            )
        })
}

fn decode_path(path: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut raw = path.bytes();
    while let Some(byte) = raw.next() {
        let num = |b| {
            char::from(b)
                .to_digit(16)
                .map(|digit| u8::try_from(digit).unwrap_or_default())
        };
        if byte == b'%' {
            bytes.push(num(raw.next()?)? * 16 + num(raw.next()?)?);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

pub(super) fn app_path<'a>(url: &'a str, origin: Option<&str>) -> Option<&'a str> {
    if url.starts_with('/') && !url.starts_with("//") {
        return Some(url);
    }
    let absolute = url.strip_prefix("http://")?;
    let (authority, path) = absolute.split_at(absolute.find('/')?);
    let (_, port) = origin?.rsplit_once(':')?;
    let (host, url_port) = authority.rsplit_once(':')?;
    (matches!(host, "localhost" | "127.0.0.1" | "[::1]") && url_port == port)
        .then_some(path)
}

pub(crate) fn open_app_link(
    url: &str,
    desktop: &WeakEntity<Desktop>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(app) = desktop.upgrade() else { return false };
    let origin = app.read(cx).web_url();
    let Some(route) = app_path(url, origin.as_deref()) else { return false };
    if let Some(query) = route.strip_prefix("/?")
        && let Some(id) = query.split('#').next().unwrap_or_default().split('&')
            .find_map(|part| part.strip_prefix("resume="))
            .and_then(decode_path)
            .filter(|id| !id.is_empty())
    {
        app.update(cx, |app, cx| app.open_session(id, window, cx));
        return true;
    }
    let Some(file) = route.strip_prefix("/files/") else { return false };
    let (path, fragment) = file.split_once('#').unwrap_or((file, ""));
    let Some(name) = path.split('?').next()
        .and_then(|path| path.rsplit('/').next())
        .and_then(decode_path)
    else { return false };
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    if is_raster(Path::new(name)) {
        let Some(image) = ConversationImage::attachment(route, origin.as_deref()) else { return false };
        image.open(name.into(), desktop.clone(), window, cx);
        return true;
    }
    let extension = Path::new(name).extension().and_then(|ext| ext.to_str())
        .unwrap_or_default().to_ascii_lowercase();
    let language = match extension.as_str() {
        "txt" | "log" | "csv" | "tsv" => "text",
        "md" | "markdown" => "markdown",
        "html" | "htm" | "xml" | "svg" | "css" | "json" | "toml" | "yaml" | "yml"
        | "rs" | "js" | "jsx" | "tsx" | "ts" | "py" | "sh" | "sql" | "go" | "java"
        | "c" | "cpp" | "h" | "rb" | "php" | "swift" => extension.as_str(),
        "mjs" | "cjs" => "js",
        _ => return false,
    };
    if let Some((_, encoded)) = path.strip_prefix("local/").and_then(|local| local.split_once('/'))
        && let Some(path) = decode_path(encoded.split('?').next().unwrap_or_default())
    {
        let path = if Path::new(&path).is_absolute() { path } else { format!("/{path}") };
        let line = fragment.strip_prefix('L').and_then(|line| line.split('-').next())
            .and_then(|line| line.parse().ok());
        if app.update(cx, |app, cx| app.open_file_view(&path, line, window, cx)) {
            return true;
        }
    }
    let Some(url) = browser_url(route, origin.as_deref()) else { return false };
    let palette = app.read(cx).palette;
    let language = language.to_owned();
    let content = cx.new(|_| None::<Result<SharedString, ()>>);
    let pending = content.downgrade();
    let url = url.split('#').next().unwrap_or_default().to_owned();
    let fetch = cx.background_executor().spawn(async move { read_file_preview(&url, &language) });
    window.spawn(cx, async move |cx| {
        let result = fetch.await;
        let _ = cx.update(|window, cx| {
            if pending.update(cx, |content, _| *content = Some(result)).is_ok() {
                window.refresh();
            }
        });
    }).detach();
    let overlay = FocusOverlay::new(name.to_owned(), palette, FocusMode::MonoText, move |stage, _, cx| {
        match content.read(cx) {
            Some(Ok(source)) => {
                let font = stage.text_size.unwrap_or(px(16.));
                highlighted_code(source.clone(), palette, font, font * 1.5).into_any_element()
            }
            Some(Err(())) => div().id("file-preview-error").role(Role::Alert)
                .child(tr("File preview unavailable")).into_any_element(),
            None => div().id("file-preview-loading").role(Role::Status)
                .child(tr("Loading…")).into_any_element(),
        }
    });
    open_focus(overlay, window, cx);
    true
}

fn read_file_preview(url: &str, language: &str) -> Result<SharedString, ()> {
    const MAX_BYTES: usize = 256 * 1024;
    let output = Command::new("curl")
        .args(["-q", "--silent", "--fail", "--globoff", "--proto", "=http",
            "--noproxy", "*", "--max-time", "8", "--max-filesize"])
        .arg(MAX_BYTES.to_string())
        .args(["--url", url])
        .output()
        .map_err(|_| ())?;
    if !output.status.success() || output.stdout.len() > MAX_BYTES {
        return Err(());
    }
    let text = String::from_utf8(output.stdout).map_err(|_| ())?;
    if text.contains('\0') {
        return Err(());
    }
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or_default();
    let fence = "`".repeat((longest + 1).max(3));
    Ok(format!("{fence}{language}\n{text}\n{fence}").into())
}

pub(super) fn browser_url(url: &str, web_url: Option<&str>) -> Option<String> {
    if url.starts_with("https://") || url.starts_with("http://") {
        return Some(url.to_owned());
    }
    if !url.starts_with("/files/") {
        return None;
    }
    let base = web_url?.split_once("://")?;
    let host = base.1.split('/').next()?;
    Some(format!("{}://{host}{url}", base.0))
}
