use crate::i18n::{tr, trf};
mod forms;
mod pdf;
mod picture_gallery;
mod practice;
mod proto;
mod replay;
mod upload;
mod video;

impl Desktop {
    pub(crate) fn recording_player(
        &self,
        key: SharedString,
        recording: &crate::protocol::BrowserVideo,
        src: String,
        poster: Option<crate::conversation::images::ConversationImage>,
        desktop: WeakEntity<Desktop>,
    ) -> impl IntoElement + use<> {
        let width = recording.w.max(1.).min(560.) as f32;
        let height = width * (recording.h.max(1.) / recording.w.max(1.)) as f32;
        video::VideoCard {
            key,
            src,
            title: recording.path.clone().into(),
            poster,
            dimensions: (width, height),
            duration: recording.ms.max(0.) / 1000.,
            desktop,
            palette: self.palette,
            in_gallery: false,
            header: false,
        }
    }
}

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

fn captions_path(image: &crate::protocol::GenImage) -> Option<std::path::PathBuf> {
    image.local_path.as_deref().map(Path::new).filter(|path| path.is_absolute()).map(Path::to_path_buf)
}

fn captions_menu(path: std::path::PathBuf, palette: Palette) -> AnyElement {
    use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
    use gpui_kit_assets::IconName;

    Button::new("media-actions")
        .small()
        .ghost()
        .flex_none()
        .cursor_pointer()
        .icon(IconName::Ellipsis)
        .tooltip(tr("More actions"))
        .accessibility_label(tr("More actions"))
        .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, _, _| {
            let path = path.clone();
            menu.item(PopupMenuItem::new(tr("Draft captions")).on_click(move |_, window, cx| {
                let path = path.clone();
                window.defer(cx, move |window, cx| {
                    crate::media::captions::draft_captions(path, palette, window, cx);
                });
            }))
        })
        .into_any_element()
}

pub(crate) use forms::{permission_feedback_open, render_pair_question, render_peer_permission, render_permission_card};
pub(crate) use upload::observe_upload_notice;
pub(crate) use replay::{CloseReplay, Info as ReplayInfo, open_viewer as open_replay, remember_info as remember_replay, replay_open, forget_closed as forget_closed_replays};

#[derive(Clone)]
struct Target {
    id: String,
    session: String,
    desktop: WeakEntity<Desktop>,
    peer: bool,
}

impl Target {
    fn new(id: &str, ctx: &BlockContext<'_>) -> Self {
        Self {
            id: id.into(),
            session: ctx.session_id.into(),
            desktop: ctx.desktop.clone(),
            peer: false,
        }
    }

