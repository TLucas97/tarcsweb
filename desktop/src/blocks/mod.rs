#![allow(dead_code)]

use crate::i18n::{tr, trf};

mod cards;
mod charts;
mod diagram;
mod local_request;
mod structure;

#[allow(unused_imports)]
pub(crate) use cards::{
    CloseReplay, ReplayInfo, observe_upload_notice, open_replay, permission_feedback_open, remember_replay, replay_open, forget_closed_replays,
    render_permission_card, render_plan_card, render_show_plan, render_table_card, render_tool_card,
};
pub(crate) use local_request::local_request;

use crate::{
    conversation::Row,
    shell::Desktop,
    theme::{
        Palette, TextScale, TypeRole,
        block_motion::{self, BlockMotion, Cue, Entrance, Sample},
        focus_overlay::{FocusMode, FocusOverlay, FocusStage, open_focus},
    },
};
use gpui::{
    AnyElement, App, Div, ElementId, Global, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, SharedString, Size, StatefulInteractiveElement,
    Styled, WeakEntity, Window, canvas, div, prelude::FluentBuilder, px, relative, size,
};
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants as _},
};
use serde_json::Value;
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Deref,
    rc::Rc,
};

pub(crate) struct BlockContext<'a> {
    pub session_id: &'a str,
    pub palette: Palette,
    pub text_scale: TextScale,
    pub desktop: WeakEntity<Desktop>,
    pub find: Option<InPlaceFind>,
}

pub(crate) fn pending_activity(
    label: impl Into<SharedString>,
    p: Palette,
    scale: TextScale,
) -> Div {
    use crate::dock::led::{Led, LedPattern};
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .min_w_0()
        .text_size(scale.reading_size(crate::theme::TypeRole::Ui))
        .text_color(p.muted)
        .child(Led::new(
            "pending-block",
            LedPattern::Calm,
            p.accent,
            p.accent.opacity(0.12),
            false,
        ))
        .child(div().min_w_0().child(label.into()))
}

// The open Find query for a card holding the current match; `found` reports a label marked in place.
#[derive(Clone)]
pub(crate) struct InPlaceFind {
    pub query: SharedString,
    pub found: Rc<std::cell::Cell<bool>>,
}

// A legend or row label with the Find query marked in the accent fill, as the web's highlight.
fn found_text(ctx: &BlockContext<'_>, text: String) -> AnyElement {
    let Some(find) = ctx.find.as_ref().filter(|find| !find.query.is_empty()) else {
        return text.into_any_element();
    };
    let query = find.query.to_lowercase();
    let length = find.query.chars().count();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for (start, _) in text.char_indices() {
        if ranges.last().is_some_and(|last| start < last.end)
            || !text[start..].to_lowercase().starts_with(&query)
        {
            continue;
        }
        let end = text[start..].char_indices().nth(length).map_or(text.len(), |(i, _)| start + i);
        ranges.push(start..end);
    }
    if ranges.is_empty() {
        return text.into_any_element();
    }
    find.found.set(true);
    let p = ctx.palette;
    let style = gpui::HighlightStyle {
        color: Some(p.appearance.color("--on-accent").unwrap_or(p.on_fill)),
        background_color: Some(p.appearance.color("--accent-solid").unwrap_or(p.accent)),
        ..Default::default()
    };
    gpui::StyledText::new(text)
        .with_highlights(ranges.into_iter().map(|range| (range, style)))
        .into_any_element()
}

fn text_width(window: &mut Window, text: &str, size: gpui::Pixels) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let run = gpui::TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.to_owned().into(), size, &[run], None)
        .width
        .into()
}

struct VisualContext<'a, 'b> {
    block: &'a BlockContext<'b>,
    stage: Option<FocusStage>,
    motion: Option<VisualMotion>,
}

#[derive(Default)]
struct VisualDiagnostic(Cell<Option<String>>);

