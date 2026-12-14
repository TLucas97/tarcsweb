use crate::i18n::{tr, trf};
use super::*;
use crate::protocol::{
    AskReply, ChecklistAnswer, ChecklistSpec, LiteralBool, Mode, Question,
    RoundKind, RoundPick, RoundSpec, VisualKind, VisualModeSpec, VisualWhere,
};
use gpui::{AnimationExt as _, AppContext, Entity, Focusable as _, HighlightStyle, RenderOnce, StyledText, Window};
use gpui_component::{
    Disableable, Size,
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    radio::Radio,
    text::TextView,
};
use gpui_kit_assets::IconName;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Notes = Entity<TextareaState>;

const PLAN_MODES: [(Mode, &str); 4] = [
    (Mode::Default, "Ask"),
    (Mode::AcceptEdits, "Accept edits"),
    (Mode::Auto, "Auto"),
    (Mode::BypassPermissions, "Bypass"),
];

#[derive(Default)]
struct FormState {
    pt_br: bool,
    picks: BTreeSet<(usize, usize)>,
    notes: Vec<Notes>,
    entries: Vec<Entity<InputState>>,
    extra: Option<Notes>,
    mode: Option<Mode>,
    feedback: bool,
    sent: bool,
    round_answer: Option<(Vec<RoundPick>, Option<String>)>,
    command_expanded: bool,
    visual_figure: bool,
    visual_remember: bool,
}

#[derive(Default)]
struct FormDrafts(VecDeque<(String, Entity<FormState>)>);

impl gpui::Global for FormDrafts {}

pub(crate) fn permission_feedback_open(session: &str, id: &str, cx: &App) -> bool {
    let key = format!("card-form:{session}:{id}");
    cx.try_global::<FormDrafts>().is_some_and(|drafts| {
        drafts
            .0
            .iter()
            .any(|(id, state)| id == &key && state.read(cx).feedback)
    })
}

fn notes(window: &mut Window, cx: &mut gpui::Context<FormState>, placeholder: &str) -> Notes {
    let input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(placeholder.to_owned())
            .auto_grow(1, 5)
    });
    cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
        .detach();
    input
}

fn entry(
    window: &mut Window,
    cx: &mut gpui::Context<FormState>,
    placeholder: &str,
) -> Entity<InputState> {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.to_owned()));
    cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
        .detach();
    input
}

fn section(p: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(12.))
        .border_b_1()
        .border_color(p.line)
}

// The web's `.ask-rail`: four coral dots on the left edge that breathe until the ask is answered.
fn ask_rail(p: Palette, motion: bool) -> AnyElement {
    let coral = color(p, "--coral", p.accent);
    let rail = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-2.5))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(4.))
        .children((0..4).map(|_| {
            div().size(px(3.)).rounded_full().bg(coral).shadow(vec![gpui::BoxShadow::new(
                px(0.),
                px(0.),
                coral.opacity(0.7),
            )
            .blur_radius(px(5.))])
        }));
    if !motion {
        return rail.into_any_element();
    }
    rail.with_animation(
        "ask-rail-breathe",
        gpui::Animation::new(std::time::Duration::from_secs(2)).repeat(),
        |rail, t| rail.opacity(1. - 0.38 * (0.5 - 0.5 * (t * std::f32::consts::TAU).cos())),
    )
    .into_any_element()
}

#[derive(IntoElement)]
struct UnderlinedNote {
    palette: Palette,
    note: Notes,
    label: SharedString,
    enabled: bool,
    scale: TextScale,
}

impl RenderOnce for UnderlinedNote {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let focused = self.note.read(cx).focus_handle(cx).is_focused(window);
        let input = Textarea::new(&self.note).aria_label(self.label).disabled(!self.enabled);
    let size = px(18. * self.scale.multiplier());
    div()
        .w_full()
        .border_b_1()
        .border_color(if focused { p.ink } else { p.line })
        .text_size(size)
        // With Kit's own 2 px this matches the web's 6 px under `.rnd-n .aqo`, so the caret clears the line.
        .pb(px(4.))
        .child(
            // Kit pads a sized input by 8 px and sets its text to 0.875 of the size; the web's `.aqo` keeps a 1.45 line height.
            div().mx(px(-8.)).child(
                gpui_component::Sizable::with_size(
                    input.appearance(false),
                    gpui_component::Size::Size(size / 0.875),
                )
                .line_height(size * 1.45)
                .max_h(px(132.))
                .w_full(),
            ),
        )
    }
}

fn recommendation_badge(p: Palette, scale: TextScale) -> Div {
    div().flex_none().px(px(6.)).rounded(px(5.))
        .flex().items_center().text_size(scale.reading_size(TypeRole::Caption)).font_weight(FontWeight::NORMAL)
        .text_color(p.accent_text).bg(color(p, "--coral-wash", p.soft))
        .child(tr("recommended"))
}

fn footer(p: Palette) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(7.))
        .px(px(12.))
        .py(px(9.))
        .bg(color(p, "--surface2", p.soft))
}

fn option_body(
    p: Palette,
    label: &str,
    description: &str,
    why: Option<&str>,
    recommended: bool,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(label.to_owned()),
                )
                .when(recommended, |el| el.child(tag(p, tr("recommended"), "good"))),
        )
        .when(!description.is_empty(), |el| {
            el.child(muted(p, description.to_owned()))
        })
        .children(
            why.filter(|why| !why.is_empty())
                .map(|why| muted(p, why.to_owned()).text_color(p.accent_text)),
        )
}

fn completed_error<'a>(error: Option<&'a str>, cancelled: &'static str) -> Option<&'a str> {
    error.map(|error| {
        if error == "The user did not answer." || error.to_ascii_lowercase().contains("interrupt") {
            cancelled
        } else {
            error
        }
    })
}

fn answered_lines(p: Palette, body: impl IntoElement) -> Div {
    div()
        .p(px(12.))
        .flex()
        .flex_col()
        .gap(px(5.))
        .text_color(p.muted)
        .child(body)
}

#[derive(IntoElement)]
struct AnsweredForm {
    target: Target,
    title: String,
    lines: Vec<(String, Option<std::ops::Range<usize>>)>,
    indent: bool,
    fresh: bool,
    rejected: bool,
    action: Option<Button>,
    p: Palette,
    scale: TextScale,
}

