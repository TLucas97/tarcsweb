#![allow(dead_code)]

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
    theme::{Palette, TextScale},
};
use gpui::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    Sizable, WindowExt as _,
    button::{Button, ButtonVariants as _},
};
use serde_json::Value;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

pub(crate) struct BlockContext<'a> {
    pub session_id: &'a str,
    pub palette: Palette,
    pub text_scale: TextScale,
    pub desktop: WeakEntity<Desktop>,
    pub find: Option<InPlaceFind>,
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

type BlockRenderer = fn(&Value, &BlockContext<'_>) -> Option<AnyElement>;

const BLOCK_RENDERERS: &[(&str, BlockRenderer)] = &[
    ("chart", charts::chart),
    ("stats", charts::stats),
    ("compare", structure::compare),
    ("timeline", structure::timeline),
    ("steps", structure::steps),
    ("checklist", structure::checklist),
    ("callout", structure::callout),
    ("kv", structure::kv),
    ("donut", charts::donut),
    ("progress", charts::progress),
    ("heatmap", charts::heatmap),
    ("proscons", structure::proscons),
    ("matrix", structure::matrix),
    ("diagram", diagram::diagram),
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
    data.as_object()?;
    if kind != "topic" && kind != "callout" && data.get("title").is_some_and(|v| !v.is_string()) {
        return None;
    }
    let (_, render) = BLOCK_RENDERERS.iter().find(|(key, _)| *key == kind)?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(data, context))).ok()?
}

fn block_key(kind: &str, data: &Value, ctx: &BlockContext<'_>) -> u64 {
    let mut hash = DefaultHasher::new();
    (kind, ctx.session_id, data).hash(&mut hash);
    hash.finish()
}

fn card(
    data: &Value,
    ctx: &BlockContext<'_>,
    label: &str,
    width: f32,
    body: impl IntoElement,
) -> AnyElement {
    card_with_header(data, ctx, label, width, body, None)
}