impl VisualDiagnostic {
    fn checked<T>(&self, value: Option<T>, issue: std::fmt::Arguments<'_>) -> Option<T> {
        if value.is_none() {
            self.0.set(Some(issue.to_string()));
        }
        value
    }
}

impl<'b> Deref for VisualContext<'_, 'b> {
    type Target = BlockContext<'b>;

    fn deref(&self) -> &Self::Target {
        self.block
    }
}

type BlockRenderer = fn(&Value, &VisualContext<'_, '_>, &VisualDiagnostic) -> Option<AnyElement>;

const BLOCK_RENDERERS: &[(&str, BlockRenderer)] = &[
    ("chart", |data, ctx, _| charts::chart(data, ctx)),
    ("stats", |data, ctx, _| charts::stats(data, ctx)),
    ("compare", structure::compare),
    ("timeline", structure::timeline),
    ("steps", structure::steps),
    ("checklist", structure::checklist),
    ("callout", structure::callout),
    ("kv", structure::kv),
    ("donut", |data, ctx, _| charts::donut(data, ctx)),
    ("progress", |data, ctx, _| charts::progress(data, ctx)),
    ("heatmap", |data, ctx, _| charts::heatmap(data, ctx)),
    ("proscons", structure::proscons),
    ("matrix", structure::matrix),
    ("diagram", |data, ctx, _| diagram::diagram(data, ctx)),
    ("files", structure::files),
    ("beforeafter", structure::beforeafter),
    ("tree", structure::tree),
    ("topic", structure::topic),
];

pub(crate) fn render_block(
    kind: &str,
    data: &Value,
    context: &BlockContext<'_>,
) -> Option<AnyElement> {
    let key = ("tool-visual-motion", block_key(kind, data, context)).into();
    render_visual(Some(kind), data, &VisualContext {
        block: context,
        stage: None,
        motion: Some(VisualMotion::new(kind, data, key, true, false, false)),
    }).ok()
}

pub(crate) fn render_occurrence(
    data: &Value,
    context: &BlockContext<'_>,
    key: ElementId,
    live: bool,
    lite: bool,
) -> Result<AnyElement, String> {
    let kind = data.get("type").and_then(Value::as_str);
    let motion = VisualMotion::new(kind.unwrap_or_default(), data, key, false, live, lite);
    render_visual(kind, data, &VisualContext {
        block: context,
        stage: None,
        motion: Some(motion),
    })
}

fn render_visual(
    kind: Option<&str>,
    data: &Value,
    context: &VisualContext<'_, '_>,
) -> Result<AnyElement, String> {
    if !data.is_object() {
        return Err("block: Expected an object".into());
    }
    let Some((kind, render)) = BLOCK_RENDERERS.iter().find(|(key, _)| Some(*key) == kind) else {
        let value = data.get("type").unwrap_or(&Value::Null);
        return Err(format!("Unknown type {value}"));
    };
    let kind = *kind;
    if kind != "topic" && kind != "callout" && data.get("title").is_some_and(|v| !v.is_string()) {
        return Err("title: Expected a string".into());
    }
    let diagnostic = VisualDiagnostic::default();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(data, context, &diagnostic)))
        .map_err(|_| "Render error".to_owned())?
        .ok_or_else(|| diagnostic.0.take().unwrap_or_else(|| format!("{kind}: Invalid block")))
}

fn block_key(kind: &str, data: &Value, ctx: &BlockContext<'_>) -> u64 {
    let mut hash = DefaultHasher::new();
    (kind, ctx.session_id, data).hash(&mut hash);
    hash.finish()
}

fn card(
    data: &Value,
    ctx: &VisualContext<'_, '_>,
    label: &str,
    width: f32,
    body: impl IntoElement,
) -> AnyElement {
    card_with_header(data, ctx, label, width, body, None)
}