impl RenderOnce for AnsweredForm {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = window.use_keyed_state("answered-form-motion", cx, |_, _| None);
        let elapsed = motion.update(cx, |started, _| {
            if self.fresh && started.is_none() {
                *started = Some(std::time::Instant::now());
            }
            started.map(|at| at.elapsed().as_secs_f32())
        });
        let animate = |line: Div, index: usize| {
            let Some(elapsed) = elapsed else {
                return line;
            };
            let delayed = (elapsed - 0.04 * index.min(4) as f32) / 0.26;
            if delayed >= 1. {
                return line;
            }
            window.request_animation_frame();
            let progress = crate::theme::bezier(crate::theme::OUT, delayed.max(0.));
            line.opacity(progress).when(!cx.reduce_motion(), |line| {
                line.relative().top(px(4. * (1. - progress)))
            })
        };
        let p = self.p;
        let desktop = self.target.desktop.upgrade();
        let find = desktop.as_ref().map(|app| &app.read(cx).conversation_find);
        let mut occurrence = 0;
        let mut text = |value: String, bold: Option<std::ops::Range<usize>>, muted: Option<std::ops::Range<usize>>| {
            let value: SharedString = value.into();
            let mut spans: Vec<_> = bold
                .into_iter()
                .map(|range| {
                    (
                        range,
                        HighlightStyle {
                            font_weight: Some(FontWeight::BOLD),
                            color: Some(p.ink),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            spans.extend(muted.map(|range| (range, HighlightStyle { color: Some(p.muted), ..Default::default() })));
            spans.sort_by_key(|(range, _)| range.start);
            if let Some(find) = find {
                find.marked_text_with(&self.target.id, value, p, spans, &mut occurrence)
            } else {
                StyledText::new(value).with_highlights(spans)
            }
        };
        let title = text(self.title, None, None);
        let lines = self
            .lines
            .into_iter()
            .enumerate()
            .map(|(index, (line, bold))| {
                let line = if self.indent
                    && let Some((mark @ ("✓" | "·"), answer)) = line.split_once("  ")
                {
                    let offset = mark.len() + 2;
                    div()
                        .pl(px(26.))
                        .min_h(px(30.))
                        .flex()
                        .items_start()
                        .child(div().w(px(24.)).flex_none().text_color(if mark == "✓" {
                            color(p, "--green", p.accent)
                        } else {
                            p.muted
                        }).child(mark.to_owned()))
                        .child(div().min_w_0().child(text(
                            answer.to_owned(),
                            bold.map(|range| range.start - offset..range.end - offset),
                            None,
                        )))
                } else if !self.indent && let Some((question, _)) = line.split_once(" → ") {
                    // One text run, so a long answer wraps inline after the muted arrow as on the web.
                    let arrow = question.len() + 1..question.len() + 1 + "→".len();
                    div().child(text(line, bold, Some(arrow)))
                } else {
                    div().child(text(line, bold, None))
                };
                animate(line, index + 1)
            });
        div()
            .id("answered-form")
            .group("answered-form")
            .relative()
            .w_full()
            .text_size(px(18. * self.scale.multiplier()))
            .line_height(px(28.8 * self.scale.multiplier()))
            .child(animate(
                div()
                    .text_color(if self.rejected { p.red } else { p.muted })
                    .text_size(self.scale.reading_size(crate::theme::TypeRole::Body))
                    .child(title),
                0,
            ))
            .children(lines)
            .children(self.action.map(|action| {
                div()
                    .id("answered-form-action")
                    .absolute()
                    .top_0()
                    .right_0()
                    .bg(p.surface)
                    .opacity(0.)
                    .group_hover("answered-form", |el| el.opacity(1.))
                    .in_focus(|el| el.opacity(1.))
                    .child(action)
            }))
    }
}

pub(super) fn round(
    spec: &RoundSpec,
    result: Option<&ServerEvent>,
    partial: bool,
    target: Target,
    ctx: &BlockContext<'_>,
) -> AnyElement {
    let p = ctx.palette;
    let fallback = if spec.questions.len() == 1 {
        tr("1 question").into()
    } else {
        trf("{n} questions", &[("n", &spec.questions.len())])
    };
    let title = title(&spec.title, &fallback);
    // ask_predict's static picture, drawn above the questions and kept once answered.
    let picture = spec.visual.as_ref().filter(|v| !partial && !v.html.is_empty()).map(|v| {
        let page = live_frame::PageSpec {
            key: format!("predict:{}", target.id).into(),
            html: v.html.as_str().into(),
            title: spec.title.clone(),
            width: (v.width as f32).max(1.),
            height: (v.height as f32).max(1.),
            interactive: false,
            theme: Some(p.appearance),
            still: None,
            bridge: false,
            composed: false,
            origin: None,
        };
        live_frame::card_surface(page, ctx.desktop.clone())
    });
    if let Some(ServerEvent::ToolResult {
        error,
        round,
        round_extra,
        ..
    }) = result
    {
        let answered = round_result(
            spec,
            round.as_ref().and_then(Option::as_deref),
            round_extra.as_deref().unwrap_or_default(),
            error.as_deref(),
            target,
            ctx,
        );
        return match picture.filter(|_| error.is_none()) {
            Some(picture) => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w(px(560.))
                .max_w_full()
                .child(
                    div()
                        .rounded(px(10.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(p.line)
                        .child(picture),
                )
                .child(answered)
                .into_any_element(),
            None => answered.into_any_element(),
        };
    }
    let form = Form {
        kind: FormKind::Round(spec.clone()),
        partial,
        target,
        p,
        scale: ctx.text_scale,
    };
    frame(
        p,
        ctx.text_scale,
        title,
        FILL,
        div()
            .flex()
            .flex_col()
            .when_some(picture, |el, picture| el.child(div().p(px(12.)).pb_0().child(picture)))
            .child(form),
        None,
    )
}

fn round_result(
    spec: &RoundSpec,
    picks: Option<&[RoundPick]>,
    extra: &str,
    error: Option<&str>,
    target: Target,
    ctx: &BlockContext<'_>,
) -> AnsweredForm {
    let p = ctx.palette;
    let status = completed_error(error, tr("Round cancelled")).or_else(|| match picks {
        None => Some(tr("Round cancelled")),
        Some(picks)
            if extra.is_empty()
                && picks
                    .iter()
                    .all(|pick| pick.option.is_none() && pick.note.trim().is_empty()) =>
        {
            Some(tr("Closed to reply in chat"))
        }
        _ => None,
    });
    let mut form = AnsweredForm {
        target,
        title: spec.title.clone(),
        lines: Vec::new(),
        indent: false,
        fresh: false,
        rejected: error.is_some_and(|error| completed_error(Some(error), "Round cancelled") == Some(error)),
        action: None,
        p,
        scale: ctx.text_scale,
    };
    if let Some(status) = status {
        form.title = if spec.title.is_empty() {
            status.to_owned()
        } else {
            format!("{} · {status}", spec.title)
        };
    } else {
        form.lines = spec
            .questions
            .iter()
            .enumerate()
            .map(|(i, question)| {
                let pick = picks.and_then(|picks| picks.get(i));
                let option = pick
                    .and_then(|pick| pick.option)
                    .and_then(|i| question.options.get(i as usize))
                    .map(|o| o.label.as_str());
                let note = pick.map(|pick| pick.note.trim()).filter(|s| !s.is_empty());
                let prefix = format!("{} → ", question.title);
                let answer = option.or(note).unwrap_or("no answer");
                let bold = (option.is_some() || note.is_some())
                    .then_some(prefix.len()..prefix.len() + answer.len());
                let mut line = format!("{prefix}{answer}");
                if let (Some(_), Some(note)) = (option, note) {
                    line.push_str(" · ");
                    line.push_str(note);
                }
                (line, bold)
            })
            .collect::<Vec<_>>();
        let text = format!(
            "Round \"{}\", my answers:\n{}{}",
            spec.title,
            form.lines
                .iter()
                .map(|(line, _)| line.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            if extra.is_empty() {
                String::new()
            } else {
                format!("\n\nAnything else: {extra}")
            }
        );
        for (line, bold) in &mut form.lines {
            if bold.is_none() && let Some(prefix) = line.strip_suffix("no answer") {
                *line = format!("{prefix}{}", tr("no answer"));
            }
        }
        if !extra.is_empty() {
            form.lines.push((extra.to_owned(), None));
        }
        form.action = Some(draft_button(ctx, text));
    }
    form
}

pub(super) fn checklist(
    spec: &ChecklistSpec,
    result: Option<&ServerEvent>,
    partial: bool,
    target: Target,
    ctx: &BlockContext<'_>,
) -> AnyElement {
    let p = ctx.palette;
    let fallback = if spec.items.len() == 1 {
        tr("1 item").into()
    } else {
        trf("{n} items", &[("n", &spec.items.len())])
    };
    let title = title(&spec.title, &fallback);
    if let Some(ServerEvent::ToolResult {
        error, checklist, ..
    }) = result
    {
        let answer = checklist.as_ref().and_then(Option::as_ref);
        let status =
            completed_error(error.as_deref(), tr("Checklist cancelled")).or_else(|| match answer {
                None => Some(tr("Checklist cancelled")),
                Some(answer) if answer.ticked.is_empty() && answer.note.trim().is_empty() => {
                    Some(tr("Closed to reply in chat"))
                }
                _ => None,
            });
        let mut form = AnsweredForm {
            target,
            title: spec.title.clone(),
            lines: Vec::new(),
            indent: true,
            fresh: false,
            rejected: false,
            action: None,
            p,
            scale: ctx.text_scale,
        };
        if let Some(status) = status {
            form.title = if spec.title.is_empty() {
                status.to_owned()
            } else {
                format!("{} · {status}", spec.title)
            };
        } else if let Some(answer) = answer {
            form.lines = spec
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let ticked = answer.ticked.contains(&(i as f64));
                    let line = format!("{}  {}", if ticked { "✓" } else { "·" }, item.label);
                    let bold = ticked.then_some("✓  ".len()..line.len());
                    (line, bold)
                })
                .collect();
            if !answer.note.is_empty() {
                form.lines.push((answer.note.clone(), None));
            }
            form.action = Some(draft_button(ctx, checklist_text(spec, answer)));
        }
        return form.into_any_element();
    }
    frame(
        p,
        ctx.text_scale,
        title,
        FILL,
        Form {
            kind: FormKind::Checklist(spec.clone()),
            partial,
            target,
            p,
            scale: ctx.text_scale,
        },
        None,
    )
}

fn checklist_text(spec: &ChecklistSpec, answer: &ChecklistAnswer) -> String {
    let rows = spec
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mark = if answer.ticked.contains(&(i as f64)) {
                "x"
            } else {
                " "
            };
            let detail = if item.note.is_empty() {
                String::new()
            } else {
                format!(" · {}", item.note)
            };
            format!("[{mark}] {}. {}{detail}", i + 1, item.label)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let note = if answer.note.is_empty() {
        String::new()
    } else {
        format!("\n\nNote: {}", answer.note)
    };
    format!("Checklist \"{}\", my picks:\n{rows}{note}", spec.title)
}

pub(crate) fn render_pair_question(
    question: &crate::protocol::pairing::PairQuestion,
    ctx: &BlockContext<'_>,
) -> Option<AnyElement> {
    use crate::protocol::pairing::PairQuestionDetail;
    let mut target = Target::new(&question.id, ctx);
    target.peer = true;
    Some(match question.detail.as_ref()? {
        PairQuestionDetail::Round { round: spec } => round(spec, None, false, target, ctx),
        PairQuestionDetail::Checklist { checklist: spec } => checklist(spec, None, false, target, ctx),
        PairQuestionDetail::Question { questions } => Form {
            kind: FormKind::Questions(questions.clone()),
            partial: false,
            target,
            p: ctx.palette,
            scale: ctx.text_scale,
        }.into_any_element(),
    })
}

pub(crate) fn render_peer_permission(ask: &crate::protocol::PeerAsk, ctx: &BlockContext<'_>) -> AnyElement {
    let mut target = Target::new(&ask.id, ctx);
    target.peer = true;
    Form {
        kind: FormKind::Permission {
            tool: ask.tool.clone().into(),
            title: ask.title.clone().map(Into::into),
            prompt: ask.command.as_ref().unwrap_or(&ask.summary).clone(),
            fit: ask.detail.is_some(),
            always: false,
            default_to_no: false,
            can_explain: !ask.id.starts_with("codex:"),
        },
        partial: false,
        target,
        p: ctx.palette,
        scale: ctx.text_scale,
    }.into_any_element()
}

pub(crate) fn render_permission_card(
    request: &ServerEvent,
    resolved: Option<&ServerEvent>,
    ctx: &BlockContext<'_>,
) -> Option<AnyElement> {
    let ServerEvent::Permission {
        id,
        tool,
        summary,
        title: label,
        command,
        plan,
        back,
        questions,
        always,
        detail,
        default_to_no,
        ..
    } = request
    else {
        return None;
    };
    let p = ctx.palette;
    let name = if plan.is_some() {
        tr("Plan").into()
    } else if questions.is_some() {
        tr("Questions").into()
    } else {
        label.clone().unwrap_or_else(|| trf("Allow {tool}?", &[("tool", &tool)]))
    };
    let body = if let Some(ServerEvent::PermissionResolved {
        allow,
        reply,
        elsewhere,
        cancelled,
        ..
    }) = resolved
    {
        let reply = reply.as_ref();
        if plan.is_none() && questions.is_none() {
            let status = if elsewhere.unwrap_or(false) {
                tr("Answered on your phone")
            } else if cancelled.is_some() {
                tr("No longer needed")
            } else if *allow && reply.is_some_and(|reply| reply.always.is_some()) {
                "Allowed for this agent"
            } else if *allow {
                "Allowed"
            } else {
                "Denied"
            };
            return Some(resolved_permission(
                id,
                tool.clone().into(),
                command.as_ref().unwrap_or(summary).clone().into(),
                status,
                detail.is_some(),
                p,
                ctx.text_scale,
            ));
        }
        let status: SharedString = if elsewhere.unwrap_or(false) {
            tr("Answered on your phone").into()
        } else if plan.is_some() {
            if *allow {
                let mode = reply
                    .and_then(|reply| reply.mode.as_ref())
                    .and_then(|mode| PLAN_MODES.iter().find(|(item, _)| item == mode));
                mode.map_or_else(
                    || tr("Approved").into(),
                    |(_, label)| trf("Approved · {label}", &[("label", &tr(label))]).into(),
                )
            } else if reply.is_some_and(|reply| reply.feedback.is_some()) {
                tr("Sent back with notes").into()
            } else {
                tr("Not approved").into()
            }
        } else if cancelled.is_some() {
            tr("Cancelled").into()
        } else if *allow {
            tr("You answered.").into()
        } else {
            tr("You skipped the question.").into()
        };
        let answers = if *allow && !elsewhere.unwrap_or(false) && cancelled.is_none() {
            questions.as_ref().zip(reply.and_then(|reply| reply.answers.as_ref()))
        } else {
            None
        };
        answered_lines(
            p,
            div()
                .children(plan.clone().map(|plan| {
                    if plan.trim().is_empty() {
                        muted(p, tr("The plan text did not come through.")).into_any_element()
                    } else {
                        TextView::markdown("plan-text", plan).into_any_element()
                    }
                }))
                .when(answers.is_none(), |el| el.child(div().child(status)))
                .children(
                    answers.map(|(questions, answers)| {
                            div().children(questions.iter().map(|q| {
                                let label = if q.header.is_empty() { &q.question } else { &q.header };
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.))
                                    .child(label.to_owned())
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(answers.get(&q.question).cloned().unwrap_or_else(|| "—".into())),
                                    )
                            }))
                        }),
                ),
        )
        .into_any_element()
    } else {
        let kind = if let Some(plan) = plan {
            FormKind::Plan(plan.clone(), back.clone().unwrap_or(Mode::Default))
        } else if let Some(questions) = questions {
            FormKind::Questions(questions.clone())
        } else {
            let prompt = command.as_ref().unwrap_or(summary).clone();
            FormKind::Permission {
                tool: tool.clone().into(),
                title: label.clone().map(Into::into),
                prompt,
                fit: detail.is_some(),
                always: always.is_some(),
                default_to_no: default_to_no.unwrap_or(false),
                can_explain: !id.starts_with("codex:"),
            }
        };
        Form {
            kind,
            partial: false,
            target: Target::new(id, ctx),
            p,
            scale: ctx.text_scale,
        }
        .into_any_element()
    };
    if resolved.is_none() && plan.is_none() && questions.is_none() {
        return Some(body);
    }
    let body = if questions.is_some() && resolved.is_none() {
        div().w(px(560.)).max_w_full().rounded(px(10.)).border_1()
            .border_color(p.line).bg(p.surface).overflow_hidden().child(body).into_any_element()
    } else {
        frame(p, ctx.text_scale, name, 720., body, None)
    };
    Some(
        div()
            .id(format!("permission-card-{id}"))
            .child(body)
            .into_any_element(),
    )
}

pub(super) fn visual_mode(
    mode: &VisualModeSpec,
    result: Option<&ServerEvent>,
    partial: bool,
    target: Target,
    ctx: &BlockContext<'_>,
) -> AnyElement {
    let p = ctx.palette;
    let body = match result {
        Some(ServerEvent::ToolResult { visual_mode: Some(Some(answer)), error: None, .. }) => {
            let summary = if answer.skipped.is_some() {
                tr("Closed to reply in chat")
            } else {
                visual_location(&answer.r#where)
            };
            section(p)
                .child(summary.to_owned())
                .children(answer.figure.map(|figure| {
                    muted(p, if figure { tr("With 3D figure") } else { tr("No 3D figure") })
                }))
                .children(answer.saved.map(|saved| {
                    muted(p, if saved { tr("Saved in Settings") } else { tr("Not saved") })
                }))
                .children(answer.save_error.as_ref().map(|error| {
                    div().text_color(p.red).child(error.clone())
                }))
                .into_any_element()
        }
        Some(ServerEvent::ToolResult { error, .. }) => {
            message(p, error.as_deref().unwrap_or(tr("Not answered")), error.is_some())
                .into_any_element()
        }
        _ if partial => message(p, tr("Preparing visual options…"), false).into_any_element(),
        _ => Form { kind: FormKind::VisualMode(mode.clone()), target, p, partial, scale: ctx.text_scale }
            .into_any_element(),
    };
    frame(p, ctx.text_scale, title(&mode.title, tr("Build a visual")), 620., body, None)
}

fn visual_location(where_: &VisualWhere) -> &str {
    match where_ {
        VisualWhere::Here => tr("In the conversation"),
        VisualWhere::Background => tr("In the background"),
        VisualWhere::Unknown(value) => value,
    }
}

fn visual_noun(visual: &VisualKind) -> &str {
    match visual {
        VisualKind::RenderUi => tr("picture"),
        VisualKind::AskPrototype => tr("prototype"),
        VisualKind::Replay => "replay",
        VisualKind::Unknown(_) => tr("visual"),
    }
}

enum FormKind {
    Round(RoundSpec),
    Checklist(ChecklistSpec),
    Permission {
        tool: SharedString,
        title: Option<SharedString>,
        prompt: String,
        // A Write or Edit: the conversation draws the diff below a card sized to its content.
        fit: bool,
        always: bool,
        default_to_no: bool,
        can_explain: bool,
    },
    Questions(Vec<Question>),
    Plan(String, Mode),
    VisualMode(VisualModeSpec),
}

#[derive(IntoElement)]
struct Form {
    kind: FormKind,
    target: Target,
    p: Palette,
    partial: bool,
    scale: TextScale,
}

impl RenderOnce for Form {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.partial {
            return muted(self.p, tr("Preparing questions…"))
                .p(px(12.))
                .into_any_element();
        }
        hook_key_zones(cx);
        let key = format!("card-form:{}:{}", self.target.session, self.target.id);
        let occurrence = ElementId::Name(key.clone().into());
        let build = |window: &mut Window, cx: &mut gpui::Context<FormState>| {
            let mut state = FormState { pt_br: crate::i18n::pt_br(), ..FormState::default() };
            match &self.kind {
                FormKind::Round(round) => {
                    for q in &round.questions {
                        state
                            .notes
                            .push(notes(window, cx, tr("Note, or your own answer")));
                        let fallback = match q.kind.as_ref() {
                            Some(RoundKind::Number) => tr("A number"),
                            Some(RoundKind::Path) => tr("A path"),
                            _ => tr("Type your answer"),
                        };
                        state.entries.push(entry(
                            window,
                            cx,
                            q.placeholder.as_deref().unwrap_or(fallback),
                        ));
                    }
                    state.extra = Some(notes(window, cx, tr("Anything else to add? (optional)")));
                }
                FormKind::Checklist(_) => state.extra = Some(notes(window, cx, tr("Note (optional)"))),
                FormKind::Questions(questions) => {
                    state.entries = questions
                        .iter()
                        .map(|_| entry(window, cx, tr("Other: type your answer")))
                        .collect();
                }
                FormKind::Plan(_, mode) => {
                    state.mode = Some(mode.clone());
                    state.extra = Some(notes(window, cx, tr("What should change in the plan?")));
                }
                FormKind::Permission {
                    can_explain: true, ..
                } => {
                    state.extra = Some(notes(window, cx, tr("Tell Claude what to do instead")));
                }
                FormKind::Permission { .. } => {}
                FormKind::VisualMode(_) => {}
            }
            state
        };
        if !cx.has_global::<FormDrafts>() {
            cx.set_global(FormDrafts::default());
        }
        let drafts = &mut cx.global_mut::<FormDrafts>().0;
        let entry = drafts
            .iter()
            .position(|(id, _)| id == &key)
            .and_then(|index| drafts.remove(index));
        let state = entry.map_or_else(|| cx.new(|cx| build(window, cx)), |(_, state)| state);
        let drafts = &mut cx.global_mut::<FormDrafts>().0;
        drafts.push_front((key, state.clone()));
        drafts.truncate(20);
        if let FormKind::Round(spec) = &self.kind
            && !self.partial
            && std::env::var("TARCSWEB_GPUI_CAPTURE_ROUND").ok().as_deref()
                == Some(self.target.id.as_str())
        {
            let queued = window.use_keyed_state("capture-round", cx, |_, _| false);
            if !*queued.read(cx) {
                queued.update(cx, |queued, _| *queued = true);
                let state = state.clone();
                let desktop = self.target.desktop.clone();
                let picks = spec.questions.iter().map(|question| RoundPick {
                    option: (!question.options.is_empty()).then_some(0.),
                    note: if question.options.is_empty() {
                        "Fixture answer".to_owned()
                    } else {
                        String::new()
                    },
                }).collect();
                window.defer(cx, move |window, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        app.capture_action(window, cx, move |_, _, cx| {
                            state.update(cx, |state, _| {
                                state.sent = true;
                                state.round_answer = Some((picks, None));
                            });
                            cx.notify();
                        });
                    });
                });
            }
        }
        let p = self.p;
        let is_permission = matches!(
            self.kind,
            FormKind::Permission { .. } | FormKind::Plan(..) | FormKind::Questions(..)
        );
        let permission_pending = is_permission
            && self
                .target
                .desktop
                .upgrade()
                .is_some_and(|app| {
                    let app = app.read(cx);
                    if self.target.peer {
                        app.permission_reply_pending(&self.target.session, &self.target.id)
                    } else {
                        app.inline_permission_pending(&self.target.id)
                    }
                });
        if state.read(cx).sent {
            if let FormKind::Round(spec) = &self.kind
                && let Some((picks, extra)) = &state.read(cx).round_answer
            {
                let ctx = BlockContext {
                    session_id: &self.target.session,
                    palette: p,
                    text_scale: self.scale,
                    desktop: self.target.desktop.clone(),
                    find: None,
                };
                let mut body = round_result(
                    spec,
                    Some(picks),
                    extra.as_deref().unwrap_or_default(),
                    None,
                    self.target.clone(),
                    &ctx,
                );
                body.fresh = true;
                return body.into_any_element();
            }
            if !is_permission || permission_pending {
                return muted(p, tr("Answer sent…")).p(px(12.)).into_any_element();
            }
            state.update(cx, |state, _| state.sent = false);
        }
        let pt_br = crate::i18n::pt_br();
        if state.read(cx).pt_br != pt_br {
            let (notes, entries, extra) = state.update(cx, |form, _| {
                form.pt_br = pt_br;
                (form.notes.clone(), form.entries.clone(), form.extra.clone())
            });
            let refresh = crate::conversation::refresh_placeholder;
            if let FormKind::Round(round) = &self.kind {
                for (question, (note, entry)) in round.questions.iter().zip(notes.iter().zip(&entries)) {
                    refresh(note, tr("Note, or your own answer"), window, cx);
                    let placeholder = question.placeholder.as_deref().unwrap_or_else(|| tr(match question.kind.as_ref() {
                        Some(RoundKind::Number) => "A number",
                        Some(RoundKind::Path) => "A path",
                        _ => "Type your answer",
                    }));
                    crate::conversation::refresh_placeholder(entry, placeholder, window, cx);
                }
            } else if matches!(self.kind, FormKind::Questions(_)) {
                for entry in &entries {
                    crate::conversation::refresh_placeholder(entry, tr("Other: type your answer"), window, cx);
                }
            }
            if let Some(extra) = &extra {
                let key = match &self.kind {
                    FormKind::Round(_) => "Anything else to add? (optional)",
                    FormKind::Checklist(_) => "Note (optional)",
                    FormKind::Plan(..) => "What should change in the plan?",
                    _ => "Tell Claude what to do instead",
                };
                refresh(extra, tr(key), window, cx);
            }
        }
        let form = state.read(cx);
        let enabled = !self.partial && !permission_pending && self.target.available(cx);
        match &self.kind {
            FormKind::Round(spec) => {
                let layout = occurrence_state(window, cx, "round-layout", Some(occurrence), || false);
                self.round_body(spec, enabled, &state, layout, cx)
            }
            FormKind::Checklist(spec) => self.checklist_body(spec, enabled, &state, cx),
            FormKind::Permission {
                tool,
                title,
                prompt,
                fit,
                always,
                default_to_no,
                can_explain,
            } => {
                let option = |id: &'static str, label: &'static str, primary, key: Option<&'static str>| {
                    Button::new(id).cursor_pointer()
                        .ghost()
                        .small()
                        .disabled(!enabled)
                        .accessibility_label(tr(label))
                        .h(px(32.))
                        .px(px(10.))
                        .gap(px(5.))
                        .rounded(px(7.))
                        .font_weight(if primary { FontWeight::BOLD } else { FontWeight::NORMAL })
                        .when(primary, |button| button.text_color(p.accent_text))
                        .children(key.filter(|_| !self.target.peer).map(|key| {
                            div()
                                .px(px(5.))
                                .border_1()
                                .border_color(p.line)
                                .rounded(px(5.))
                                .bg(p.surface)
                                .font_family(CODE_FONT)
                                .font_weight(FontWeight::NORMAL)
                                .text_size(px(12.))
                                .text_color(p.ink)
                                .child(key)
                        }))
                        .child(tr(label))
                };
                let deny = option("deny", "Deny", *default_to_no, Some("n"))
                    .when(!self.target.peer, |b| b.tooltip(tr("Deny (N when the conversation has focus)")))
                    .on_click(permission(&self.target, &state, false, None));
                let allow = option("allow", "Allow", !*default_to_no, (!*default_to_no).then_some("↵"))
                    .when(!*default_to_no && !self.target.peer, |b| b.tooltip(tr("Allow (Enter)")))
                    .on_click(permission(&self.target, &state, true, None));
                let always_reply = AskReply {
                    always: Some(LiteralBool),
                    ..empty_reply()
                };
                let bash = tool.as_ref() == "Bash";
                let accessible_name: SharedString = match title {
                    Some(title) => format!("{title} {tool} {prompt}").into(),
                    None => trf("Allow {tool}? {prompt}", &[("tool", &tool), ("prompt", &prompt)]).into(),
                };
                let expanded = bash && form.command_expanded;
                let feedback = form.feedback;
                let clip = occurrence_state(window, cx, "permission-command-clipped", Some(occurrence), || false);
                let clipped = *clip.read(cx);
                let command = div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .gap(px(5.))
                    .items_start()
                    .child(div().font_weight(FontWeight::BOLD).child(tool.clone()))
                    .child(
                        div()
                            .id("permission-command")
                            .relative()
                            .min_w_0()
                            .font_family(crate::theme::CODE_FONT)
                            .when(!bash, |el| el.truncate())
                            .when(bash && !expanded, |el| el.line_clamp(3))
                            .when(expanded, |el| el.max_h(window.viewport_size().height * 0.5).overflow_y_scroll())
                            .child(prompt.clone())
                            .when(bash && !expanded, |el| {
                                let prompt = prompt.clone();
                                el.child(canvas(move |bounds, window, cx| {
                                    if bounds.size.width <= px(0.) {
                                        return;
                                    }
                                    let run = gpui::TextRun {
                                        font: gpui::font(CODE_FONT),
                                        ..window.text_style().to_run(prompt.len())
                                    };
                                    let clipped = window.text_system()
                                        .shape_text(prompt.into(), px(13.), &[run], Some(bounds.size.width), None)
                                        .is_ok_and(|lines| lines.iter().map(|line| line.size(px(1.)).height).sum::<Pixels>() > px(3.));
                                    if clipped != *clip.read(cx) {
                                        window.defer(cx, move |window, cx| {
                                            update_measurement(&clip, clipped, window, cx);
                                        });
                                    }
                                }, |_, _, _, _| {}).absolute().inset_0().size_full())
                            }),
                    )
                    .children(
                        title.clone().map(|title| {
                            muted(p, title).min_w_0().max_w(relative(0.5)).line_clamp(3)
                        }),
                    );
                let command = div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(2.))
                    .child(command.w_full())
                    .children(
                        (bash && (expanded || clipped))
                            .then(|| {
                                let state = state.clone();
                                self.button(
                                    "expand-command",
                                    if expanded {
                                        tr("Show less")
                                    } else {
                                        tr("Show all")
                                    },
                                    true,
                                )
                                .small()
                                .ghost()
                                .on_click(move |_, _, cx| {
                                    state.update(cx, |state, cx| {
                                        state.command_expanded = !state.command_expanded;
                                        cx.notify();
                                    });
                                })
                            }),
                    );
                let body = div()
                    .id("inline-permission")
                    .role(Role::Group)
                    .aria_label(accessible_name)
                    .when(!*fit, |el| el.w_full())
                    .max_w_full()
                    .relative()
                    .border_l_2()
                    .border_color(gpui::transparent_black())
                    .pl(px(10.))
                    .text_size(px(13.))
                    .child(ask_rail(p, !cx.reduce_motion()));
                if feedback {
                    return self.feedback_body(
                        div().child(body.child(command)),
                        enabled,
                        &state,
                        cx,
                        "Deny",
                    );
                }
                let actions = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .child(deny)
                    .when(*can_explain, |el| {
                        el.child(
                            option("deny-with-note", tr("Deny…"), false, None)
                                .tooltip(tr("Deny and tell Claude what to do instead"))
                                .on_click(toggle_feedback(&state, true)),
                        )
                    })
                    .when(*always, |el| {
                        el.child(
                            option("always", tr("Always"), false, None)
                                .tooltip(tr("Allow this and similar requests for this session"))
                                .on_click(permission(
                                    &self.target,
                                    &state,
                                    true,
                                    Some(always_reply),
                                )),
                        )
                    })
                    .child(allow);
                if self.target.peer {
                    return body.w_full().child(div().flex().flex_col().gap(px(2.))
                        .child(command).child(div().flex().justify_end().child(actions)))
                        .into_any_element();
                }
                if *fit {
                    // The web's `.askd` card shrinks to its content. A copy under its 160 px flex basis
                    // wraps the actions onto a second line that ends where one line would have.
                    let measure = |text: &str, mut font: gpui::Font, weight| {
                        font.weight = weight;
                        let run = gpui::TextRun {
                            len: text.len(),
                            font,
                            color: p.ink,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        window
                            .text_system()
                            .shape_line(text.to_owned().into(), px(13.), &[run], None)
                            .width
                    };
                    let copy = measure(&tool.to_string(), window.text_style().font(), FontWeight::BOLD)
                        + px(5.)
                        + measure(
                            prompt.lines().next().unwrap_or_default(),
                            gpui::font(crate::theme::CODE_FONT),
                            FontWeight::NORMAL,
                        );
                    let wrap = title.is_none() && copy < px(160.);
                    let line = div().flex().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.));
                    return body
                        .child(if wrap {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(command)
                                .child(div().pl(copy + px(14.)).child(actions))
                        } else {
                            line.child(div().min_w_0().child(command)).child(actions)
                        })
                        .into_any_element();
                }
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .when(window.viewport_size().width < px(620.), |el| {
                            el.flex_col().items_start()
                        })
                        .child(command)
                        .child(actions),
                )
                .into_any_element()
            }
            FormKind::Questions(questions) => self.questions_body(questions, enabled, &state, cx),
            FormKind::Plan(plan, _) => self.plan_body(plan, enabled, &state, cx),
            FormKind::VisualMode(mode) => self.visual_mode_body(mode, enabled, &state, cx),
        }
    }
}