    fn available(&self, cx: &App) -> bool {
        self.desktop.upgrade().is_some_and(|desktop| {
            let app = desktop.read(cx);
            if self.peer {
                return app.can_write()
                    && (app.has_paired_permission(&self.session, &self.id)
                        || app.has_paired_question(&self.session, &self.id));
            }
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
                if self.peer {
                    let permission = app.has_paired_permission(&self.session, &self.id);
                    let question = app.has_paired_question(&self.session, &self.id);
                    if !app.can_write() || !(permission || question) {
                        return false;
                    }
                    let message = message(self.session.clone(), self.id.clone());
                    return if matches!(message, ClientMessage::PermissionAnswer { .. }) {
                        app.send_permission_answer(message, cx)
                    } else {
                        question && app.request(message)
                    };
                }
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

pub(crate) fn bind_card_ctrl_enter(
    key: String,
    focus: &gpui::FocusHandle,
    cx: &mut App,
    submit: impl Fn(&mut Window, &mut App) + 'static,
) {
    hook_key_zones(cx);
    key_zone(key, focus, ctrl_enter, submit);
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
        ToolDetail::Practice { block_id, topic, concepts } => practice::PracticeRow {
            session: ctx.session_id.into(),
            block: block_id.clone(),
            topic: topic.clone(),
            concepts: concepts.clone(),
            result_rows: match result {
                Some(ServerEvent::ToolResult { practice: Some(closing), .. }) => {
                    closing.rows.iter().map(|row| (row.title.clone(), row.mark.clone())).collect()
                }
                Some(ServerEvent::ToolResult { answer: Some(answer), .. }) => practice::concept_rows(answer),
                _ => Vec::new(),
            },
            error: error.map(str::to_owned),
            palette: p,
            scale: ctx.text_scale,
            desktop: ctx.desktop.clone(),
        }
        .into_any_element(),
        ToolDetail::PracticeOffer { topic, title, questions, .. } => practice::PracticeOffer {
            session: ctx.session_id.into(),
            topic: topic.clone(),
            title: title.clone(),
            questions: questions.max(1.) as usize,
            palette: p,
            scale: ctx.text_scale,
            desktop: ctx.desktop.clone(),
        }
        .into_any_element(),
        ToolDetail::Checklist { checklist } => {
            forms::checklist(checklist, result, partial, target, ctx)
        }
        ToolDetail::Upload { prompt, accept } => {
            upload::upload(prompt, accept, result, partial, target, ctx)
        }
        ToolDetail::ContentJob { job } => crate::content::job_card(id, job, result, ctx),
        ToolDetail::Review { review } => {
            let send = target.clone();
            let ready = target.clone();
            crate::content::review_card(id, review, result, partial,
                std::rc::Rc::new(move |cx: &mut App, answer| send.send(cx, move |session_id, id| ClientMessage::ReviewAnswer { session_id, id, answer })),
                std::rc::Rc::new(move |cx: &App| ready.available(cx)), ctx)
        }
        ToolDetail::Table { table } => match error {
            Some(error) => frame(
                p,
                ctx.text_scale,
                title(&table.title, tr("Table")),
                680.,
                message(p, error, true),
                None,
            ),
            None => render_table_card(table, ctx),
        },
        ToolDetail::Plan { .. } => div().into_any_element(),
        ToolDetail::Picture { path, caption, .. } => {
            let label = title(
                caption,
                Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Image"),
            );
            let images = match result {
                Some(ServerEvent::ToolResult {
                    images: Some(images),
                    ..
                }) => images.as_slice(),
                _ => &[],
            };
            if error.is_none() && images.len() > 1 {
                return Some(picture_gallery::PictureGallery::new(label, images, target, ctx)
                    .into_any_element());
            }
            let mut actions: Vec<AnyElement> = Vec::new();
            if let (None, Some(image)) = (error, images.first()) {
                match image.kind {
                    Some(crate::protocol::ShownMediaKind::Pdf) => {
                        actions.extend(pdf::outside_button(image).map(IntoElement::into_any_element));
                        actions.push(pdf::full_button(image, label.clone().into(), target.clone(), p).into_any_element());
                    }
                    Some(crate::protocol::ShownMediaKind::Video) => {
                        actions.extend(video::outside_button(image, &target).map(IntoElement::into_any_element));
                        actions.push(video::full_button(&target).into_any_element());
                    }
                    Some(crate::protocol::ShownMediaKind::Audio) => {}
                    None | Some(crate::protocol::ShownMediaKind::Unknown(_)) => {
                        if let Some(path) = crate::conversation::local_image_path(&image.src)
                            .or_else(|| crate::conversation::local_image_path(&image.path))
                        {
                            actions.push(crate::conversation::images::ConversationImage::Local(path)
                                .copy_button(ctx.desktop.clone()).into_any_element());
                        }
                    }
                }
            }
            let actions = actions.into_iter();
            let actions = actions.chain(images.first()
                .filter(|image| error.is_none() && matches!(image.kind,
                    Some(crate::protocol::ShownMediaKind::Video | crate::protocol::ShownMediaKind::Audio)))
                .and_then(captions_path)
                .map(|path| captions_menu(path, p)));
            let body = match (error, images.first()) {
                (Some(error), _) => message(p, error, true).into_any_element(),
                (_, Some(image)) if image.kind == Some(crate::protocol::ShownMediaKind::Pdf) => {
                    pdf::PdfCard::new(image, 0, target.clone(), p, false).into_any_element()
                }
                (_, Some(image)) if image.kind == Some(crate::protocol::ShownMediaKind::Video) => {
                    video::VideoCard::picture(image, 0, label.clone().into(), target.clone(), p, false).into_any_element()
                }
                (_, Some(image)) if image.kind == Some(crate::protocol::ShownMediaKind::Audio) => {
                    crate::media::audio::card(
                        image,
                        (ElementId::from("shown-audio"), SharedString::from(target.id.clone())),
                        ctx.desktop.clone(),
                        p,
                    ).into_any_element()
                }
                (_, Some(image)) => div()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(18.))
                    .child(if let Some(path) = crate::conversation::local_image_path(&image.src)
                        .or_else(|| crate::conversation::local_image_path(&image.path))
                    {
                        crate::conversation::images::ConversationImage::Local(path).tool_thumbnail(
                            "shown-image".into(), label.clone().into(), ctx.desktop.clone(),
                        ).into_any_element()
                    } else {
                        crate::conversation::tool_image_thumbnail(
                            &image.path, label.clone().into(), ctx.desktop.clone(), p,
                        ).into_any_element()
                    })
                    .child(
                        muted(p, image.path.clone())
                            .font_family(CODE_FONT)
                            .text_size(ctx.text_scale.reading_size(TypeRole::Caption))
                            .line_height(px(18. * ctx.text_scale.multiplier()))
                            .max_w_full()
                            .truncate(),
                    )
                    .into_any_element(),
                _ => message(p, tr("Loading the image…"), false).into_any_element(),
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
                .text_size(ctx.text_scale.reading_size(TypeRole::Meta))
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
                                .text_size(ctx.text_scale.reading_size(TypeRole::Caption))
                                .child("show_image"),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .children(actions),
                )
                .child(body)
                .into_any_element()
        }
        ToolDetail::Image { prompt, count } => ImageJob {
            prompt: title(prompt, tr("Image")),
            count: (*count as usize).clamp(1, 4),
            result: result.and_then(|event| match event {
                ServerEvent::ToolResult { error, ms, images, .. } => {
                    Some(ImageResult { error: error.clone(), ms: *ms, images: images.clone().unwrap_or_default() })
                }
                _ => None,
            }),
            partial,
            target,
            palette: p,
            text_scale: ctx.text_scale,
        }.into_any_element(),
        ToolDetail::Visual {
            html,
            title: name,
            width,
            height,
            interactive,
            wrote,
            fit,
            ..
        } => {
            let label = title(name, tr("Visual"));
            let fit = if matches!(fit, Some(crate::protocol::ToolDetailVisualFit::Content)) {
                live_frame::Fit::Content
            } else {
                live_frame::Fit::Scale
            };
            let png = match result {
                Some(ServerEvent::ToolResult { png, .. }) => png.as_deref(),
                _ => None,
            };
            let still = png.and_then(crate::conversation::local_image_path);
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
                live_frame::card_surface(spec.clone(), ctx.desktop.clone()).fit(fit).into_any_element()
            } else {
                preview_body(p, png, &label, spec.height, error, partial)
            };
            let mut actions = Vec::new();
            if ready {
                let key = id.to_owned();
                actions.push(
                    Button::new("replay-live")
                        .size(px(22.))
                        .ghost()
                        .icon(gpui_kit_assets::IconName::RotateCw)
                        .tooltip(tr("Replay animation"))
                        .accessibility_label(tr("Replay animation"))
                        .on_click(move |_, _, cx| live_frame::replay(&key, cx)),
                );
                if let Some(image) = &still {
                    let image = image.clone();
                    let attach = target.clone();
                    actions.push(
                        Button::new("attach-preview")
                            .size(px(22.))
                            .ghost()
                            .icon(gpui_kit_assets::IconName::ExternalLink)
                            .accessibility_label(tr("Send image"))
                            .tooltip(tr("Send image"))
                            .on_click(move |_, window, cx| {
                                let _ = attach.desktop.update(cx, |app, cx| {
                                    if app.is_selected(&attach.session) {
                                        app.attach_conversation_image(image.clone(), window, cx);
                                    }
                                });
                            }),
                    );
                }
            }
            if let Some(image) = still {
                actions.push(crate::conversation::images::ConversationImage::Local(image)
                    .copy_frame_button(ctx.desktop.clone())
                    .tooltip(tr("Copy image")));
            }
            if ready {
                let desktop = target.desktop.clone();
                actions.push(
                    Button::new("focus-preview")
                        .size(px(22.))
                        .ghost()
                        .icon(gpui_kit_assets::IconName::Maximize)
                        .tooltip(tr("Full screen"))
                        .accessibility_label(trf("Open {label} full screen", &[("label", &label)]))
                        .on_click(move |_, window, cx| {
                            let mut spec = spec.clone();
                            spec.origin = live_frame::origin(&desktop, cx);
                            live_frame::open_full(spec, fit, p, window, cx)
                        }),
                );
            }
            let heading = div().flex_1().min_w_0().flex().items_center().gap(px(9.))
                .child(div().flex_none().rounded(px(5.)).px(px(6.)).bg(p.soft)
                    .font_family(CODE_FONT).text_size(px(12.)).text_color(p.muted).child("render_ui"))
                .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                .children(wrote.filter(|_| partial).map(|kb| muted(p, trf("{kb} KB", &[("kb", &kb)])).flex_none()));
            // The measured page can be wider than the declared canvas; the card follows it.
            let page_width = live_frame::known_size(id).map_or(*width as f32, |(w, _)| w);
            let frame_width = if fit == live_frame::Fit::Content {
                // The frame's max width follows the column, which is capped at 1080 px.
                1080.
            } else if ready {
                page_width + 2.
            } else {
                (*width as f32 + 2.).clamp(260., 762.)
            };
            frame_with_heading(p, ctx.text_scale, label, frame_width.max(260.), body, actions, heading)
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
            let label = title(name, tr("Prototype"));
            let (png, pictures) = match result {
                Some(ServerEvent::ToolResult { png, page_pngs, .. }) => (png.as_deref(), page_pngs.as_deref()),
                _ => (None, None),
            };
            let variants = variants.as_ref().filter(|v| !v.is_empty());
            let pages: Vec<(String, String)> = match variants {
                Some(variants) => variants.iter().map(|v| (v.label.clone(), v.html.clone())).collect(),
                None => vec![(String::new(), html.clone())],
            };
            // Web Prototype.tsx:426-436: while the input streams, a short card names the step.
            if partial {
                return Some(frame(
                    p,
                    ctx.text_scale,
                    trf("prototype · {label}", &[("label", &label)]),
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
                width: (*width as f32).max(1.),
                height: (*height as f32).max(1.),
                placeholders: placeholders.clone().filter(|text| !text.is_empty()),
                theme: themed.then_some(p.appearance),
                pictures: pages.iter().map(|(label, _)| {
                    let path = match pictures {
                        Some(pictures) => pictures.iter().find(|picture| &picture.id == label)
                            .map(|picture| picture.png.as_str()),
                        None => png.filter(|_| variants.is_none()),
                    };
                    path.and_then(crate::conversation::local_image_path)
                }).collect(),
                pages,
                answered,
                error: failed,
                target,
                p,
                scale: ctx.text_scale,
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
                    title(&chart.title, tr("Chart")),
                    620.,
                    message(p, error, true),
                    None,
                ));
            }
            if partial || chart.series.iter().all(|series| series.values.is_empty()) {
                return Some(frame(
                    p,
                    ctx.text_scale,
                    title(&chart.title, tr("Chart")),
                    620.,
                    message(p, tr("Drawing the chart…"), false),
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
                id,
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
                    selected.as_deref().unwrap_or(tr("No answer was given.")),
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

struct ImageResult {
    error: Option<String>,
    ms: Option<f64>,
    images: Vec<crate::protocol::GenImage>,
}

#[derive(IntoElement)]
struct ImageJob {
    prompt: String,
    count: usize,
    result: Option<ImageResult>,
    partial: bool,
    target: Target,
    palette: Palette,
    text_scale: TextScale,
}

impl RenderOnce for ImageJob {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

        const STALE_MS: f64 = 7. * 60_000.;
        let p = self.palette;
        let scale = self.text_scale;
        let started_at = self
            .result
            .is_none()
            .then(|| self.target.desktop.upgrade())
            .flatten()
            .and_then(|desktop| {
                let app = desktop.read(cx);
                app.is_selected(&self.target.session)
                    .then(|| app.image_job_start(&self.target.id))
                    .flatten()
                    .map(|(_, at)| (at, app.lite_mode()))
            });
        let elapsed = started_at.map(|(at, _)| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            (now.as_secs_f64() * 1000. - at).max(0.)
        });
        let stale = elapsed.is_some_and(|ms| ms >= STALE_MS);
        let clock = match &self.result {
            Some(result) => result.ms,
            None => elapsed.filter(|_| !stale),
        }
        .map(|ms| {
            let seconds = (ms / 1000.) as u64;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        });
        let origin = live_frame::origin(&self.target.desktop, cx);
        let copy = self.result.as_ref().and_then(|result| {
            if result.error.is_some() || result.images.len() != 1 {
                return None;
            }
            let image = crate::conversation::images::ConversationImage::picture(
                &result.images[0], origin.as_deref(), false,
            );
            Some(image.copy_button(self.target.desktop.clone()))
        });
        let body = match self.result {
            Some(ImageResult {
                error: Some(error), ..
            }) => message(p, &error, true),
            Some(result) if result.images.is_empty() => message(p, tr("No image came back."), false),
            Some(result) => {
                let many = result.images.len() > 1;
                div().flex().flex_col().gap(px(12.)).p(px(12.)).children(
                    result.images.chunks(if many { 2 } else { 1 }).map(|row| {
                        div()
                            .flex()
                            .gap(px(12.))
                            .children(row.iter().map(|image| {
                                let path = image.path.clone();
                                let name = Path::new(&path)
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or("Image");
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(crate::conversation::images::ConversationImage::picture(
                                        image, origin.as_deref(), false,
                                    ).tool_thumbnail(
                                        SharedString::from(path.clone()).into(),
                                        name.to_owned().into(),
                                        self.target.desktop.clone(),
                                    ))
                                    .child(
                                        div().flex().items_center().gap(px(4.))
                                            .child(muted(p, path.clone())
                                                .id("saved-image-path")
                                                .min_w_0()
                                                .flex_1()
                                                .truncate()
                                                .font_family(CODE_FONT)
                                                .text_size(scale.reading_size(TypeRole::Caption))
                                                .tooltip(move |window, cx| {
                                                    crate::theme::Tip::new(path.clone())
                                                        .build(window, cx)
                                                }))
                                            .children(many.then(|| {
                                                crate::conversation::images::ConversationImage::picture(
                                                    image, origin.as_deref(), false,
                                                ).copy_button(self.target.desktop.clone())
                                            })),
                                    )
                            }))
                            .when(many && row.len() == 1, |row| row.child(div().flex_1()))
                    }),
                )
            }
            None if stale => message(p, tr("This generation did not finish."), false),
            None => {
                let many = self.count > 1;
                let rows = (0..self.count).step_by(2).map(|first| {
                    let slot = || {
                        div()
                            .aspect_ratio(1.)
                            .max_h(px(240.))
                            .rounded(px(10.))
                            .bg(p.soft)
                    };
                    if many {
                        div()
                            .flex()
                            .gap(px(12.))
                            .child(slot().flex_1().min_w_0())
                            .child(
                                if first + 1 < self.count {
                                    slot()
                                } else {
                                    div()
                                }
                                .flex_1()
                                .min_w_0(),
                            )
                    } else {
                        div().child(slot().w(px(240.)).max_w_full())
                    }
                });
                let target = self.target.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(12.))
                    .children(rows)
                    .child(
                        div()
                            .id("image-pending")
                            .role(Role::Status)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(pending_activity(
                                if many {
                                    trf("Generating {n} images with Codex…", &[("n", &self.count)])
                                } else {
                                    tr("Generating the image with Codex…").to_owned()
                                },
                                p,
                                scale,
                            ))
                            .when(!self.partial, |row| {
                                row.child(
                                    Button::new("stop-image")
                                        .ghost()
                                        .label(tr("Stop"))
                                        .on_click(move |_, _, cx| {
                                            target.send(cx, |session_id, id| {
                                                ClientMessage::ImageStop { session_id, id }
                                            });
                                        }),
                                )
                            }),
                    )
            }
        };
        let card = div()
            .w(px(660.))
            .max_w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .overflow_hidden()
            .bg(p.surface)
            .text_color(p.ink)
            .text_size(scale.reading_size(TypeRole::Meta))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(7.))
                    .border_b_1()
                    .border_color(p.line)
                    .bg(color(p, "--surface2", p.soft))
                    .child(
                        tag(p, "generate_image", "neutral")
                            .flex_none()
                            .font_family(CODE_FONT),
                    )
                    .child(
                        div()
                            .id("image-prompt")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.prompt.clone())
                            .tooltip(move |window, cx| {
                                crate::theme::Tip::new(self.prompt.clone())
                                    .build(window, cx)
                            }),
                    )
                    .children(clock.map(|time| muted(p, time).flex_none().font_family(CODE_FONT)))
                    .children(copy),
            )
            .child(body);
        let Some(elapsed) = elapsed.filter(|_| !stale) else {
            return card;
        };
        let until_stale = STALE_MS - elapsed;
        let still = started_at.is_some_and(|(_, lite)| lite) || cx.reduce_motion();
        let delay = if still {
            until_stale
        } else {
            (1000. - elapsed % 1000.).min(until_stale)
        };
        let state = window.use_keyed_state(
            (
                ElementId::from("image-clock"),
                SharedString::from(self.target.id.clone()),
            ),
            cx,
            |_, _| None::<(Instant, gpui::Task<()>)>,
        );
        div()
            .child(card)
            .on_children_prepainted(move |bounds, window, cx| {
                if !window.is_visible()
                    || !bounds
                        .first()
                        .is_some_and(|bounds| bounds.intersects(&window.content_mask().bounds))
                {
                    return;
                }
                let wait = Duration::from_secs_f64(delay / 1000.);
                let deadline = Instant::now() + wait;
                if state.read(cx).as_ref().is_some_and(|(scheduled, _)| {
                    *scheduled <= deadline + Duration::from_millis(20)
                }) {
                    return;
                }
                let weak = state.downgrade();
                let target = self.target.clone();
                let task = window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = cx.update(|window, cx| {
                        let Some(state) = weak.upgrade() else { return };
                        if let Some((_, task)) = state.update(cx, |scheduled, _| scheduled.take()) {
                            task.detach();
                        }
                        if delay == until_stale
                            && let Some(desktop) = target.desktop.upgrade()
                        {
                            let app = desktop.read(cx);
                            if app.is_selected(&target.session)
                                && let Some((index, _)) = app.image_job_start(&target.id)
                            {
                                app.list.remeasure_items(index..index + 1);
                            }
                        }
                        if window.is_visible() {
                            window.refresh();
                        }
                    });
                });
                state.update(cx, |scheduled, _| *scheduled = Some((deadline, task)));
            })
    }
}