fn card_with_header(
    data: &Value,
    ctx: &VisualContext<'_, '_>,
    label: &str,
    width: f32,
    body: impl IntoElement,
    metadata: Option<AnyElement>,
) -> AnyElement {
    let custom_title = string(data, &["title"]).filter(|s| !s.is_empty());
    let has_title = custom_title.is_some();
    let title = custom_title.unwrap_or_else(|| label.into());
    let p = ctx.palette;
    if let Some(stage) = ctx.stage {
        let scale = ctx.text_scale.multiplier() * stage.scale;
        return div()
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .text_size(TypeRole::Ui.scaled(scale))
            .line_height(px(20. * scale))
            .children(metadata)
            .child(body)
            .into_any_element();
    }
    let (source, send_label) = if let Some(spec) = data.get("legacySpec") {
        let source = serde_json::to_string_pretty(spec).unwrap_or_default();
        (format!("Chart (show_chart spec):\n\n```json\n{source}\n```"), tr("Send chart spec"))
    } else {
        let source = serde_json::to_string_pretty(data).unwrap_or_default();
        (format!("```ui\n{source}\n```"), "Send to chat")
    };
    let send = draft_action(ctx, source.clone())
        .size(px(22.))
        .rounded(px(6.))
        .accessibility_label(tr(send_label))
        .tooltip(tr(send_label));
    let kind = data
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let kind_is_callout = kind == "callout";
    let floating = !has_title && matches!(kind.as_str(), "callout" | "stats");
    let inline_metadata = matches!(kind.as_str(), "chart" | "donut");
    let key = block_key(&kind, data, ctx);
    let session = ctx.session_id.to_owned();
    let desktop = ctx.desktop.clone();
    let palette = ctx.palette;
    let scale = ctx.text_scale;
    let full_data = data.clone();
    let full_title = title.clone();
    let bounds = Rc::new(Cell::new(size(px(width), px(96.))));
    let inline_size = bounds.clone();
    let focus = Button::new("focus-block").cursor_pointer()
        .size(px(22.))
        .rounded(px(6.))
        .ghost()
        .icon(gpui_kit_assets::IconName::Maximize)
        .accessibility_label(trf("Open {title} full screen", &[("title", &title)]))
        .tooltip(tr("Full screen"))
        .on_click(move |_, window, cx| {
            let (name, kind, data, session, desktop) = (
                full_title.clone(),
                kind.clone(),
                full_data.clone(),
                session.clone(),
                desktop.clone(),
            );
            let action_session = session.clone();
            let action_desktop = desktop.clone();
            let action_source = source.clone();
            let overlay = FocusOverlay::new(name, palette, FocusMode::Element(inline_size.get()), move |stage, _, _| {
                let block = BlockContext {
                    session_id: &session,
                    palette,
                    text_scale: scale,
                    desktop: desktop.clone(),
                    find: None,
                };
                div().w_full().children(render_visual(Some(&kind), &data, &VisualContext {
                    block: &block,
                    stage: Some(stage),
                    motion: None,
                }).ok())
            }).actions(move |_, _| {
                draft_action(&BlockContext {
                    session_id: &action_session,
                    palette,
                    text_scale: scale,
                    desktop: action_desktop.clone(),
                    find: None,
                }, action_source.clone())
                    .size(px(22.))
                    .accessibility_label(tr(send_label))
                    .tooltip(send_label)
            });
            open_focus(overlay, window, cx);
        });
    let p = ctx.palette;
    let scale = ctx.text_scale;
    let actions = div()
        .id("visual-actions")
        .flex()
        .items_center()
        .gap(px(if floating { 2. } else { 12. }))
        .flex_shrink_0()
        .child(send)
        .when(floating, |el| {
            el.absolute()
                .top(px(6.))
                .right(px(6.))
                .p(px(1.))
                .rounded(px(8.))
                .bg(p.surface)
        });
    let frame = div()
        .id("visual-frame")
        .role(Role::Group)
        .aria_label(title.clone())
        .relative()
        .w(px(width))
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .bg(p.surface)
        .text_color(p.ink)
        .text_size(scale.reading_size(crate::theme::TypeRole::Ui))
        .line_height(px(20. * scale.multiplier()));
    let frame = frame.child(canvas(move |rect, _, _| bounds.set(rect.size), |_, _, _, _| {})
        .absolute().inset_0().size_full());
    HoverFrame {
        key: ("visual-frame-hover", key).into(),
        frame,
        replay: true,
        motion: ctx.motion.clone(),
        trailing_action: Some(focus),
        header: (!floating).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(7.))
                .border_b_1()
                .border_color(p.line)
                .bg(color(p, "--surface2", p.soft))
                .text_size(scale.reading_size(crate::theme::TypeRole::Meta))
                .child(
                    div()
                        .min_w_0()
                        .when(!inline_metadata, |title| title.flex_1())
                        .child(if kind_is_callout && has_title {
                            gpui_base::SelectableText::new("callout-title", title).into_any_element()
                        } else {
                            title.into_any_element()
                        }),
                )
                .children(metadata)
                .when(inline_metadata, |header| header.child(div().flex_1()))
        }),
        actions,
        body: body.into_any_element(),
    }
    .into_any_element()
}

