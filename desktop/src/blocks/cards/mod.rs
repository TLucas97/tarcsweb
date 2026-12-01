mod forms;
mod proto;
mod replay;
mod upload;

use super::*;
use crate::protocol::{
    Align, ChartType, ClientMessage, PlanSpec, ServerEvent, StepStatus, TableSpec,
    ToolDetail,
};
use crate::live_frame;
use crate::theme::{CODE_FONT, TypeRole};
use gpui::relative;
use gpui::{FontWeight, ObjectFit, StyledImage, img};
use std::path::Path;

pub(crate) use forms::{permission_feedback_open, render_permission_card};
pub(crate) use upload::observe_upload_notice;
pub(crate) use replay::{CloseReplay, Info as ReplayInfo, open_viewer as open_replay, remember_info as remember_replay, replay_open, forget_closed as forget_closed_replays};

#[derive(Clone)]
struct Target {
    id: String,
    session: String,
    desktop: WeakEntity<Desktop>,
}

impl Target {
    fn new(id: &str, ctx: &BlockContext<'_>) -> Self {
        Self {
            id: id.into(),
            session: ctx.session_id.into(),
            desktop: ctx.desktop.clone(),
        }
    }

    fn available(&self, cx: &App) -> bool {
        self.desktop.upgrade().is_some_and(|desktop| {
            let app = desktop.read(cx);
            app.is_selected(&self.session)
                && app.can_write()
                && app
                    .relayed_card_target(&self.id)
                    .is_none_or(|(_, _, can_reply)| can_reply)
        })
    }

    fn send(&self, cx: &mut App, message: impl FnOnce(String, String) -> ClientMessage) -> bool {
        self.desktop
            .update(cx, |app, cx| {
                if !app.is_selected(&self.session) || !app.can_write() {
                    return false;
                }
                let (session, id) = match app.relayed_card_target(&self.id) {
                    Some((session, id, true)) => (session.to_owned(), id.to_owned()),
                    Some(_) => return false,
                    None => (self.session.clone(), self.id.clone()),
                };
                let message = message(session, id);
                let accepted = if matches!(message, ClientMessage::PermissionAnswer { .. }) {
                    app.request_inline_permission(&self.id, message, cx)
                } else {
                    app.request(message)
                };
                cx.notify();
                accepted
            })
            .unwrap_or(false)
    }
}

// A focused text field turns Enter and Ctrl/Cmd+Enter into its own Enter action before any key listener runs, so
// a card's keyboard submit (web Round.tsx:114-118) is caught here, ahead of the bindings, for the card holding focus.
struct KeyZone {
    focus: gpui::FocusHandle,
    accepts: fn(&gpui::Keystroke) -> bool,
    run: std::rc::Rc<dyn Fn(&mut Window, &mut App)>,
}

thread_local! {
    static KEY_ZONES: std::cell::RefCell<Vec<(String, KeyZone)>> = const { std::cell::RefCell::new(Vec::new()) };
    static KEY_HOOK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The focus handle a card's form tracks, kept per key so focus survives re-renders.
fn zone_focus(key: &str, cx: &App) -> gpui::FocusHandle {
    KEY_ZONES.with_borrow(|zones| zones.iter().find(|(k, _)| k == key).map(|(_, zone)| zone.focus.clone()))
        .unwrap_or_else(|| cx.focus_handle())
}

// Registers (or refreshes) what the card does on a matching Enter while focus is inside `focus`.
fn key_zone(key: String, focus: &gpui::FocusHandle, accepts: fn(&gpui::Keystroke) -> bool, run: impl Fn(&mut Window, &mut App) + 'static) {
    KEY_ZONES.with_borrow_mut(|zones| {
        zones.retain(|(k, _)| k != &key);
        zones.push((key, KeyZone { focus: focus.clone(), accepts, run: std::rc::Rc::new(run) }));
        if zones.len() > 32 {
            zones.remove(0);
        }
    });
}

fn hook_key_zones(cx: &mut App) {
    if KEY_HOOK.replace(true) {
        return;
    }
    cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key != "enter" {
            return;
        }
        let run = KEY_ZONES.with_borrow(|zones| {
            zones
                .iter()
                .rev()
                .find(|(_, zone)| (zone.accepts)(&event.keystroke) && zone.focus.contains_focused(window, cx))
                .map(|(_, zone)| zone.run.clone())
        });
        if let Some(run) = run {
            cx.stop_propagation();
            run(window, cx);
        }
    })
    .detach();
}