fn empty_reply() -> AskReply {
    AskReply {
        answers: None,
        mode: None,
        feedback: None,
        always: None,
    }
}

type Click = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>;

fn submit(
    target: &Target,
    state: &Entity<FormState>,
    message: impl Fn(String, String) -> ClientMessage + 'static,
) -> Click {
    let target = target.clone();
    let state = state.clone();
    Box::new(move |_, _, cx| {
        submit_now(&target, &state, &message, cx);
    })
}

fn submit_now(
    target: &Target,
    state: &Entity<FormState>,
    message: impl FnOnce(String, String) -> ClientMessage,
    cx: &mut App,
) {
    let mut round_answer = None;
    if !state.read(cx).sent
        && target.send(cx, |session, id| {
            let message = message(session, id);
            if let ClientMessage::RoundAnswer { answers, extra, .. } = &message {
                round_answer = Some((answers.clone(), extra.clone()));
            }
            message
        })
    {
        state.update(cx, |state, cx| {
            state.sent = true;
            state.round_answer = round_answer;
            cx.notify();
        });
    }
}

fn permission(
    target: &Target,
    state: &Entity<FormState>,
    allow: bool,
    reply: Option<AskReply>,
) -> Click {
    submit(target, state, move |session_id, id| {
        ClientMessage::PermissionAnswer {
            session_id,
            id,
            allow,
            reply: reply.clone(),
        }
    })
}