fn frame(
    p: Palette,
    scale: TextScale,
    title: String,
    width: f32,
    body: impl IntoElement,
    action: impl IntoIterator<Item = Button>,
) -> AnyElement {
    frame_with_header(p, scale, title, width, body, action, None)
}

fn frame_with_header(
    p: Palette,
    scale: TextScale,
    title: String,
    width: f32,
    body: impl IntoElement,
    action: impl IntoIterator<Item = Button>,
    metadata: Option<AnyElement>,
) -> AnyElement {
    let heading = div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(9.))
        .child(title.clone())
        .justify_between()
        .flex_1()
        .children(metadata);
    frame_with_heading(p, scale, title, width, body, action, heading)
}

fn frame_with_heading(
    p: Palette,
    scale: TextScale,
    title: String,
    width: f32,
    body: impl IntoElement,
    action: impl IntoIterator<Item = Button>,
    heading: Div,
) -> AnyElement {
    let frame = div()
        .id("block-frame")
        .relative()
        .role(Role::Group)
        .aria_label(title.clone())
        .w(px(width))
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .bg(p.surface)
        .text_color(p.ink)
        .text_size(scale.reading_size(TypeRole::Ui))
        .line_height(px(21. * scale.multiplier()));
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .px(px(12.))
        .py(px(7.))
        .border_b_1()
        .border_color(p.line)
        .bg(color(p, "--surface2", p.soft))
        .text_size(scale.reading_size(TypeRole::Meta))
        .child(heading);
    HoverFrame {
        key: "tool-frame-hover".into(),
        frame,
        replay: false,
        motion: None,
        trailing_action: None,
        header: Some(header),
        actions: div()
            .id("frame-actions")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .children(action),
        body: body.into_any_element(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
pub(crate) struct HoverFrame {
    pub(crate) key: ElementId,
    pub(crate) frame: gpui::Stateful<Div>,
    pub(crate) replay: bool,
    pub(crate) motion: Option<VisualMotion>,
    pub(crate) trailing_action: Option<Button>,
    pub(crate) header: Option<Div>,
    pub(crate) actions: gpui::Stateful<Div>,
    pub(crate) body: AnyElement,
}

#[derive(Clone)]
pub(crate) struct VisualMotion {
    key: ElementId,
    historical: bool,
    streaming: bool,
    lite: bool,
    cue: Cue,
    end_ms: f32,
    staged_cues: bool,
    progress: MotionProgress,
}

impl VisualMotion {
    fn new(kind: &str, data: &Value, key: ElementId, historical: bool, streaming: bool, lite: bool) -> Self {
        use block_motion::duration::*;
        let cue = entrance_cue(kind, data);
        let end_ms = match kind {
            "chart" => (CHART_BAR + 320. + 3. * 40. + 160.).max(CHART_LINE + 60. + 3. * 70. + 180.),
            "donut" => DONUT_SWEEP + DONUT_LEGEND,
            "checklist" => {
                let count = field(data, &["items", "checks", "tasks"]).and_then(Value::as_array).map_or(1, Vec::len);
                420. + (count.saturating_sub(1) as f32 * 55.).min(420.)
            }
            "diagram" => {
                let edges = field(data, &["edges", "links", "arrows"]).and_then(Value::as_array).map_or(0, Vec::len);
                280. + 96. + 200. + edges as f32 * 30. + DIAGRAM_EDGE + DIAGRAM_ARROW
            }
            _ => cue.end_ms(),
        };
        Self {
            key, historical, streaming, lite, cue, end_ms,
            staged_cues: matches!(kind, "chart" | "donut" | "diagram" | "checklist"),
            progress: MotionProgress::default(),
        }
    }
}

#[derive(Clone, Default)]
struct MotionProgress(Rc<Cell<Option<Sample>>>);

impl MotionProgress {
    fn at(&self, cue: Cue) -> f32 {
        self.0.get().map_or(1., |sample| sample.progress(cue))
    }
}

#[derive(IntoElement)]
struct MotionFade<T: Styled + IntoElement + 'static> {
    body: T,
    motion: MotionProgress,
    cue: Cue,
}

impl<T: Styled + IntoElement + 'static> RenderOnce for MotionFade<T> {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.body.opacity(self.motion.at(self.cue))
    }
}