fn ctrl_enter(key: &gpui::Keystroke) -> bool {
    (key.modifiers.control || key.modifiers.platform) && !key.modifiers.shift && !key.modifiers.alt
}

pub(crate) fn render_tool_card(
    id: &str,
    detail: &ToolDetail,
    result: Option<&ServerEvent>,
    partial: bool,
    ctx: &BlockContext<'_>,
) -> Option<AnyElement> {
    let target = Target::new(id, ctx);
    let result = result.filter(|event| matches!(event, ServerEvent::ToolResult { .. }));
    let error = match result {
        Some(ServerEvent::ToolResult { error, .. }) => error.as_deref(),
        _ => None,
    };
    let p = ctx.palette;
    let result = match detail {
        ToolDetail::Round { round } => forms::round(round, result, partial, target, ctx),
        ToolDetail::Checklist { checklist } => {
            forms::checklist(checklist, result, partial, target, ctx)
        }
        ToolDetail::Upload { prompt, accept } => {
            upload::upload(prompt, accept, result, partial, target, ctx)
        }
        ToolDetail::Table { table } => match error {
            Some(error) => frame(
                p,
                ctx.text_scale,
                title(&table.title, "Table"),
                680.,
                message(p, error, true),
                None,
            ),
            None => render_table_card(table, ctx),
        },
        ToolDetail::Plan { .. } => div().into_any_element(),
        ToolDetail::Picture { path, caption } => {
            let label = title(
                caption,
                Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Image"),
            );
            let pictured = match result {
                Some(ServerEvent::ToolResult {
                    images: Some(images),
                    ..
                }) => images.first(),
                _ => None,
            };
            let body = match (error, pictured) {
                (Some(error), _) => message(p, error, true).into_any_element(),
                (_, Some(image)) => div()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(18.))
                    .child(crate::conversation::tool_image_thumbnail(
                        &image.path,
                        label.clone().into(),
                        ctx.desktop.clone(),
                        p,
                    ))
                    .child(
                        muted(p, image.path.clone())
                            .font_family(CODE_FONT)
                            .text_size(ctx.text_scale.size(TypeRole::Caption))
                            .line_height(px(18. * ctx.text_scale.multiplier()))
                            .max_w_full()
                            .truncate(),
                    )
                    .into_any_element(),
                _ => message(p, "Loading the image…", false).into_any_element(),
            };
            div()
                .w(px(660.))
                .max_w_full()
                .overflow_hidden()
                .rounded(px(10.))
                .border_1()
                .border_color(p.line)
                .bg(p.surface)
                .text_color(p.ink)
                .text_size(ctx.text_scale.size(TypeRole::Meta))
                .line_height(px(18. * ctx.text_scale.multiplier()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(7.))
                        .border_b_1()
                        .border_color(p.line)
                        .bg(color(p, "--surface2", p.soft))
                        .child(
                            div()
                                .flex_none()
                                .px(px(6.))
                                .rounded(px(5.))
                                .bg(p.soft)
                                .text_color(p.muted)
                                .font_family(CODE_FONT)
                                .text_size(ctx.text_scale.size(TypeRole::Caption))
                                .child("show_image"),
                        )
                        .child(div().min_w_0().truncate().child(label)),
                )
                .child(body)
                .into_any_element()
        }
        ToolDetail::Image { prompt, .. } => {
            let label = title(prompt, "Image");
            let elapsed = match result {
                Some(ServerEvent::ToolResult { ms: Some(ms), .. }) => {
                    let seconds = (*ms / 1000.) as u64;
                    Some(format!("{}:{:02}", seconds / 60, seconds % 60))
                }
                _ => None,
            };
            let body = match (error, result) {
                (Some(error), _) => message(p, error, true).into_any_element(),
                (
                    _,
                    Some(ServerEvent::ToolResult {
                        images: Some(images),
                        ..
                    }),
                ) if !images.is_empty() => div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .p(px(10.))
                    .children(images.iter().enumerate().map(|(index, image)| {
                        let path = image.path.clone();
                        let name = Path::new(&path).file_name().and_then(|name| name.to_str())
                            .unwrap_or("Image").to_owned();
                        div()
                            .id(("generated-image", index))
                            .w(px(if images.len() > 1 { 188. } else { 620. }))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(crate::conversation::tool_image_thumbnail(
                                &path, name.into(), ctx.desktop.clone(), p,
                            ))
                            .child(muted(p, path.clone())
                                .id("saved-image-path")
                                .truncate()
                                .font_family(CODE_FONT)
                                .text_size(ctx.text_scale.size(TypeRole::Caption))
                                .tooltip(move |window, cx| {
                                    gpui_component::tooltip::Tooltip::new(path.clone()).build(window, cx)
                                }))
                    }))
                    .into_any_element(),
                (_, Some(_)) => message(p, "No image came back.", false).into_any_element(),
                _ => message(p, "Generating the image…", false).into_any_element(),
            };
            div()
                .w(px(660.))
                .max_w_full()
                .rounded(px(10.))
                .border_1()
                .border_color(p.line)
                .overflow_hidden()
                .bg(p.surface)
                .text_color(p.ink)
                .text_size(ctx.text_scale.size(TypeRole::Meta))
                .child(div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(7.))
                    .border_b_1()
                    .border_color(p.line)
                    .bg(color(p, "--surface2", p.soft))
                    .child(tag(p, "generate_image", "neutral").flex_none().font_family(CODE_FONT))
                    .child(div().id("image-prompt").flex_1().min_w_0().truncate()
                        .child(label.clone())
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx)
                        }))
                    .children(elapsed.map(|time| muted(p, time).flex_none()))
                    .when(!partial && result.is_none(), |header| {
                        header.child(Button::new("stop-image").small().ghost().label("Stop")
                            .on_click(move |_, _, cx| {
                                target.send(cx, |session_id, id| ClientMessage::ImageStop { session_id, id });
                            }))
                    }))
                .child(body)
                .into_any_element()
        }
        ToolDetail::Visual {
            html,
            title: name,
            width,
            height,
            interactive,
            wrote,
            ..
        } => {
            let label = title(name, "Visual");
            let png = match result {
                Some(ServerEvent::ToolResult { png, .. }) => png.as_deref(),
                _ => None,
            };
            let still = png.and_then(crate::conversation::local_image_path);
            // Web Rich.tsx Visual: the .vbox is the canvas at width x height, scaled down to the column.
            let ready = !partial && error.is_none() && !html.is_empty();
            let spec = live_frame::PageSpec {
                key: id.to_owned().into(),
                html: html.as_str().into(),
                title: name.clone(),
                width: (*width as f32).max(1.),
                height: (*height as f32).max(1.),
                interactive: *interactive,
                theme: themed(result).then_some(p.appearance),
                still: still.clone(),
                bridge: false,
                composed: false,
                origin: None,
            };
            let body = if ready {
                live_frame::card_surface(spec.clone(), ctx.desktop.clone()).into_any_element()
            } else {
                preview_body(p, png, &label, spec.height, error, partial)
            };
            // Same order as the web header: replay, send image, full screen.
            let mut actions = Vec::new();
            if ready {
                let key = id.to_owned();
                actions.push(
                    Button::new("replay-live")
                        .small()
                        .ghost()
                        .icon(gpui_kit_assets::IconName::RotateCw)
                        .tooltip("Replay animation")
                        .accessibility_label("Replay animation")
                        .on_click(move |_, _, cx| live_frame::replay(&key, cx)),
                );
                if let Some(image) = still {
                    let attach = target.clone();
                    actions.push(
                        Button::new("attach-preview")
                            .small()
                            .ghost()
                            .label("Send image")
                            .on_click(move |_, window, cx| {
                                let _ = attach.desktop.update(cx, |app, cx| {
                                    if app.is_selected(&attach.session) {
                                        app.attach_conversation_image(image.clone(), window, cx);
                                    }
                                });
                            }),
                    );
                }
                let desktop = target.desktop.clone();
                actions.push(
                    Button::new("focus-preview")
                        .small()
                        .ghost()
                        .icon(gpui_kit_assets::IconName::Maximize)
                        .tooltip("Full screen")
                        .accessibility_label(format!("Open {label} full screen"))
                        .on_click(move |_, window, cx| {
                            let mut spec = spec.clone();
                            spec.origin = live_frame::origin(&desktop, cx);
                            live_frame::open_full(spec, window, cx)
                        }),
                );
            }
            let header = if let Some(kb) = wrote.filter(|_| partial) {
                format!("render_ui · {label} · {kb} KB")
            } else {
                format!("render_ui · {label}")
            };
            // The measured page can be wider than the declared canvas; the card follows it.
            let page_width = live_frame::known_size(id).map_or(*width as f32, |(w, _)| w);
            let frame_width = if ready { page_width + 2. } else { (*width as f32 + 2.).clamp(260., 762.) };
            frame(p, ctx.text_scale, header, frame_width.max(260.), body, actions)
        }
        ToolDetail::Prototype {
            html,
            title: name,
            question,
            variants,
            width,
            height,
            placeholders,
            styled,
            ..
        } => {
            let label = title(name, "Prototype");
            let png = match result {
                Some(ServerEvent::ToolResult { png, .. }) => png.as_deref(),
                _ => None,
            };
            let variants = variants.as_ref().filter(|v| !v.is_empty());
            let pages: Vec<(String, String)> = match variants {
                Some(variants) => variants.iter().map(|v| (v.label.clone(), v.html.clone())).collect(),
                None => vec![(String::new(), html.clone())],
            };
            // Web Prototype.tsx:426-436: while the input streams, a short card names the step.
            if partial || pages.iter().any(|(_, html)| html.is_empty()) {
                return Some(frame(
                    p,
                    ctx.text_scale,
                    format!("prototype · {label}"),
                    (*width as f32 + 2.).max(440.),
                    preview_body(p, None, &label, *height as f32, error, true),
                    None,
                ));
            }
            let (answered, failed) = match result {
                Some(ServerEvent::ToolResult { proto, error, .. }) => (Some(proto.clone().flatten()), error.clone()),
                _ => (None, None),
            };
            // A page on the project's own stylesheets keeps its look; only an unstyled one follows the theme.
            let themed = styled.is_none() && themed(result);
            proto::ProtoCardElement(proto::ProtoArgs {
                id: id.to_owned(),
                title: label,
                question: question.clone(),
                many: variants.is_some(),
                pages,
                width: (*width as f32).max(1.),
                height: (*height as f32).max(1.),
                placeholders: placeholders.clone().filter(|text| !text.is_empty()),
                theme: themed.then_some(p.appearance),
                still: png.and_then(crate::conversation::local_image_path),
                answered,
                error: failed,
                target,
                p,
                origin: None,
            })
            .into_any_element()
        }
        ToolDetail::Replay { title: name, page } => {
            replay::render_replay_card(id, name, *page, partial, result, ctx)
        }
        ToolDetail::VisualMode { mode } => forms::visual_mode(mode, result, partial, target, ctx),
        ToolDetail::Chart { chart } => {
            if let Some(error) = error {
                return Some(frame(
                    p,
                    ctx.text_scale,
                    title(&chart.title, "Chart"),
                    620.,
                    message(p, error, true),
                    None,
                ));
            }
            if partial || chart.series.iter().all(|series| series.values.is_empty()) {
                return Some(frame(
                    p,
                    ctx.text_scale,
                    title(&chart.title, "Chart"),
                    620.,
                    message(p, "Drawing the chart…", false),
                    None,
                ));
            }
            let kind = match chart.r#type {
                ChartType::Bar => "bar",
                ChartType::Line => "line",
                ChartType::Area => "area",
                ChartType::Stat => "stat",
                _ => return None,
            };
            return crate::blocks::render_block(
                "chart",
                &serde_json::json!({
                    "type": "chart", "kind": kind, "title": chart.title, "unit": chart.unit,
                    "labels": chart.labels, "series": chart.series, "legacySpec": chart,
                }),
                ctx,
            );
        }
        ToolDetail::Choice { choice } => {
            let selected = match result {
                Some(ServerEvent::ToolResult {
                    choice: Some(Some(i)),
                    ..
                }) => choice
                    .options
                    .get(*i as usize)
                    .map(|option| option.label.clone()),
                Some(ServerEvent::ToolResult { answer, .. }) => answer.clone(),
                _ => None,
            };
            frame(
                p,
                ctx.text_scale,
                choice.question.clone(),
                620.,
                message(
                    p,
                    selected.as_deref().unwrap_or("No answer was given."),
                    false,
                ),
                None,
            )
        }
        _ => return None,
    };
    Some(
        div()
            .id(format!("tool-card-{id}"))
            .child(result)
            .into_any_element(),
    )
}