fn card_with_header(
    data: &Value,
    ctx: &BlockContext<'_>,
    label: &str,
    width: f32,
    body: impl IntoElement,
    metadata: Option<AnyElement>,
) -> AnyElement {
    let title = string(data, &["title"])
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| label.into());
    let source = serde_json::to_string_pretty(data).unwrap_or_default();
    let send = if let Some(spec) = data.get("legacySpec") {
        let source = serde_json::to_string_pretty(spec).unwrap_or_default();
        draft_button(
            ctx,
            format!("Chart (show_chart spec):\n\n```json\n{source}\n```"),
        )
        .label("Send chart spec")
    } else {
        draft_button(ctx, format!("```ui\n{source}\n```"))
    };
    let kind = data
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let floating = kind == "callout"
        || (kind == "stats" && string(data, &["title"]).is_none_or(|title| title.is_empty()));
    let tall_header = matches!(kind.as_str(), "steps" | "stats");
    let inline_metadata = matches!(kind.as_str(), "chart" | "donut");
    let key = block_key(&kind, data, ctx);
    let session = ctx.session_id.to_owned();
    let desktop = ctx.desktop.clone();
    let palette = ctx.palette;
    let scale = ctx.text_scale;
    let full_data = data.clone();
    let full_title = title.clone();
    let focus = Button::new("focus-block").cursor_pointer()
        .small()
        .ghost()
        .icon(gpui_kit_assets::IconName::Maximize)
        .accessibility_label(format!("Open {title} full screen"))
        .tooltip("Full screen")
        .on_click(move |_, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            let (name, kind, data, session, desktop) = (
                full_title.clone(),
                kind.clone(),
                full_data.clone(),
                session.clone(),
                desktop.clone(),
            );
            window.open_dialog(cx, move |dialog, window, _| {
                let ctx = BlockContext {
                    session_id: &session,
                    palette,
                    text_scale: scale,
                    desktop: desktop.clone(),
                    find: None,
                };
                dialog.title(name.clone()).width(px(1100.)).child(
                    div()
                        .id("visual-reader")
                        .role(Role::Document)
                        .aria_label(name.clone())
                        .overflow_y_scroll()
                        .max_h((window.viewport_size().height - px(180.)).max(px(120.)))
                        .children(render_block(&kind, &data, &ctx)),
                )
            });
        });
    let p = ctx.palette;
    let scale = ctx.text_scale;
    let actions = div()
        .id("visual-actions")
        .flex()
        .items_center()
        .gap(px(2.))
        .flex_shrink_0()
        .child(send)
        .when(floating, |el| {
            el.absolute()
                .top(px(6.))
                .right(px(6.))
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
        .text_size(scale.size(crate::theme::TypeRole::Ui))
        .line_height(px(20. * scale.multiplier()));
    HoverFrame {
        key: ("visual-frame-hover", key).into(),
        frame,
        replay: true,
        trailing_action: Some(focus),
        header: (!floating).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when(tall_header, |header| header.min_h(px(36.)))
                .px(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(p.line)
                .bg(color(p, "--surface2", p.soft))
                .text_size(scale.size(crate::theme::TypeRole::Meta))
                .child(div().min_w_0().when(!inline_metadata, |title| title.flex_1()).child(title))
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
    use crate::theme::TypeRole;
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
        .text_size(scale.size(TypeRole::Ui))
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
        .text_size(scale.size(TypeRole::Meta))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(9.))
                .child(title)
                .justify_between()
                .flex_1()
                .children(metadata),
        );
    HoverFrame {
        key: "tool-frame-hover".into(),
        frame,
        replay: false,
        trailing_action: None,
        header: Some(header),
        actions: div()
            .id("frame-actions")
            .flex()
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
    pub(crate) trailing_action: Option<Button>,
    pub(crate) header: Option<Div>,
    pub(crate) actions: gpui::Stateful<Div>,
    pub(crate) body: AnyElement,
}

impl RenderOnce for HoverFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fade = window.use_keyed_state(self.key, cx, |_, cx| {
            (
                crate::theme::HoverFade::default(),
                cx.focus_handle(),
                None::<std::time::Instant>,
            )
        });
        let focus = fade.read(cx).1.clone();
        let held = focus.contains_focused(window, cx) || window.last_input_was_touch();
        let opacity = fade.update(cx, |(motion, _, _), cx| {
            motion.opacity(held || motion.hovered, window, cx)
        });
        let body = if let Some(at) = fade.read(cx).2.filter(|_| !cx.reduce_motion()) {
            let fraction = at.elapsed().as_secs_f32() / 0.22;
            if fraction < 1. {
                window.request_animation_frame();
                div()
                    .opacity(crate::theme::bezier(crate::theme::OUT, fraction))
                    .child(self.body)
                    .into_any_element()
            } else {
                self.body
            }
        } else {
            self.body
        };
        let actions =
            self.actions
                .track_focus(&focus)
                .opacity(opacity)
                .when(self.replay, |actions| {
                    let state = fade.clone();
                    actions.child(
                        Button::new("replay-block").cursor_pointer()
                            .small()
                            .ghost()
                            .icon(gpui_kit_assets::IconName::RotateCw)
                            .accessibility_label("Replay visual")
                            .tooltip("Replay")
                            .on_click(move |_, window, cx| {
                                state.update(cx, |(_, _, started), _| {
                                    *started = Some(std::time::Instant::now())
                                });
                                window.refresh();
                            }),
                    )
                })
                .children(self.trailing_action);
        let frame = self.frame.on_hover(move |hovered, window, cx| {
            fade.update(cx, |(motion, _, _), _| motion.hovered = *hovered);
            window.refresh();
        });
        match self.header {
            Some(header) => frame.child(header.child(actions)).child(body),
            None => frame.child(body).child(actions),
        }
    }
}

fn draft_button(ctx: &BlockContext<'_>, text: String) -> Button {
    let desktop = ctx.desktop.clone();
    let session = ctx.session_id.to_owned();
    Button::new("send-to-chat").cursor_pointer()
        .label("Send to chat")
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
        .map(|b| if b { "Yes" } else { "No" }.into())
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
    status: &str,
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
        .aria_label(format!("{tool}: {status}"))
        .flex()
        .items_center()
        .gap(px(6.))
        .when(!fit, |el| el.w_full())
        .max_w(px(1000.))
        .border_l_2()
        .border_color(bar)
        .pl(px(12.))
        .text_size(text_scale.size(crate::theme::TypeRole::Ui))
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
                .child(status.to_owned()),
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
    let answer = Rc::new(answer);
    let status = if !permission.simple {
        Some("Open this request in the web client.")
    } else if !can_answer {
        Some("Waiting for the connection.")
    } else {
        None
    };
    div()
        .id((ElementId::from("permission"), row.id.clone()))
        .role(Role::Group)
        .aria_label(row.text.clone())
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
                .child(row.text.clone()),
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
                        .label(label)
                        .when(allow, |button| button.primary())
                        .on_click(move |_, _, cx| {
                            answer(allow, cx);
                        })
                }),
            ))
        })
        .into_any_element()
}