#[derive(Default)]
struct TranscriptMotion(BlockMotion);
impl Global for TranscriptMotion {}

fn entrance_cue(kind: &str, data: &Value) -> Cue {
    use block_motion::duration::*;
    match kind {
        "chart" if matches!(data.get("kind").and_then(Value::as_str), Some("line" | "area")) => {
            Cue::new(0., CHART_LINE)
        }
        "chart" => Cue::new(0., CHART_BAR),
        "stats" => Cue::new(0., STATS_TILE),
        "compare" => Cue::new(0., COMPARE_RISE),
        "timeline" => Cue::new(0., TIMELINE_TEXT),
        "steps" => Cue::new(0., STEPS_CAPTION),
        "checklist" => Cue::new(0., CHECKLIST_ITEM),
        "callout" => Cue::new(60., CALLOUT_TEXT),
        "kv" => Cue::new(0., KV_ROW),
        "donut" => Cue::new(0., DONUT_SWEEP),
        "progress" => Cue::new(0., PROGRESS_ROW),
        "heatmap" => Cue::new(0., HEATMAP_CELL),
        "proscons" => Cue::new(0., PROSCONS_RISE),
        "matrix" => Cue::new(0., MATRIX_HEADER),
        "diagram" => Cue::new(0., DIAGRAM_NODE),
        "files" => Cue::new(0., FILES_ROW),
        "beforeafter" => Cue::new(0., BEFORE_AFTER_LINE),
        "tree" => Cue::new(0., TREE_ROW),
        _ => Cue::new(0., 300.),
    }
}