pub(crate) fn render_plan_card(plan: &PlanSpec, ctx: &BlockContext<'_>) -> AnyElement {
    let p = ctx.palette;
    let done = plan
        .steps
        .iter()
        .filter(|step| step.status == StepStatus::Done)
        .count();
    let body = div()
        .id("plan-steps")
        .role(Role::List)
        .p(px(12.))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .gap(px(4.))
                .child(div().text_color(p.ink).child(done.to_string()))
                .child(muted(p, format!("of {} done", plan.steps.len()))),
        )
        .children(plan.steps.iter().enumerate().map(|(i, step)| {
            let (mark, state, kind) = match step.status {
                StepStatus::Done => ("✓", "Done", "good"),
                StepStatus::Doing => ("●", "In progress", "warning"),
                _ => ("○", "Pending", "neutral"),
            };
            div()
                .id(i)
                .role(Role::ListItem)
                .aria_label(format!("{state}: {}", step.text))
                .flex()
                .items_start()
                .min_h(px(33.))
                .py(px(6.))
                .gap(px(8.))
                .child(tag(p, mark, kind))
                .child(step.text.clone())
        }));
    frame(
        p,
        ctx.text_scale,
        title(&plan.title, "Plan"),
        458.,
        body,
        None,
    )
}

pub(crate) fn render_show_plan(detail: &ToolDetail, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let ToolDetail::Plan { plan } = detail else {
        return None;
    };
    Some(render_plan_card(plan, ctx))
}