pub(crate) fn render_plan_card(plan: &PlanSpec, ctx: &BlockContext<'_>) -> AnyElement {
    let p = ctx.palette;
    let title = title(&plan.title, tr("Plan"));
    let scale = ctx.text_scale;
    let bounds = Rc::new(Cell::new(size(px(458.), px(60. + 33. * plan.steps.len() as f32))));
    let measured = bounds.clone();
    let plan_source = plan.clone();
    frame(
        p,
        scale,
        title.clone(),
        FILL,
        div().relative()
            .child(canvas(move |rect, _, _| measured.set(natural_size(rect.size, 458.)), |_, _, _, _| {})
                .absolute().inset_0().size_full())
            .child(plan_body(plan, p)),
        [Button::new("focus-plan")
            .size(px(22.))
            .ghost()
            .icon(gpui_kit_assets::IconName::Maximize)
            .accessibility_label(tr("Open plan full screen"))
            .tooltip(tr("Full screen"))
            .on_click(move |_, window, cx| {
                let plan = plan_source.clone();
                open_focus(FocusOverlay::new(title.clone(), p, FocusMode::Element(bounds.get()), move |stage, _, _| {
                    let scale = scale.multiplier() * stage.scale;
                    plan_body(&plan, p)
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.surface)
                        .text_size(TypeRole::Ui.scaled(scale))
                        .line_height(px(21. * scale))
                }), window, cx);
            })],
    )
}