impl RenderOnce for HoverFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fade = window.use_keyed_state(self.key.clone(), cx, |_, cx| {
            (
                crate::theme::HoverFade::default(),
                cx.focus_handle(),
                Entrance::default(),
                Rc::new(Cell::new(false)),
            )
        });
        let visible = fade.read(cx).3.clone();
        let focus = fade.read(cx).1.clone();
        let held = focus.contains_focused(window, cx) || window.last_input_was_touch();
        let (opacity, progress, replay) = fade.update(cx, |(hover, _, entrance, _), cx| {
            let opacity = hover.opacity(held || hover.hovered, window, cx);
            let Some(motion) = self.motion.as_ref() else { return (opacity, 1., 0.) };
            let visible = visible.get();
            cx.default_global::<TranscriptMotion>().0.begin(
                motion.key.clone(), entrance, visible, motion.historical,
            );
            let sample = entrance.sample(motion.end_ms, visible, motion.lite, motion.streaming, window, cx);
            motion.progress.0.set(Some(sample));
            let progress = if motion.staged_cues { 1. } else { sample.progress(motion.cue) };
            (opacity, progress, sample.replay_degrees())
        });
        let body = if progress < 1. {
            div().opacity(progress).child(self.body).into_any_element()
        } else {
            self.body
        };
        let actions =
            self.actions
                .track_focus(&focus)
                .opacity(opacity)
                .when_some(self.motion.filter(|_| self.replay), |actions, motion| {
                    let state = fade.clone();
                    actions.child(
                        Button::new("replay-block").cursor_pointer()
                            .size(px(22.))
                            .rounded(px(6.))
                            .ghost()
                            .icon(crate::dock::path_icon(16, "M2.8 8a5.2 5.2 0 1 0 1.6-3.8M2.6 2.4v2.9h2.9")
                                .size(px(13.))
                                .transform(gpui::Transformation::rotate(gpui::radians(replay.to_radians()))))
                            .accessibility_label(tr("Replay visual"))
                            .tooltip(tr("Replay"))
                            .on_click(move |_, window, cx| {
                                state.update(cx, |(_, _, entrance, _), cx| {
                                    cx.default_global::<TranscriptMotion>().0.restart(motion.key.clone(), entrance);
                                });
                                window.refresh();
                            }),
                    )
                })
                .children(self.trailing_action);
        let frame = self.frame.on_hover(move |hovered, window, cx| {
            fade.update(cx, |(motion, _, _, _), _| motion.hovered = *hovered);
            window.refresh();
        }).child(canvas(move |bounds, window, _| {
            let shown = block_motion::visible(bounds, window.content_mask().bounds);
            if visible.replace(shown) != shown {
                window.request_animation_frame();
            }
        }, |_, _, _, _| {}).absolute().inset_0().size_full());
        match self.header {
            Some(header) => frame.child(header.child(actions)).child(body),
            None => frame.child(body).child(actions),
        }
    }
}

fn draft_button(ctx: &BlockContext<'_>, text: String) -> Button {
    draft_action(ctx, text).label(tr("Send to chat"))
}

fn draft_action(ctx: &BlockContext<'_>, text: String) -> Button {
    let desktop = ctx.desktop.clone();
    let session = ctx.session_id.to_owned();
    Button::new("send-to-chat").cursor_pointer()
        .icon(gpui_kit_assets::IconName::ExternalLink)
        .small()
        .ghost()
        .on_click(move |_, window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if app.is_selected(&session) && app.can_write() {
                    app.attach_text(text.clone(), window, cx);
                }
            });
        })
}

fn field<'a>(data: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| data.get(*key))
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn string(value: &Value, keys: &[&str]) -> Option<String> {
    field(value, keys).and_then(text)
}

fn fact(value: &Value) -> Option<String> {
    value
        .as_bool()
        .map(|b| if b { tr("Yes") } else { tr("No") }.into())
        .or_else(|| text(value))
}

fn list<'a>(data: &'a Value, keys: &[&str], min: usize, max: usize) -> Option<&'a [Value]> {
    let items = field(data, keys)?.as_array()?;
    (min..=max)
        .contains(&items.len())
        .then_some(items.as_slice())
}

fn optional<'a, T>(
    value: Option<&'a Value>,
    parse: impl FnOnce(&'a Value) -> Option<T>,
) -> Option<Option<T>> {
    match value {
        Some(value) => parse(value).map(Some),
        None => Some(None),
    }
}

fn strict_string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn color(p: Palette, token: &str, fallback: Hsla) -> Hsla {
    p.appearance.color(token).unwrap_or(fallback)
}

fn tone(p: Palette, name: &str) -> (Hsla, Hsla) {
    match name {
        "good" => (
            color(p, "--green", p.accent_text),
            color(p, "--greenT", p.soft),
        ),
        "bad" => (p.red, color(p, "--redT", p.soft)),
        "warning" => (p.amber, p.amber_bg),
        _ => (p.muted, p.soft),
    }
}

fn muted(p: Palette, value: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(value.into())
}

// Muted text the reader can select and copy, as any text in a web block.
fn muted_copy(p: Palette, id: impl Into<ElementId>, value: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(gpui_base::SelectableText::new(id, value))
}