pub(crate) fn render_table_card(table: &TableSpec, ctx: &BlockContext<'_>) -> AnyElement {
    TableCard {
        table: table.clone(),
        palette: ctx.palette,
        text_scale: ctx.text_scale,
        session: ctx.session_id.to_owned(),
        desktop: ctx.desktop.clone(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct TableCard {
    table: TableSpec,
    palette: Palette,
    text_scale: TextScale,
    session: String,
    desktop: WeakEntity<Desktop>,
}

impl RenderOnce for TableCard {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let ctx = BlockContext {
            session_id: &self.session,
            palette: self.palette,
            text_scale: self.text_scale,
            desktop: self.desktop,
            find: None,
        };
        layout_table(&self.table, &ctx, window)
    }
}

fn table_status(value: &str) -> Option<&'static str> {
    match value.to_ascii_lowercase().as_str() {
        "passed" | "pass" | "ok" | "success" => Some("good"),
        "failed" | "fail" | "error" => Some("bad"),
        "skipped" | "skip" | "pending" => Some("neutral"),
        _ => None,
    }
}

fn layout_table(table: &TableSpec, ctx: &BlockContext<'_>, window: &mut Window) -> AnyElement {
    let p = ctx.palette;
    let name = title(&table.title, "Table");
    let cell_padding = if window.viewport_size().width < px(1130.) { 10. } else { 14. };
    let widths = table
        .columns
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let cells = std::iter::once((name, TypeRole::Caption, 0.)).chain(
                table.rows.iter().filter_map(|row| row.get(index)).map(|cell| {
                    (cell, TypeRole::Ui, if table_status(cell).is_some() { 12. } else { 0. })
                }),
            );
            let (mut minimum, mut natural) = (0_f32, 0_f32);
            for (cell, role, pill_padding) in cells {
                let size = ctx.text_scale.size(role);
                for line in cell.lines() {
                    let line_width = text_width(window, line, size) + pill_padding;
                    natural = natural.max(line_width);
                    if pill_padding > 0. {
                        minimum = minimum.max(line_width);
                    } else {
                        for word in line.split_whitespace() {
                            minimum = minimum.max(text_width(window, word, size));
                        }
                    }
                }
            }
            let gutters = cell_padding * 2. + 1.;
            (minimum.ceil() + gutters, natural.ceil() + gutters)
        })
        .collect::<Vec<_>>();
    let minimum_width = widths.iter().map(|(minimum, _)| minimum).sum::<f32>();
    let width = widths.iter().map(|(_, natural)| natural).sum::<f32>().clamp(520., 1080.);
    let alignment = table
        .columns
        .iter()
        .enumerate()
        .map(|(i, _)| {
            table.align.get(i).cloned().unwrap_or_else(|| {
                let mut cells = table
                    .rows
                    .iter()
                    .filter_map(|row| row.get(i))
                    .map(|cell| cell.trim())
                    .filter(|cell| !matches!(*cell, "" | "-" | "—"))
                    .peekable();
                if cells.peek().is_some() && cells.all(table_number) {
                    Align::Right
                } else {
                    Align::Left
                }
            })
        })
        .collect::<Vec<_>>();
    let cell = |index: usize, value: &str, align: &Align, header: bool| {
        let status = (!header).then(|| table_status(value)).flatten();
        let (minimum, natural) = widths[index];
        div()
            .id(("table-cell", index))
            .role(if header {
                Role::ColumnHeader
            } else {
                Role::Cell
            })
            .aria_label(value.to_owned())
            .min_w(px(minimum))
            .w(px(natural))
            .flex_grow(1.)
            .flex_shrink((natural - minimum) / natural)
            .flex()
            .flex_col()
            .justify_center()
            .px(px(cell_padding))
            .pt(px(if header { 8. } else { 7. }))
            .pb(px(if header { 4. } else { 7. }))
            .line_height(px(19.5 * ctx.text_scale.multiplier()))
            .when(header, |el| {
                el.font_weight(FontWeight::NORMAL)
                    .text_size(ctx.text_scale.size(TypeRole::Caption))
                    .text_color(color(p, "--faint", p.muted))
            })
            .map(|el| match align {
                Align::Right => el.text_right(),
                Align::Center => el.text_center(),
                _ => el,
            })
            .child(div().child(value.to_owned()).when_some(status, |el, status| {
                let (fg, bg) = tone(p, status);
                el.flex_none()
                    .map(|el| match align {
                        Align::Right => el.self_end(),
                        Align::Center => el.self_center(),
                        _ => el.self_start(),
                    })
                    .rounded_full()
                    .bg(bg)
                    .px(px(6.))
                    .text_color(fg)
            }))
    };
    let row = |index: usize, values: &[String], header| {
        div()
            .id(("table-row", index))
            .role(Role::Row)
            .flex()
            .w_full()
            .border_b_1()
            .border_color(p.soft)
            .children(table.columns.iter().enumerate().map(|(i, _)| {
                cell(
                    i,
                    values.get(i).map(String::as_str).unwrap_or(""),
                    &alignment[i],
                    header,
                )
            }))
    };
    let body = div()
        .id("table-scroll")
        .w_full()
        .overflow_x_scroll()
        .when(table.columns.is_empty(), |el| {
            el.child(muted(p, "Building the table…").p(px(12.)))
        })
        .child(
            div()
                .id("table")
                .role(Role::Table)
                .aria_label(name.clone())
                .w_full()
                .min_w(px(minimum_width))
                .child(row(0, &table.columns, true))
                .children(
                    table
                        .rows
                        .iter()
                        .enumerate()
                        .map(|(index, values)| row(index + 1, values, false)),
                ),
        );
    let markdown_row = |cells: &[String]| {
        format!(
            "| {} |",
            cells
                .iter()
                .map(|s| s.replace('|', "\\|").replace('\n', " "))
                .collect::<Vec<_>>()
                .join(" | ")
        )
    };
    let hyphens = table
        .columns
        .iter()
        .enumerate()
        .map(|(i, _)| {
            match alignment[i] {
                Align::Right => "---:",
                Align::Center => ":---:",
                _ => "---",
            }
            .to_owned()
        })
        .collect::<Vec<_>>();
    let mut markdown = vec![markdown_row(&table.columns), markdown_row(&hyphens)];
    markdown.extend(table.rows.iter().map(|r| markdown_row(r)));
    if !table.note.is_empty() {
        markdown.push(format!("\n{}", table.note));
    }
    let actions = (!table.columns.is_empty()).then(|| {
        let source = markdown.join("\n");
        let scale = ctx.text_scale.multiplier();
        let send = draft_button(ctx, source.clone());
        let source: SharedString = source.into();
        [
            send,
            Button::new("focus-table")
                .small()
                .ghost()
                .icon(gpui_kit_assets::IconName::Maximize)
                .accessibility_label("Open table full screen")
                .tooltip("Full screen")
                .on_click(move |_, window, cx| {
                    crate::conversation::open_reader("Table", source.clone(), p, scale, window, cx)
                }),
        ]
    });
    frame_with_header(
        p,
        ctx.text_scale,
        name,
        width + 2.,
        body,
        actions.into_iter().flatten(),
        (!table.note.is_empty()).then(|| muted(p, table.note.clone()).into_any_element()),
    )
}