fn toggle_feedback(state: &Entity<FormState>, show: bool) -> Click {
    let state = state.clone();
    Box::new(move |_, window, cx| {
        state.update(cx, |s, cx| {
            s.feedback = show;
            if show && let Some(input) = &s.extra {
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            cx.notify();
        });
    })
}

impl Form {
    fn button(&self, id: impl Into<ElementId>, label: &'static str, enabled: bool) -> Button {
        let label = tr(label);
        Button::new(id).cursor_pointer().disabled(!enabled)
            .accessibility_label(label)
            .child(div().text_size(self.scale.reading_size(TypeRole::Ui)).child(label))
    }

    fn visual_mode_body(
        &self,
        mode: &VisualModeSpec,
        enabled: bool,
        state: &Entity<FormState>,
        cx: &App,
    ) -> AnyElement {
        let form = state.read(cx);
        let p = self.p;
        let noun = visual_noun(&mode.visual);
        let name = if mode.title.is_empty() {
            noun.to_owned()
        } else {
            format!("{noun} “{}”", mode.title)
        };
        let figure_available = mode.figure == Some(true);
        let question = if mode.fixed.is_some() {
            trf("Use an isometric 3D figure in the {name}?", &[("name", &name)])
        } else {
            trf("Build the {name} here or in the background?", &[("name", &name)])
        };
        let description = match &mode.fixed {
            Some(where_) => trf("Build location from Settings: {location}.", &[("location", &visual_location(where_))]),
            None => tr("In the background, a subagent builds it and the chat stays free.").to_owned(),
        };

        let toggle = |id, label, checked, figure| {
            let state = state.clone();
            Checkbox::new(id)
                .label(label)
                .checked(checked)
                .disabled(!enabled)
                .when(enabled, |el| el.cursor_pointer())
                .on_change(move |checked, _, cx| {
                    state.update(cx, |state, cx| {
                        if figure {
                            state.visual_figure = *checked;
                        } else {
                            state.visual_remember = *checked;
                        }
                        cx.notify();
                    });
                })
        };
        let pick = |where_: VisualWhere, figure: Option<bool>, skip: bool| {
            let remember = !skip && mode.fixed.is_none() && form.visual_remember;
            submit(&self.target, state, move |session_id, id| ClientMessage::VisualModeAnswer {
                session_id,
                id,
                r#where: where_.clone(),
                remember,
                figure,
                skipped: skip.then_some(LiteralBool::<true>),
            })
        };
        let mut actions = footer(p)
            .justify_end()
            .child(self.button("skip-visual-mode", "Reply in chat", enabled).ghost().on_click(
                pick(mode.fixed.clone().unwrap_or(VisualWhere::Here), None, true),
            ));
        if let Some(where_) = &mode.fixed {
            actions = actions
                .child(self.button("visual-without-figure", "Without figure", enabled)
                    .on_click(pick(where_.clone(), Some(false), false)))
                .child(self.button("visual-with-figure", "With 3D figure", enabled).primary()
                    .on_click(pick(where_.clone(), Some(true), false)));
        } else {
            let figure = figure_available.then_some(form.visual_figure);
            actions = actions
                .child(self.button("visual-here", "Build it here", enabled)
                    .on_click(pick(VisualWhere::Here, figure, false)))
                .child(self.button("visual-background", "Build in background", enabled).primary()
                    .on_click(pick(VisualWhere::Background, figure, false)));
        }

        div()
            .text_size(px(18. * self.scale.multiplier()))
            .child(section(p)
                .child(question)
                .child(muted(p, description))
                .when(mode.fixed.is_none() && figure_available, |el| {
                    el.child(toggle("visual-figure", tr("Use an isometric 3D figure"), form.visual_figure, true))
                })
                .when(mode.fixed.is_none(), |el| {
                    el.child(toggle("visual-remember", tr("Remember my choice"), form.visual_remember, false))
                }))
            .child(actions)
            .into_any_element()
    }

    fn feedback_body(
        &self,
        body: Div,
        enabled: bool,
        state: &Entity<FormState>,
        cx: &App,
        label: &'static str,
    ) -> AnyElement {
        let p = self.p;
        let form = state.read(cx);
        let feedback = form
            .extra
            .as_ref()
            .map(|input| {
                input
                    .read(cx)
                    .value()
                    .trim()
                    .chars()
                    .take(2000)
                    .collect::<String>()
            })
            .filter(|text| !text.is_empty());
        let reply = feedback.map(|feedback| AskReply {
            feedback: Some(feedback),
            ..empty_reply()
        });
        let keyboard_target = self.target.clone();
        let keyboard_state = state.clone();
        let keyboard_reply = reply.clone();
        let denying = label == "Deny";
        let zone = zone_focus(&format!("feedback:{}", self.target.id), cx);
        {
            let (target, state, reply) = (self.target.clone(), state.clone(), reply.clone());
            let accepts: fn(&gpui::Keystroke) -> bool = if denying { |key| !key.modifiers.shift } else { ctrl_enter };
            key_zone(format!("feedback:{}", self.target.id), &zone, accepts, move |_, cx| {
                if enabled {
                    let reply = reply.clone();
                    submit_now(&target, &state, |session_id, id| ClientMessage::PermissionAnswer {
                        session_id,
                        id,
                        allow: false,
                        reply,
                    }, cx);
                }
            });
        }
        body.children(form.extra.as_ref().map(|note| {
            section(p)
                .id("permission-feedback")
                .track_focus(&zone)
                .capture_key_down(move |event, _, cx| match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        keyboard_state.update(cx, |state, cx| {
                            state.feedback = false;
                            cx.notify();
                        });
                    }
                    "enter"
                        if enabled
                            && !event.is_held
                            && if denying {
                                !event.keystroke.modifiers.shift
                            } else {
                                event.keystroke.modifiers.control
                                    || event.keystroke.modifiers.platform
                            } =>
                    {
                        cx.stop_propagation();
                        submit_now(
                            &keyboard_target,
                            &keyboard_state,
                            |session_id, id| ClientMessage::PermissionAnswer {
                                session_id,
                                id,
                                allow: false,
                                reply: keyboard_reply.clone(),
                            },
                            cx,
                        );
                    }
                    _ => {}
                })
                .child(
                    Textarea::new(note)
                        .with_size(Size::Size(px(18. * self.scale.multiplier() / 0.875)))
                        .aria_label(if denying {
                            tr("Reason for denying")
                        } else {
                            tr("What should change in the plan?")
                        })
                        .disabled(!enabled),
                )
        }))
        .child(
            footer(p)
                .justify_end()
                .child(
                    self.button("cancel-feedback", "Cancel", enabled)
                        .ghost()
                        .on_click(toggle_feedback(state, false)),
                )
                .child(
                    self.button("send-feedback", label, enabled)
                        .primary()
                        .on_click(permission(&self.target, state, false, reply)),
                ),
        )
        .into_any_element()
    }

    fn round_body(
        &self,
        spec: &RoundSpec,
        enabled: bool,
        state: &Entity<FormState>,
        layout: Entity<bool>,
        cx: &App,
    ) -> AnyElement {
        let p = self.p;
        let form = state.read(cx);
        let mut picks = Vec::new();
        let mut recommendations = Vec::new();
        let mut needs_number = false;
        let wide = *layout.read(cx);
        let questions = div()
            .w_full()
            .flex()
            .when(wide, |el| el.flex_wrap())
            .when(!wide, |el| el.flex_col())
            .children(
                spec.questions
                    .iter()
                    .enumerate()
                    .map(|(i, q)| {
                        let choice = matches!(
                            q.kind.as_ref(),
                            None | Some(RoundKind::Choice | RoundKind::Unknown(_))
                        );
                        let option = choice
                            .then(|| {
                                form.picks
                                    .range((i, 0)..=(i, usize::MAX))
                                    .next()
                                    .map(|(_, j)| *j)
                            })
                            .flatten();
                        let note = if choice {
                            form.notes[i].read(cx).value()
                        } else {
                            form.entries[i].read(cx).value()
                        };
                        let note = note.trim().to_owned();
                        let invalid = q.kind == Some(RoundKind::Number)
                            && !note.is_empty()
                            && !note.parse::<f64>().is_ok_and(f64::is_finite);
                        needs_number |= invalid;
                        picks.push(RoundPick {
                            option: option.map(|j| j as f64),
                            note: note.clone(),
                        });
                        let recommendation = q
                            .recommended
                            .filter(|n| *n >= 0. && n.fract() == 0.)
                            .map(|n| n as usize)
                            .filter(|index| *index < q.options.len());
                        let suggestion = q
                            .suggested
                            .clone()
                            .filter(|value| !choice && !value.is_empty());
                        if recommendation.is_some() || suggestion.is_some() {
                            recommendations.push((i, recommendation, suggestion.clone()));
                        }
                        let clear_state = state.clone();
                        let clearable = enabled
                            && if choice {
                                option.is_some()
                            } else {
                                !note.is_empty()
                            };
                        let body = px(18. * self.scale.multiplier());
                        let heading = div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pt(px(12.))
                            .pr(px(10.))
                            .pb(px(4.))
                            .pl(px(14.))
                            .child(tag(p, (i + 1).to_string(), "neutral"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(body)
                                    .font_weight(FontWeight::BOLD)
                                    .child(gpui_base::SelectableText::new(("round-title", i), q.title.clone())),
                            )
                            .child(
                                Button::new(("clear", i)).small().cursor_pointer()
                                .icon(IconName::Close).accessibility_label(tr("Clear")).tooltip(tr("Clear"))
                                .disabled(!clearable)
                                .when(!clearable, |button| button.opacity(0.))
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    clear_state.update(cx, |s, cx| {
                                        if choice {
                                            s.picks.retain(|(n, _)| *n != i);
                                        } else {
                                            s.entries[i].update(cx, |entry, cx| {
                                                entry.set_value("", window, cx);
                                            });
                                        }
                                        cx.notify();
                                    });
                                }),
                            );
                        section(p)
                            .p_0()
                            .gap_0()
                            .when(wide, |section| {
                                section
                                    .w(relative(0.5))
                                    .min_w_0()
                                    .when(i % 2 == 0, |section| section.border_r_1())
                            })
                            .child(heading)
                            .when(!q.setup.is_empty(), |el| {
                                el.child(muted(p, q.setup.clone())
                                    .text_size(self.scale.reading_size(TypeRole::Ui)).px(px(14.)).pb(px(6.)))
                            })
                            .when(choice, |el| {
                                el.children(q.options.iter().enumerate().map(|(j, option_spec)| {
                                    let selected = option == Some(j);
                                    let recommended = recommendation == Some(j);
                                    let state = state.clone();
                                    let pick = std::rc::Rc::new(move |cx: &mut App| {
                                        state.update(cx, |s, cx| {
                                            let was_selected = s.picks.remove(&(i, j));
                                            s.picks.retain(|(n, _)| *n != i);
                                            if !was_selected {
                                                s.picks.insert((i, j));
                                            }
                                            cx.notify();
                                        });
                                    });
                                    let radio_pick = pick.clone();
                                    let radio = Radio::new(("round-option", j))
                                        .label(option_spec.label.clone())
                                        .text_size(body)
                                        .checked(selected)
                                        .disabled(!enabled)
                                        .on_change(move |_, _, cx| {
                                            // The enclosing row also gets this click; toggle once.
                                            cx.stop_propagation();
                                            radio_pick(cx);
                                        });
                                    // The web's `label.co` (styles.css:1267-1269): the whole row picks, with pointer and hover.
                                    div()
                                        .id(SharedString::from(format!("round-row-{i}-{j}")))
                                        .relative()
                                        .cursor_pointer()
                                        .hover(|el| el.bg(color(p, "--surface2", p.soft)))
                                        .when(enabled, |el| el.on_click(move |_, _, cx| pick(cx)))
                                        .px(px(14.))
                                        .py(px(10.))
                                        .when(j > 0, |el| el.border_t_1().border_color(p.soft))
                                        .text_size(body)
                                        .pt(px(12.))
                                        .pb(px(13.))
                                        .font_weight(FontWeight::BOLD)
                                        .when(recommended, |el| el.child(
                                            div().absolute().left_0().top_0().bottom_0().w(px(2.))
                                                .bg(color(p, "--coral-soft", p.accent)),
                                        ))
                                        .child(div().flex().items_center().flex_wrap().gap(px(8.))
                                            .child(radio)
                                            .when(recommended, |el| el.child(recommendation_badge(p, self.scale))))
                                        .when(
                                            (recommended && !q.why.is_empty()) || !option_spec.description.is_empty(),
                                            |el| {
                                                el.child(
                                                    div()
                                                        .pl(px(24.))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .flex()
                                                        .flex_col()
                                                        .when(
                                                            !option_spec.description.is_empty(),
                                                            |el| {
                                                                el.child(muted(
                                                                    p,
                                                                    option_spec.description.clone(),
                                                                ).text_size(self.scale.reading_size(TypeRole::Ui)))
                                                            },
                                                        )
                                                        .when(
                                                            recommended && !q.why.is_empty(),
                                                            |el| {
                                                                el.child(
                                                                    muted(p, q.why.clone())
                                                                        .text_size(self.scale.reading_size(TypeRole::Ui))
                                                                        .text_color(p.accent_text),
                                                                )
                                                            },
                                                        ),
                                                )
                                            },
                                        )
                                }))
                                .child(
                                    div().pt(px(2.)).pr(px(14.)).pb(px(12.)).pl(px(39.)).child(
                                        UnderlinedNote {
                                            palette: p, note: form.notes[i].clone(),
                                            label: trf("Note for {name}", &[("name", &q.title)]).into(), enabled, scale: self.scale,
                                        },
                                    ),
                                )
                            })
                            .when(!choice, |el| {
                                // The web's `.rnd-n.rnd-v`: the field sits under the title, inset like the choice notes.
                                el.child(div().flex().flex_col().pt(px(6.)).pr(px(14.)).pb(px(12.)).pl(px(39.))
                                .child(
                                    Input::new(&form.entries[i])
                                        .with_size(Size::Size(body / 0.875))
                                        .aria_label(q.title.clone())
                                        .when(q.kind == Some(RoundKind::Path), |input| {
                                            input.font_family(crate::theme::CODE_FONT)
                                        })
                                        .disabled(!enabled)
                                        .w_full(),
                                )
                                .when(invalid, |el| {
                                    el.child(muted(p, tr("Enter a number")).mt(px(4.)).text_color(p.red))
                                })
                                .children(suggestion.map(
                                    |suggested| {
                                        let state = state.clone();
                                        let value = suggested.clone();
                                        div()
                                            .mt(px(6.))
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_x(px(8.))
                                            .gap_y(px(2.))
                                            .child(
                                                self.button(
                                                    ("suggestion", i),
                                                    "Use suggestion",
                                                    enabled && note != suggested,
                                                )
                                                .small()
                                                .ghost()
                                                .on_click(move |_, window, cx| {
                                                    state.update(cx, |state, cx| {
                                                        state.entries[i].update(cx, |entry, cx| {
                                                            entry.set_value(
                                                                value.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                        cx.notify();
                                                    });
                                                }),
                                            )
                                            .child(
                                                muted(p, suggested).when(
                                                    q.kind == Some(RoundKind::Path),
                                                    |hint| {
                                                        hint.font_family(crate::theme::CODE_FONT)
                                                    },
                                                ),
                                            )
                                            .when(!q.why.is_empty(), |el| {
                                                el.child(muted(p, q.why.clone()).w_full().text_color(p.accent_text))
                                            })
                                    },
                                )))
                            })
                    })
                    .collect::<Vec<_>>(),
            );
        let extra = form
            .extra
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let total = spec.questions.len();
        let answered = picks
            .iter()
            .filter(|p| p.option.is_some() || !p.note.is_empty())
            .count();
        let all = !recommendations.is_empty()
            && recommendations.iter().all(|(i, option, suggested)| {
                suggested.as_ref().map_or_else(
                    || option.map(|j| j as f64) == picks[*i].option,
                    |value| picks[*i].note == *value,
                )
            });
        let can_send = enabled && !needs_number;
        let answer = move |session_id, id| ClientMessage::RoundAnswer {
            session_id,
            id,
            answers: picks.clone(),
            extra: (!extra.is_empty()).then(|| extra.clone()),
        };
        let keyboard_target = self.target.clone();
        let keyboard_state = state.clone();
        let keyboard_answer = answer.clone();
        let zone = zone_focus(&format!("round:{}", self.target.id), cx);
        {
            let (target, state, answer) = (self.target.clone(), state.clone(), answer.clone());
            key_zone(format!("round:{}", self.target.id), &zone, ctrl_enter, move |_, cx| {
                if can_send {
                    submit_now(&target, &state, &answer, cx);
                }
            });
        }
        let textarea_focus: Vec<_> = form
            .notes
            .iter()
            .chain(form.extra.iter())
            .map(|notes| notes.read(cx).focus_handle(cx))
            .collect();
        let actions = footer(p)
            .justify_end()
            .pl(px(14.))
            .pr(px(10.))
            .py(px(8.))
            .text_size(self.scale.reading_size(TypeRole::Meta))
            .child(div().text_color(p.muted).child(trf("{answered} of {total} answered", &[("answered", &answered), ("total", &total)])).mr_auto())
            .child(
                self.button("skip-round", "Reply in chat", enabled)
                    .ghost()
                    .text_color(p.muted)
                    .on_click(submit(&self.target, state, move |session_id, id| {
                        ClientMessage::RoundAnswer {
                            session_id,
                            id,
                            answers: vec![
                                RoundPick {
                                    option: None,
                                    note: String::new()
                                };
                                total
                            ],
                            extra: None,
                        }
                    })),
            )
            .when(!recommendations.is_empty(), |el| {
                let state = state.clone();
                el.child(
                    self.button(
                        "all-recommendations",
                        if all {
                            "Recommendations accepted"
                        } else {
                            "Accept all recommendations"
                        },
                        enabled && !all,
                    )
                    .ghost()
                    .on_click(move |_, window, cx| {
                        state.update(cx, |s, cx| {
                            for (i, option, suggestion) in &recommendations {
                                if let Some(value) = suggestion {
                                    s.entries[*i].update(cx, |entry, cx| {
                                        entry.set_value(value.clone(), window, cx)
                                    });
                                } else if let Some(j) = option {
                                    s.picks.retain(|(n, _)| n != i);
                                    s.picks.insert((*i, *j));
                                }
                            }
                            cx.notify();
                        });
                    }),
                )
            })
            .child(
                self.button("send-round", "Send round", can_send)
                    // The web's `.go2`: `--fill` with `--on-fill` text, beige in the dark theme.
                    .custom(
                        gpui_component::button::ButtonCustomVariant::new(cx)
                            .color(p.fill)
                            .foreground(p.on_fill)
                            .hover(color(p, "--fill-hover", p.fill))
                            .active(color(p, "--fill-hover", p.fill)),
                    )
                    // Kit draws a custom variant at 20% strength; the latest pill sets the fill the same way.
                    .bg(p.fill)
                    .text_color(p.on_fill)
                    .when(!can_send, |button| button.opacity(0.5))
                    .child(
                        div()
                            .px(px(5.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(p.on_fill.opacity(0.3))
                            .font_family(CODE_FONT)
                            .text_size(self.scale.reading_size(TypeRole::Caption))
                            .child("Ctrl ↵"),
                    )
                    .on_click(submit(&self.target, state, answer)),
            );
        let wide_eligible = total > 1;
        div()
            .on_children_prepainted(move |bounds, window, cx| {
                let next = wide_eligible
                    && bounds
                        .first()
                        .is_some_and(|bounds| bounds.size.width >= px(860.));
                if next != *layout.read(cx) {
                    let layout = layout.clone();
                    window.on_next_frame(move |window, cx| update_measurement(&layout, next, window, cx));
                }
            })
            .id("round-body")
            .track_focus(&zone)
            .capture_key_down(move |event, window, cx| {
                let modifiers = event.keystroke.modifiers;
                if event.keystroke.key == "enter" && (modifiers.control || modifiers.platform) {
                    cx.stop_propagation();
                    if can_send && !event.is_held {
                        submit_now(&keyboard_target, &keyboard_state, &keyboard_answer, cx);
                    }
                } else if event.keystroke.key == "enter"
                    && !textarea_focus.iter().any(|focus| focus.is_focused(window))
                {
                    cx.stop_propagation();
                }
            })
            .child(questions)
            .children(form.extra.as_ref().map(|extra| {
                section(p).px(px(14.)).py(px(10.)).child(UnderlinedNote {
                    palette: p, note: extra.clone(), label: tr("Anything else").into(), enabled, scale: self.scale,
                })
            }))
            .child(actions)
            .into_any_element()
    }

    fn checklist_body(
        &self,
        spec: &ChecklistSpec,
        enabled: bool,
        state: &Entity<FormState>,
        cx: &App,
    ) -> AnyElement {
        let p = self.p;
        let form = state.read(cx);
        let ticked = form
            .picks
            .iter()
            .map(|(_, i)| *i as f64)
            .collect::<Vec<_>>();
        let note = form
            .extra
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let recs = spec
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| item.recommended.then_some(i))
            .collect::<Vec<_>>();
        let all = recs.iter().all(|i| form.picks.contains(&(0, *i)));
        let pending_attachment = (!self.partial && enabled).then(|| {
            let context = BlockContext {
                session_id: &self.target.session,
                palette: p,
                text_scale: self.scale,
                desktop: self.target.desktop.clone(),
                find: None,
            };
            draft_button(
                &context,
                checklist_text(
                    spec,
                    &ChecklistAnswer {
                        ticked: ticked.clone(),
                        note: note.clone(),
                    },
                ),
            )
        });
        let zone = zone_focus(&format!("checklist:{}", self.target.id), cx);
        {
            let (target, state, ticked, note) = (self.target.clone(), state.clone(), ticked.clone(), note.clone());
            key_zone(format!("checklist:{}", self.target.id), &zone, ctrl_enter, move |_, cx| {
                if enabled && (!ticked.is_empty() || !note.is_empty()) {
                    let (ticked, note) = (ticked.clone(), note.clone());
                    submit_now(&target, &state, |session_id, id| ClientMessage::ChecklistAnswer {
                        session_id,
                        id,
                        ticked,
                        note,
                    }, cx);
                }
            });
        }
        let actions = footer(p)
            .justify_end()
            .child(
                muted(
                    p,
                    trf("{n} of {total} ticked", &[("n", &ticked.len()), ("total", &spec.items.len())]),
                )
                .mr_auto(),
            )
            .child(
                self.button("skip-checklist", "Reply in chat", enabled)
                    .ghost()
                    .on_click(submit(&self.target, state, |session_id, id| {
                        ClientMessage::ChecklistAnswer {
                            session_id,
                            id,
                            ticked: vec![],
                            note: String::new(),
                        }
                    })),
            )
            .when(!recs.is_empty(), |el| {
                let state = state.clone();
                el.child(
                    self.button(
                        "recommended",
                        if all {
                            "Recommended ticked"
                        } else {
                            "Tick recommended"
                        },
                        enabled && !all,
                    )
                    .ghost()
                    .on_click(move |_, _, cx| {
                        state.update(cx, |s, cx| {
                            s.picks.extend(recs.iter().map(|i| (0, *i)));
                            cx.notify();
                        })
                    }),
                )
            })
            .child(
                self.button(
                    "send-checklist",
                    "Send",
                    enabled && (!ticked.is_empty() || !note.is_empty()),
                )
                .primary()
                .on_click(submit(&self.target, state, move |session_id, id| {
                    ClientMessage::ChecklistAnswer {
                        session_id,
                        id,
                        ticked: ticked.clone(),
                        note: note.clone(),
                    }
                })),
            );
        div()
            .track_focus(&zone)
            .children(pending_attachment.map(|button| {
                div()
                    .flex()
                    .justify_end()
                    .px(px(12.))
                    .py(px(4.))
                    .child(button)
            }))
            .child(
                section(p).children(spec.items.iter().enumerate().map(|(i, it)| {
                    let checked = form.picks.contains(&(0, i));
                    let state = state.clone();
                    let tick = std::rc::Rc::new(move |checked: bool, cx: &mut App| {
                        state.update(cx, |s, cx| {
                            if checked {
                                s.picks.insert((0, i));
                            } else {
                                s.picks.remove(&(0, i));
                            }
                            cx.notify();
                        })
                    });
                    let box_tick = tick.clone();
                    let toggle = Checkbox::new(("check", i))
                        .label(it.label.clone())
                        .text_size(px(18. * self.scale.multiplier()))
                        .checked(checked)
                        .disabled(!enabled)
                        .on_change(move |checked, _, cx| {
                            // The enclosing row also gets this click; toggle once.
                            cx.stop_propagation();
                            box_tick(*checked, cx);
                        });
                    // The web's `label.co` (styles.css:1267-1269): the whole row ticks, with pointer and hover; a disabled one has neither.
                    div()
                        .id(("check-row", i))
                        .when(enabled, |el| {
                            el.cursor_pointer()
                                .hover(|el| el.bg(color(p, "--surface2", p.soft)))
                                .on_click(move |_, _, cx| tick(!checked, cx))
                        })
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .child(div().flex().items_center().flex_wrap().gap(px(8.))
                            .child(toggle)
                            .when(it.recommended, |el| el.child(recommendation_badge(p, self.scale))))
                        .when(!it.note.is_empty(), |el| {
                            el.child(
                                div()
                                    .pl(px(24.))
                                    .child(muted(p, it.note.clone()).text_size(self.scale.reading_size(TypeRole::Ui))),
                            )
                        })
                })),
            )
            .children(form.extra.as_ref().map(|extra| {
                section(p).child(UnderlinedNote {
                    palette: p, note: extra.clone(), label: tr("Note").into(), enabled, scale: self.scale,
                })
            }))
            .child(actions)
            .into_any_element()
    }

    fn questions_body(
        &self,
        questions: &[Question],
        enabled: bool,
        state: &Entity<FormState>,
        cx: &App,
    ) -> AnyElement {
        let p = self.p;
        let form = state.read(cx);
        let mut values = BTreeMap::new();
        let size = px(18. * self.scale.multiplier());
        let body = div().text_size(size).children(
            questions
                .iter()
                .enumerate()
                .map(|(i, q)| {
                    let custom = form.entries[i].read(cx).value().trim().to_owned();
                    let mut labels = form
                        .picks
                        .range((i, 0)..=(i, usize::MAX))
                        .filter_map(|(_, j)| q.options.get(*j).map(|option| option.label.clone()))
                        .collect::<Vec<_>>();
                    if !custom.is_empty() {
                        if !q.multi_select {
                            labels.clear();
                        }
                        labels.push(custom);
                    }
                    values.insert(q.question.clone(), labels.join(", "));
                    section(p)
                        .id(("question-field", i))
                        .p_0()
                        .gap_0()
                        .child(
                            // Web `.aq .fh`: a long question wraps beside its chip instead of running off the card.
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .px(px(12.))
                                .py(px(7.))
                                .bg(color(p, "--surface2", p.soft))
                                .when(!q.header.is_empty(), |el| {
                                    el.child(div().flex_none().mt(px(2.)).px(px(6.)).rounded(px(5.))
                                        .bg(p.soft).text_color(p.muted).text_size(self.scale.reading_size(TypeRole::Caption))
                                        .child(q.header.clone()))
                                })
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(div().flex_1().min_w_0().child(q.question.clone())),
                        )
                        .children(q.options.iter().enumerate().map(|(j, option)| {
                            let nav = state.clone();
                            let state = state.clone();
                            let multi = q.multi_select;
                            let checked = form.picks.contains(&(i, j));
                            let toggle = std::rc::Rc::new(
                                move |checked: &bool, window: &mut Window, cx: &mut App| {
                                    state.update(cx, |s, cx| {
                                        if !multi {
                                            s.picks.retain(|(n, _)| *n != i);
                                            s.entries[i].update(cx, |entry, cx| {
                                                entry.set_value("", window, cx)
                                            });
                                        }
                                        if *checked {
                                            s.picks.insert((i, j));
                                        } else {
                                            s.picks.remove(&(i, j));
                                        }
                                        cx.notify();
                                    })
                                },
                            );
                            // The enclosing row also gets the control's click; toggle once.
                            let control_toggle = toggle.clone();
                            let on_control = move |checked: &bool, window: &mut Window, cx: &mut App| {
                                cx.stop_propagation();
                                control_toggle(checked, window, cx);
                            };
                            let control = if multi {
                                Checkbox::new(("question-option", j))
                                    .label(option.label.clone())
                                    .text_size(size)
                                    .checked(checked)
                                    .disabled(!enabled)
                                    .on_change(on_control)
                                    .into_any_element()
                            } else {
                                Radio::new(("question-option", j))
                                    .label(option.label.clone())
                                    .text_size(size)
                                    .checked(checked)
                                    .disabled(!enabled)
                                    .on_change(on_control)
                                    .into_any_element()
                            };
                            // Arrow keys walk a single-choice question like the web's native radio group.
                            let count = q.options.len();
                            // The web's `label.co` (styles.css:1267-1269): the whole row picks, with pointer and hover.
                            div()
                                .id(SharedString::from(format!("question-row-{i}-{j}")))
                                .px(px(14.))
                                .py(px(7.))
                                .cursor_pointer()
                                .hover(|el| el.bg(color(p, "--surface2", p.soft)))
                                .when(enabled, |el| {
                                    el.on_click(move |_, window, cx| {
                                        // A radio row only selects; a checkbox row flips.
                                        toggle(&!(multi && checked), window, cx)
                                    })
                                })
                                .when(!multi && enabled, |el| {
                                    el.on_key_down(move |event, window, cx| {
                                        let next = match event.keystroke.key.as_str() {
                                            "down" | "right" if j + 1 < count => j + 1,
                                            "up" | "left" if j > 0 => j - 1,
                                            _ => return,
                                        };
                                        cx.stop_propagation();
                                        nav.update(cx, |s, cx| {
                                            s.picks.retain(|(n, _)| *n != i);
                                            s.picks.insert((i, next));
                                            s.entries[i].update(cx, |entry, cx| {
                                                entry.set_value("", window, cx)
                                            });
                                            cx.notify();
                                        });
                                        if next > j {
                                            window.focus_next(cx);
                                        } else {
                                            window.focus_prev(cx);
                                        }
                                    })
                                })
                                .child(control)
                                .when(!option.description.is_empty(), |el| {
                                    el.child(muted(p, option.description.clone())
                                        .text_size(self.scale.reading_size(TypeRole::Ui)).pl(px(24.)))
                                })
                        }))
                        .child(div().px(px(14.)).py(px(7.)).child(
                            Input::new(&form.entries[i])
                                .with_size(Size::Size(size / 0.875))
                                .aria_label(trf("Other answer for {question}", &[("question", &q.question)]))
                                .disabled(!enabled)
                                .w_full(),
                        ))
                        .children(q.options.iter().enumerate().find_map(|(j, option)| {
                            option.preview.as_ref().filter(|text| !text.is_empty() && form.picks.contains(&(i, j)))
                        }).map(|preview| {
                            div().id("question-preview").mx(px(14.)).mb(px(12.))
                                .px(px(12.)).py(px(10.)).max_h(px(260.)).overflow_scroll()
                                .rounded(px(8.)).border_1().border_color(p.soft)
                                .bg(color(p, "--surface2", p.soft))
                                .font_family(CODE_FONT).text_size(self.scale.reading_size(TypeRole::Meta)).whitespace_nowrap()
                                .child(preview.clone())
                        }))
                })
                .collect::<Vec<_>>(),
        );
        let ready = !values.is_empty() && values.values().all(|value| !value.is_empty());
        let reply = AskReply {
            answers: Some(values),
            ..empty_reply()
        };
        let keyboard_target = self.target.clone();
        let keyboard_state = state.clone();
        let keyboard_reply = reply.clone();
        let zone = zone_focus(&format!("question:{}", self.target.id), cx);
        {
            let (target, state, reply) = (self.target.clone(), state.clone(), reply.clone());
            key_zone(format!("question:{}", self.target.id), &zone, |key| !key.modifiers.shift, move |_, cx| {
                if enabled && ready {
                    let reply = reply.clone();
                    submit_now(&target, &state, |session_id, id| ClientMessage::PermissionAnswer {
                        session_id,
                        id,
                        allow: true,
                        reply: Some(reply),
                    }, cx);
                }
            });
        }
        body.id("question-form")
            .track_focus(&zone)
            .capture_key_down(move |event, _, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.shift {
                    cx.stop_propagation();
                    if enabled && ready && !event.is_held {
                        submit_now(
                            &keyboard_target,
                            &keyboard_state,
                            |session_id, id| ClientMessage::PermissionAnswer {
                                session_id,
                                id,
                                allow: true,
                                reply: Some(keyboard_reply.clone()),
                            },
                            cx,
                        );
                    }
                }
            })
            .child(
                footer(p)
                    .justify_end()
                    .child(
                        self.button("skip", "Skip", enabled)
                            .ghost()
                            .on_click(permission(&self.target, state, false, None)),
                    )
                    .child(
                        self.button("answer", "Send", enabled && ready)
                            .primary()
                            .on_click(permission(&self.target, state, true, Some(reply))),
                    ),
            )
            .into_any_element()
    }

    fn plan_body(
        &self,
        plan: &str,
        enabled: bool,
        state: &Entity<FormState>,
        cx: &App,
    ) -> AnyElement {
        let p = self.p;
        let form = state.read(cx);
        let body = div().text_size(px(18. * self.scale.multiplier())).child(section(p).child(if plan.trim().is_empty() {
            muted(p, tr("The plan text did not come through.")).into_any_element()
        } else {
            crate::conversation::markdown_view("plan-text", plan.to_owned(), p, self.scale.multiplier()).into_any_element()
        }));
        if form.feedback {
            self.feedback_body(body, enabled, state, cx, tr("Send back"))
        } else {
            let reply = AskReply {
                mode: form.mode.clone(),
                ..empty_reply()
            };
            body.child(
                footer(p)
                    .justify_end()
                    .child(
                        self.button("plan-feedback", "Keep planning", enabled)
                            .ghost()
                            .mr_auto()
                            .on_click(toggle_feedback(state, true)),
                    )
                    .child(muted(p, tr("Then")))
                    .children(
                        PLAN_MODES
                            .into_iter()
                            .enumerate()
                            .map(|(i, (mode, label))| {
                                let state = state.clone();
                                self.button(("plan-mode", i), tr(label), enabled)
                                    .when(form.mode.as_ref() != Some(&mode), |b| b.ghost())
                                    .on_click(move |_, _, cx| {
                                        state.update(cx, |s, cx| {
                                            s.mode = Some(mode.clone());
                                            cx.notify();
                                        })
                                    })
                            }),
                    )
                    .child(
                        self.button("approve", "Approve", enabled)
                            .primary()
                            .on_click(permission(&self.target, state, true, Some(reply))),
                    ),
            )
            .into_any_element()
        }
    }
}