fn tag(p: Palette, value: impl Into<gpui::SharedString>, kind: &str) -> Div {
    let (fg, bg) = tone(p, kind);
    div()
        .rounded_full()
        .px(px(7.))
        .text_size(px(12.))
        .text_color(fg)
        .bg(bg)
        .child(value.into())
}

fn meter(p: Palette, value: f64, tint: Hsla) -> Div {
    div()
        .w_full()
        .h(px(5.))
        .rounded_full()
        .bg(color(p, "--track", p.soft))
        .child(
            div()
                .h_full()
                .w(relative(value.clamp(0., 1.) as f32))
                .rounded_full()
                .bg(tint),
        )
}

fn resolved_permission(
    id: &str,
    tool: SharedString,
    prompt: SharedString,
    status: &'static str,
    fit: bool,
    p: Palette,
    text_scale: TextScale,
) -> AnyElement {
    let status_color = if matches!(status, "Allowed" | "Allowed for this agent") {
        tone(p, "good").0
    } else {
        p.muted
    };
    let bar = if status == "Denied" {
        color(p, "--decor", p.line2)
    } else {
        status_color
    };
    div()
        .id(format!("permission-card-{id}"))
        .role(Role::Group)
        .aria_label(format!("{tool}: {}", tr(status)))
        .flex()
        .items_center()
        .gap(px(6.))
        .when(!fit, |el| el.w_full())
        .max_w(px(1000.))
        .border_l_2()
        .border_color(bar)
        .pl(px(12.))
        .text_size(text_scale.reading_size(crate::theme::TypeRole::Ui))
        .child(
            div()
                .flex_none()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(tool),
        )
        .child(
            div()
                .when(!fit, |el| el.flex_1())
                .min_w_0()
                .truncate()
                .font_family(crate::theme::CODE_FONT)
                .text_color(p.ink)
                .child(prompt),
        )
        .child(
            div()
                .flex_none()
                .when(fit, |el| el.ml(px(8.)))
                .text_color(status_color)
                .child(tr(status)),
        )
        .into_any_element()
}

pub(crate) fn render_permission(
    row: &Row,
    palette: Palette,
    text_scale: TextScale,
    can_answer: bool,
    answer: impl Fn(bool, &mut App) + 'static,
) -> AnyElement {
    let Some(permission) = &row.permission else {
        return div().into_any_element();
    };
    if let Some(status) = permission.outcome {
        return resolved_permission(
            &row.id,
            permission.tool.clone(),
            permission.prompt.clone(),
            status,
            false,
            palette,
            text_scale,
        );
    }
    let title = row.permission_title();
    let answer = Rc::new(answer);
    let status = if !permission.simple {
        Some(tr("Open this request in the web client."))
    } else if !can_answer {
        Some(tr("Waiting for the connection."))
    } else {
        None
    };
    div()
        .id((ElementId::from("permission"), row.id.clone()))
        .role(Role::Group)
        .aria_label(title.clone())
        .flex()
        .flex_col()
        .gap(px(8.))
        .max_w(px(760.))
        .w_full()
        .p(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(palette.amber_line)
        .bg(palette.amber_bg)
        .child(
            div()
                .text_color(palette.amber)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().text_size(px(14.)).child(permission.prompt.clone()))
        .when_some(status, |element, status| {
            element.child(
                div()
                    .text_size(px(13.))
                    .text_color(palette.muted)
                    .child(status),
            )
        })
        .when(status.is_none(), |element| {
            element.child(div().flex().gap(px(8.)).children(
                [(false, "Deny"), (true, "Allow")].map(|(allow, label)| {
                    let answer = Rc::clone(&answer);
                    Button::new(label).cursor_pointer()
                        .label(tr(label))
                        .when(allow, |button| button.primary())
                        .on_click(move |_, _, cx| {
                            answer(allow, cx);
                        })
                }),
            ))
        })
        .into_any_element()
}