fn plan_body(plan: &PlanSpec, p: Palette) -> gpui::Stateful<Div> {
    let done = plan
        .steps
        .iter()
        .filter(|step| step.status == StepStatus::Done)
        .count();
    div()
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
                .child(muted(p, trf("of {len} done", &[("len", &plan.steps.len())]))),
        )
        .children(plan.steps.iter().enumerate().map(|(i, step)| {
            let (mark, state, kind) = match step.status {
                StepStatus::Done => ("✓", tr("Done"), "good"),
                StepStatus::Doing => ("●", tr("In progress"), "warning"),
                _ => ("○", tr("Pending"), "neutral"),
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
                .child(gpui_base::SelectableText::new(("plan-step", i), step.text.clone()))
        }))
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
        layout_table(&self.table, &ctx, window, None)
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

fn layout_table(table: &TableSpec, ctx: &BlockContext<'_>, window: &mut Window, stage: Option<FocusStage>) -> AnyElement {
    let p = ctx.palette;
    let name = title(&table.title, tr("Table"));
    let zoom = stage.map_or(1., |stage| stage.scale);
    let scale = ctx.text_scale.multiplier() * zoom;
    let cell_padding = if window.viewport_size().width < px(1130.) { 10. } else { 14. } * zoom;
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
                let size = if stage.is_some() { role.scaled(scale) } else { ctx.text_scale.size(role) };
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
            .line_height(px(19.5 * scale))
            .when(header, |el| {
                el.font_weight(FontWeight::NORMAL)
                    .text_size(TypeRole::Caption.scaled(scale))
                    .text_color(color(p, "--faint", p.muted))
            })
            .map(|el| match align {
                Align::Right => el.text_right(),
                Align::Center => el.text_center(),
                _ => el,
            })
            .child(div().child(gpui_base::SelectableText::new(("table-text", index), value.to_owned())).when_some(status, |el, status| {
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
            el.child(muted(p, tr("Building the table…")).p(px(12.)))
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
    if stage.is_some() {
        return div().rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .overflow_hidden()
            .bg(p.surface)
            .text_size(TypeRole::Ui.scaled(scale))
            .child(body)
            .into_any_element();
    }
    let bounds = Rc::new(Cell::new(size(px(width), px(38. + 34. * table.rows.len() as f32))));
    let measured = bounds.clone();
    let markdown_row = |cells: &[String]| {
        format!(
            "| {} |",
            cells
                .iter()
                .map(|s| s.replace('\\', "\\\\").replace('|', "\\|").replace(['\r', '\n'], " ").trim().to_owned())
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
    markdown.extend(table.rows.iter().map(|row| {
        let cells = (0..table.columns.len())
            .map(|i| row.get(i).cloned().unwrap_or_default())
            .collect::<Vec<_>>();
        markdown_row(&cells)
    }));
    let actions = (!table.columns.is_empty()).then(|| {
        let markdown = markdown.join("\n");
        let source = if table.note.is_empty() {
            markdown.clone()
        } else {
            format!("{markdown}\n\n{}", table.note)
        };
        let send = draft_button(ctx, source.clone());
        let table = Rc::new(table.clone());
        let csv_table = table.clone();
        let png_table = table.clone();
        let session = ctx.session_id.to_owned();
        let desktop = ctx.desktop.clone();
        let text_scale = ctx.text_scale;
        let name = name.clone();
        [
            send,
            Button::new("table-copy-csv")
                .size(px(22.))
                .ghost()
                .icon(gpui_kit_assets::IconName::FileText)
                .accessibility_label(tr("Copy CSV"))
                .tooltip(tr("Copy CSV"))
                .on_click(move |_, _, cx| {
                    let csv = std::iter::once(&csv_table.columns)
                        .chain(&csv_table.rows)
                        .map(|row| {
                            (0..csv_table.columns.len())
                                .map(|i| {
                                    let cell = row.get(i).map_or("", String::as_str);
                                    if cell.contains([',', '"', '\r', '\n']) {
                                        format!("\"{}\"", cell.replace('"', "\"\""))
                                    } else {
                                        cell.to_owned()
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join(",")
                        })
                        .collect::<Vec<_>>()
                        .join("\r\n");
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(csv));
                }),
            Button::new("table-copy-markdown")
                .size(px(22.))
                .ghost()
                .icon(gpui_kit_assets::IconName::Copy)
                .accessibility_label(tr("Copy Markdown"))
                .tooltip(tr("Copy Markdown"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(markdown.clone()));
                }),
            Button::new("table-save-png")
                .size(px(22.))
                .ghost()
                .icon(crate::dock::path_icon(16, "M8 2.5v7M5 6.5l3 3 3-3M3 11v2.5h10V11").size(px(14.)))
                .accessibility_label(tr("Save PNG"))
                .tooltip(tr("Save PNG"))
                .on_click(move |_, window, cx| save_table_png(&png_table, &alignment, p, window, cx)),
            Button::new("focus-table")
                .size(px(22.))
                .ghost()
                .icon(gpui_kit_assets::IconName::Maximize)
                .accessibility_label(tr("Open table full screen"))
                .tooltip(tr("Full screen"))
                .on_click(move |_, window, cx| {
                    let view_table = table.clone();
                    let view_session = session.clone();
                    let view_desktop = desktop.clone();
                    let action_session = session.clone();
                    let action_desktop = desktop.clone();
                    let source = source.clone();
                    let overlay = FocusOverlay::new(name.clone(), p, FocusMode::Element(bounds.get()), move |stage, window, _| {
                        layout_table(&view_table, &BlockContext {
                            session_id: &view_session, palette: p, text_scale, desktop: view_desktop.clone(), find: None,
                        }, window, Some(stage))
                    }).actions(move |_, _| {
                        draft_button(&BlockContext {
                            session_id: &action_session, palette: p, text_scale, desktop: action_desktop.clone(), find: None,
                        }, source.clone()).flex_none()
                    });
                    open_focus(overlay, window, cx);
                }),
        ]
    });
    frame_with_header(
        p,
        ctx.text_scale,
        name,
        FILL,
        div().relative()
            .child(canvas(move |rect, _, _| measured.set(natural_size(rect.size, width + 2.)), |_, _, _, _| {})
                .absolute().inset_0().size_full())
            .child(body),
        actions.into_iter().flatten(),
        (!table.note.is_empty()).then(|| muted(p, table.note.clone()).into_any_element()),
    )
}

fn save_table_png(table: &TableSpec, alignment: &[Align], p: Palette, window: &mut Window, cx: &mut App) {
    let stem: String = table.title.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | ' ' | '-'))
        .collect();
    let stem = stem.trim();
    let name = if stem.is_empty() { "table".into() } else { stem.chars().take(80).collect::<String>() };
    let document = table_png_document(table, alignment, p);
    let renderer = cx.svg_renderer();
    let save = cx.background_executor().spawn(async move {
        use std::io::Write;
        let home = std::env::home_dir().ok_or("Downloads directory is unavailable")?;
        let directory = home.join("Downloads");
        std::fs::create_dir_all(&directory).map_err(|err| err.to_string())?;
        let fonts: [&[u8]; 2] = [
            include_bytes!("../../../../web/src/fonts/lexend-latin-ext.woff2"),
            include_bytes!("../../../../web/src/fonts/lexend-latin.woff2"),
        ];
        let expression = r#"(async (fonts) => {
            for (const bytes of fonts) {
                const font = new FontFace('Lexend', new Uint8Array(bytes), {weight: '300 700'});
                document.fonts.add(await font.load());
            }
            const sheet = document.querySelector('main');
            const rows = [...document.querySelectorAll('tr')];
            const g = document.createElement('canvas').getContext('2d');
            g.font = '14px Lexend, "Atkinson Hyperlegible", system-ui, sans-serif';
            let width = 0;
            [...document.querySelectorAll('col')].forEach((col, i) => {
                const w = 28 + Math.min(320, Math.max(48, ...rows.map(r => Math.ceil(g.measureText(r.cells[i].textContent).width))));
                col.style.width = w + 'px';
                width += w;
            });
            sheet.style.width = width + 'px';
            return {width, height: Math.ceil(sheet.getBoundingClientRect().height)};
        })"#;
        let expression = format!("{expression}({fonts:?})");
        let (png, _, _, _) =
            live_frame::capture_png(&renderer, document, expression, (4176, 100_000)).await?;
        for n in 0.. {
            let file = if n == 0 { format!("{name}.png") } else { format!("{name} ({n}).png") };
            let path = directory.join(file);
            match std::fs::File::create_new(&path) {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(&png) {
                        drop(file);
                        let _ = std::fs::remove_file(path);
                        return Err(error.to_string());
                    }
                    return Ok(());
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        unreachable!()
    });
    window.spawn(cx, async move |cx| {
        if let Err(error) = save.await {
            let _ = cx.update(|window, cx| {
                drop(window.prompt(gpui::PromptLevel::Warning, tr("Couldn't save the image"), Some(&error), &[tr("OK")], cx));
            });
        }
    }).detach();
}

fn table_png_document(table: &TableSpec, alignment: &[Align], p: Palette) -> String {
    use std::fmt::Write;
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let css = |token: &str, fallback| {
        let c: gpui::Rgba = color(p, token, fallback).into();
        format!("rgba({},{},{},{})", c.r * 255., c.g * 255., c.b * 255., c.a)
    };
    let mut html = format!(
        "<!doctype html><meta charset=utf-8><style>
        body{{margin:0;font:14px/20px Lexend,'Atkinson Hyperlegible',system-ui,sans-serif}}
        main{{background:{};color:{}}}
        h1{{margin:0;padding:0 14px;font-size:15px;line-height:40px;font-weight:600;white-space:nowrap;overflow:hidden}}
        table{{width:100%;table-layout:fixed;border-collapse:collapse}}
        th,td{{padding:8px 14px;vertical-align:top;overflow-wrap:anywhere}}
        th{{font-size:12px;font-weight:400;color:{};box-shadow:inset 0 -1px {}}}
        td{{box-shadow:inset 0 -1px {}}}
        </style><main>",
        css("--surface", p.surface), css("--ink", p.ink), css("--faint", p.faint),
        css("--line", p.line), css("--soft", p.soft)
    );
    if !table.title.is_empty() {
        let _ = write!(html, "<h1>{}</h1>", escape(&table.title));
    }
    html.push_str("<table><colgroup>");
    for _ in &table.columns {
        html.push_str("<col>");
    }
    html.push_str("</colgroup>");
    for (index, row) in std::iter::once(&table.columns).chain(&table.rows).enumerate() {
        let tag = if index == 0 { "th" } else { "td" };
        html.push_str("<tr>");
        for (i, align) in alignment.iter().enumerate() {
            let align = match align {
                Align::Left | Align::Unknown(_) => "left",
                Align::Center => "center",
                Align::Right => "right",
            };
            let value = row.get(i).map_or("", String::as_str);
            let value = value.lines().map(str::trim).collect::<Vec<_>>().join(" ");
            let _ = write!(html, "<{tag} style='text-align:{align}'>{}</{tag}>", escape(&value));
        }
        html.push_str("</tr>");
    }
    html.push_str("</table></main>");
    html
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
        _ if partial => message(p, tr("Writing the page…"), false).into_any_element(),
        _ => message(p, tr("No saved preview"), false).into_any_element(),
    }
}