fn table_number(text: &str) -> bool {
    let number = text
        .trim_start_matches(['-', '+', '−'])
        .trim_start_matches(['$', '€', '£']);
    let value = number
        .trim_end_matches(|ch: char| ch.is_ascii_alphabetic() || matches!(ch, '%' | 'µ'))
        .trim_end();
    value.bytes().any(|byte| byte.is_ascii_digit())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b','))
}

// Web frameDoc.ts followsTheme: a page still running, or one made with theme tokens, follows the app.
fn themed(result: Option<&ServerEvent>) -> bool {
    match result {
        Some(ServerEvent::ToolResult { theme, .. }) => {
            matches!(theme, Some(crate::protocol::ServerEventToolResultTheme::Auto))
        }
        _ => true,
    }
}

fn title(value: &str, fallback: &str) -> String {
    if value.is_empty() {
        fallback.into()
    } else {
        value.into()
    }
}

fn message(p: Palette, value: &str, error: bool) -> Div {
    muted(p, value.to_owned())
        .p(px(12.))
        .when(error, |el| el.text_color(p.red))
}

fn preview(path: &str, label: &str, height: f32) -> impl IntoElement {
    div()
        .id(format!("preview-{label}"))
        .role(Role::Image)
        .aria_label(label.to_owned())
        .w_full()
        .max_h(px(height))
        .overflow_hidden()
        .when_some(crate::conversation::local_image_path(path), |el, path| {
            el.h(px(height))
                .child(img(path).object_fit(ObjectFit::Contain).size_full())
        })
}

fn preview_body(
    p: Palette,
    path: Option<&str>,
    name: &str,
    height: f32,
    error: Option<&str>,
    partial: bool,
) -> AnyElement {
    match (error, path) {
        (Some(error), _) => message(p, error, true).into_any_element(),
        (_, Some(path)) => preview(path, name, height).into_any_element(),
        _ if partial => message(p, "Writing the page…", false).into_any_element(),
        _ => message(p, "No saved preview", false).into_any_element(),
    }
}
