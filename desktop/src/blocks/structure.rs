use crate::i18n::{tr, trf};
use super::*;
use crate::theme::CODE_FONT;
use crate::theme::block_motion::duration::{CHECKLIST_CHECK, CHECKLIST_ITEM, CHECKLIST_TALLY};
use gpui::{Element, FontWeight, GlobalElementId, InspectorElementId, LayoutId, RenderOnce, ScrollHandle, SharedString, Window, img, point};
use gpui_base::SelectableText;
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use std::{cell::OnceCell, collections::{BTreeMap, BTreeSet, HashSet}, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum State {
    Done,
    Current,
    Next,
    Blocked,
}

fn state(value: Option<&Value>) -> Option<State> {
    let value = value?;
    let normalized = value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string());
    match normalized.trim().to_ascii_lowercase().as_str() {
        "done" | "complete" | "completed" | "finished" | "shipped" | "ok" | "yes" | "true"
        | "past" => Some(State::Done),
        "now" | "current" | "active" | "doing" | "in progress" | "in_progress" | "wip" => {
            Some(State::Current)
        }
        "next" | "todo" | "planned" | "upcoming" | "pending" | "future" | "no" | "false"
        | "open" => Some(State::Next),
        "blocked" | "stuck" | "waiting" | "failed" => Some(State::Blocked),
        _ => None,
    }
}

pub(super) fn topic(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let title = diagnostic.checked(string(
        data,
        &["title", "topic", "heading", "name", "text", "label"],
    ), format_args!("title: Expected text"))?;
    if title.trim().is_empty() {
        return diagnostic.checked(None, format_args!("title: Expected nonempty text"));
    }
    Some(
        div()
            .id("topic")
            .role(Role::Heading)
            .aria_label(title.clone())
            .pt(px(12.))
            .pb(px(3.))
            .text_size(ctx.text_scale.reading_size(crate::theme::TypeRole::Heading))
            .font_weight(FontWeight::SEMIBOLD)
            .child(SelectableText::new("topic-title", title))
            .into_any_element(),
    )
}

pub(super) fn callout(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let title = diagnostic.checked(optional(data.get("title"), text), format_args!("title: Expected text"))?
        .filter(|s| !s.is_empty());
    let raw_body = field(data, &["body", "text", "message", "content", "detail", "description"]);
    let body = diagnostic.checked(
        optional(raw_body, |value| {
            if let Some(list) = value.as_array() {
                list.iter()
                    .map(text)
                    .collect::<Option<Vec<_>>>()
                    .map(|lines| lines.join("\n"))
            } else {
                text(value)
            }
        }),
        format_args!("body: Expected text or an array of text"),
    )?;
    let body_is_empty = body.as_ref().is_none_or(String::is_empty);
    if title.is_none()
        && body_is_empty
        && !raw_body.is_some_and(Value::is_array)
    {
        return diagnostic.checked(None, format_args!("body: Expected nonempty text or a title"));
    }
    let p = ctx.palette;
    let (label, icon, tint, bg) = match string(data, &["tone", "kind", "variant", "level"])
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "tip" | "hint" | "success" | "good" => {
            (tr("Tip"), IconName::Star, tone(p, "good").0, tone(p, "good").1)
        }
        "warning" | "warn" | "caution" | "important" => {
            (tr("Warning"), IconName::TriangleAlert, p.amber, p.amber_bg)
        }
        "risk" | "danger" | "error" | "critical" | "bad" => {
            (tr("Risk"), IconName::CircleAlert, p.red, tone(p, "bad").1)
        }
        _ => (
            tr("Note"),
            IconName::Info,
            p.muted,
            color(p, "--surface2", p.soft),
        ),
    };
    Some(card(
        data,
        ctx,
        label,
        640.,
        div()
            .flex()
            .w_full()
            .gap(px(10.))
            .pl(px(14.))
            .pr(px(18.))
            .py(px(12.))
            .bg(bg)
            .child(
                div()
                    .w(px(20.))
                    .flex_shrink_0()
                    .text_color(tint)
                    .child(Icon::new(icon).small()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .whitespace_normal()
                    .children(title.map(|title| {
                        div().font_weight(FontWeight::SEMIBOLD).child(inline_text(p, "callout-title", title))
                    }))
                    .children(body.iter().flat_map(|body| {
                        body.lines()
                            .filter(|line| !line.trim().is_empty())
                            .enumerate()
                            .map(|(i, line)| inline_text(p, ("callout-line", i), line.to_owned()))
                    })),
            ),
    ))
}

struct Entry {
    label: String,
    note: Option<String>,
    date: Option<String>,
    state: Option<State>,
}

fn entries(
    data: &Value,
    diagnostic: &VisualDiagnostic,
    keys: &[&str],
    max: usize,
    label: &[&str],
    note: &[&str],
    checklist: bool,
    dated: bool,
) -> Option<Vec<Entry>> {
    diagnostic.checked(list(data, keys, 1, max), format_args!("items: Expected 1 to {max} entries"))?
        .iter()
        .enumerate()
        .map(|(i, item)| {
            if let Some(label) = text(item) {
                return Some(Entry {
                    label,
                    note: None,
                    date: None,
                    state: None,
                });
            }
            let label = diagnostic.checked(string(item, label), format_args!("items.{i}.{}: Expected text", label[0]))?;
            let note = diagnostic.checked(optional(field(item, note), text), format_args!("items.{i}.{}: Expected text", note[0]))?;
            let date = if dated {
                diagnostic.checked(optional(field(item, &["date", "when", "time", "at"]), text),
                    format_args!("items.{i}.date: Expected text"))?
            } else {
                None
            };
            let parsed = state(field(item, &["state", "status"]));
            let state = if checklist {
                let marked = diagnostic.checked(optional(item.get("done"), |v| {
                    Some(match v {
                        Value::Bool(v) => *v,
                        Value::Number(v) => v.as_f64() == Some(1.),
                        Value::String(v) => matches!(
                            v.trim().to_ascii_lowercase().as_str(),
                            "true" | "yes" | "done" | "x" | "1"
                        ),
                        _ => return None,
                    })
                }), format_args!("items.{i}.done: Expected a status value"))?
                .unwrap_or(false);
                Some(match parsed {
                    Some(State::Blocked) => State::Blocked,
                    Some(State::Done) => State::Done,
                    _ if marked => State::Done,
                    _ => State::Next,
                })
            } else {
                parsed
            };
            Some(Entry {
                label,
                note,
                date,
                state,
            })
        })
        .collect()
}

fn sequence_row(
    entry: Entry,
    index: usize,
    number: bool,
    p: Palette,
    linked: bool,
) -> impl IntoElement {
    let (status, glyph, color, bg) = match entry.state {
        Some(State::Done) => (tr("Done"), "✓".into(), tone(p, "good").0, tone(p, "good").1),
        Some(State::Blocked) => (tr("Blocked"), "−".into(), p.amber, p.amber_bg),
        Some(State::Current) => (
            tr("Current"),
            if number {
                (index + 1).to_string()
            } else {
                "●".into()
            },
            p.accent_text,
            p.selection,
        ),
        Some(State::Next) | None => (
            tr("Upcoming"),
            if number {
                (index + 1).to_string()
            } else {
                "·".into()
            },
            p.muted,
            p.soft,
        ),
    };
    div()
        .id(index)
        .role(Role::ListItem)
        .aria_label(format!("{status}: {}", entry.label))
        .flex()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .w(px(24.))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .size(px(22.))
                        .bg(bg)
                        .text_color(color)
                        .text_size(px(13.))
                        .child(glyph),
                )
                .when(linked, |el| {
                    el.child(div().flex_1().w(px(1.)).bg(p.line2).min_h(px(10.)))
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pb(px(10.))
                .children(entry.date.map(|date| muted(p, date)))
                .child(div().font_weight(FontWeight::MEDIUM).child(entry.label))
                .children(entry.note.map(|note| muted(p, note))),
        )
}

pub(super) fn timeline(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let items = entries(
        data,
        diagnostic,
        &["items", "events"],
        24,
        &["title", "event", "label", "name", "text"],
        &["detail", "description", "desc", "details", "body", "note"],
        false,
        true,
    )?;
    let p = ctx.palette;
    let date_width = items
        .iter()
        .filter_map(|item| item.date.as_ref())
        .map(|date| date.chars().count())
        .max()
        .unwrap_or(0);
    let date_width = if date_width == 0 {
        px(0.)
    } else {
        px((date_width as f32 * 7. + 4.).min(132.))
    };
    let rows = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let (fill, border, halo) = match item.state {
                Some(State::Done) => (p.ink, p.ink, None),
                Some(State::Current) => (p.accent, p.accent, Some(p.selection)),
                Some(State::Blocked) => (p.red, p.red, Some(tone(p, "bad").1)),
                Some(State::Next) => (p.surface, color(p, "--dot", p.line2), None),
                _ => (p.surface, p.muted, None),
            };
            let active = item.state == Some(State::Current);
            let next = items.get(index + 1);
            div()
                .id(index)
                .role(Role::ListItem)
                .aria_label(entry_label(item))
                .flex()
                .gap(px(if date_width > px(0.) { 12. } else { 4. }))
                .when(date_width > px(0.), |el| {
                    el.child(
                        muted_copy(p, ("timeline-date", index), item.date.clone().unwrap_or_default())
                            .w(date_width)
                            .flex_shrink_0()
                            .text_right()
                            .text_size(ctx.text_scale.reading_size(crate::theme::TypeRole::Meta))
                            .line_height(px(20.)),
                    )
                })
                .child(
                    div()
                        .relative()
                        .w(px(12.))
                        .flex_shrink_0()
                        .children(next.map(|next| {
                            div()
                                .absolute()
                                .top(px(10.))
                                .bottom(px(-10.))
                                .left(px(5.))
                                .w(px(2.))
                                .bg(
                                    if matches!(next.state, Some(State::Done | State::Current)) {
                                        color(p, "--decor", p.line2)
                                    } else {
                                        p.line
                                    },
                                )
                        }))
                        .children(halo.map(|halo| {
                            div()
                                .absolute()
                                .size(px(18.))
                                .top(px(1.))
                                .left(px(-3.))
                                .rounded_full()
                                .bg(halo)
                        }))
                        .child(
                            div()
                                .absolute()
                                .size(px(10.))
                                .top(px(5.))
                                .left(px(1.))
                                .rounded_full()
                                .border_2()
                                .border_color(border)
                                .bg(fill),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .pb(px(if item.note.is_some() { 14. } else { 12. }))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(7.))
                                .line_height(px(20.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(inline_text(p, ("timeline-label", index), item.label.clone())),
                                )
                                .when(active, |el| el.child(tag(p, tr("Now"), "warning"))),
                        )
                        .children(item.note.clone().map(|note| {
                            muted_inline(p, ("timeline-note", index), note)
                                .text_size(ctx.text_scale.reading_size(crate::theme::TypeRole::Meta))
                        })),
                )
        })
        .collect::<Vec<_>>();
    Some(card(
        data,
        ctx,
        tr("Timeline"),
        600.,
        div()
            .id("timeline-items")
            .role(Role::List)
            .px(px(16.))
            .pt(px(14.))
            .pb(px(2.))
            .children(rows),
    ))
}

pub(super) fn steps(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let mut items = entries(
        data,
        diagnostic,
        &["items", "steps"],
        12,
        &["title", "label", "name", "text", "step"],
        &["detail", "description", "desc", "details", "body", "note"],
        false,
        false,
    )?;
    let current = diagnostic.checked(optional(field(data, &["current", "active", "now"]), text),
        format_args!("current: Expected a step number or label"))?;
    if items.iter().all(|item| item.state.is_none())
        && let Some(current) = current
    {
        let numeric = field(data, &["current", "active", "now"]).and_then(Value::as_f64);
        let digits =
            !current.trim().is_empty() && current.trim().bytes().all(|b| b.is_ascii_digit());
        let index = if numeric.is_some() || digits {
            numeric
                .or_else(|| current.trim().parse().ok())
                .filter(|n| *n >= 1. && n.fract() == 0.)
                .map(|n| n as usize - 1)
        } else {
            items.iter().position(|item| item.label == current)
        };
        if let Some(index) = index.filter(|i| *i < items.len()) {
            for (i, item) in items.iter_mut().enumerate() {
                item.state = Some(match i.cmp(&index) {
                    std::cmp::Ordering::Less => State::Done,
                    std::cmp::Ordering::Equal => State::Current,
                    std::cmp::Ordering::Greater => State::Next,
                });
            }
        }
    }
    // Long titles or details squeeze into unreadable columns, so those steps stay vertical (web `WORDY_*`).
    let wordy = items.iter().any(|item| {
        item.label.chars().count() > 32 || item.note.as_ref().is_some_and(|note| note.chars().count() > 64)
    });
    let width = match items.len() {
        _ if wordy => 560.,
        2 => 440.,
        3 => 560.,
        4 => 690.,
        5 => 800.,
        _ => 560.,
    };
    Some(card(
        data,
        ctx,
        tr("Steps"),
        width,
        StepsBody {
            items,
            wordy,
            palette: ctx.palette,
            text_scale: ctx.text_scale,
            occurrence: ctx.motion.as_ref().map(|motion| motion.key.clone()),
        },
    ))
}

fn entry_label(item: &Entry) -> String {
    let state = match item.state {
        Some(State::Done) => tr("Done"),
        Some(State::Current) => tr("Current"),
        Some(State::Next) => tr("Upcoming"),
        Some(State::Blocked) => tr("Blocked"),
        None => return item.label.clone(),
    };
    format!("{}, {state}", item.label)
}

#[derive(IntoElement)]
struct StepsBody {
    items: Vec<Entry>,
    wordy: bool,
    palette: Palette,
    text_scale: crate::theme::TextScale,
    occurrence: Option<ElementId>,
}

impl RenderOnce for StepsBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let count = self.items.len();
        let wordy = self.wordy;
        let state = occurrence_state(window, cx, "steps-layout", self.occurrence, || false);
        let horizontal = *state.read(cx);
        div()
            .on_children_prepainted(move |bounds, window, cx| {
                let next = !wordy
                    && (2..=5).contains(&count)
                    && bounds
                        .first()
                        .is_some_and(|b| b.size.width >= px(count as f32 * 140.));
                if next != *state.read(cx) {
                    let state = state.clone();
                    window.on_next_frame(move |window, cx| update_measurement(&state, next, window, cx));
                }
            })
            .px(px(16.))
            .pt(px(16.))
            .pb(px(2.))
            .child(
                div()
                    .id("steps-list")
                    .role(Role::List)
                    .w_full()
                    .flex()
                    .when(!horizontal, |el| el.flex_col())
                    .children(self.items.iter().enumerate().map(|(index, item)| {
                        let (bg, fg, border) = match item.state {
                            Some(State::Done) => (p.fill, p.on_fill, p.fill),
                            Some(State::Current) => (
                                color(p, "--accent-solid", p.accent),
                                color(p, "--on-accent", p.on_fill),
                                p.accent,
                            ),
                            Some(State::Next) => (p.surface, p.muted, p.line),
                            Some(State::Blocked) => (tone(p, "bad").1, p.red, tone(p, "bad").1),
                            _ => (p.soft, p.ink, p.soft),
                        };
                        let marker = div()
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .text_color(fg)
                            .text_size(self.text_scale.reading_size(TypeRole::Caption))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(item.state == Some(State::Current), |el| {
                                el.shadow(vec![gpui::BoxShadow {
                                    color: p.selection,
                                    offset: gpui::point(px(0.), px(0.)),
                                    blur_radius: px(0.),
                                    spread_radius: px(4.),
                                    inset: false,
                                }])
                            })
                            .child(if item.state == Some(State::Done) {
                                "✓".into()
                            } else {
                                (index + 1).to_string()
                            });
                        let rail = div()
                            .flex()
                            .gap(px(if horizontal { 8. } else { 3. }))
                            .when(horizontal, |el| el.items_center().mb(px(10.)))
                            .when(!horizontal, |el| el.flex_col().items_center().pb(px(3.)))
                            .child(marker)
                            .children(self.items.get(index + 1).map(|next| {
                                div()
                                    .flex_1()
                                    .rounded(px(1.))
                                    .bg(
                                        if matches!(next.state, Some(State::Done | State::Current))
                                        {
                                            color(p, "--decor", p.line2)
                                        } else {
                                            p.line
                                        },
                                    )
                                    .when(horizontal, |el| el.h(px(2.)).mr(px(8.)))
                                    .when(!horizontal, |el| el.w(px(2.)))
                            }));
                        div()
                            .id(index)
                            .role(Role::ListItem)
                            .aria_label(trf("Step {n}. {name}", &[("n", &(index + 1)), ("name", &entry_label(item))]))
                            .flex()
                            .min_w_0()
                            .when(horizontal, |el| el.flex_1().flex_col())
                            .when(!horizontal, |el| el.gap(px(12.)))
                            .child(rail)
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .pb(px(14.))
                                    .when(horizontal, |el| el.pr(px(16.)))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .when(item.state == Some(State::Next), |el| {
                                                el.text_color(p.muted)
                                            })
                                            .child(SelectableText::new(("step-title", index), item.label.clone())),
                                    )
                                    .children(item.note.clone().map(|note| {
                                        muted_inline(p, ("step-detail", index), note)
                                            .text_size(self.text_scale.reading_size(crate::theme::TypeRole::Meta))
                                            .line_height(px(17.4 * self.text_scale.multiplier()))
                                    })),
                            )
                    })),
            )
    }
}

pub(super) fn checklist(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let items = entries(
        data,
        diagnostic,
        &["items", "checks", "tasks"],
        30,
        &["text", "title", "label", "name", "item", "task"],
        &["note", "detail", "description", "reason", "why"],
        true,
        false,
    )?;
    let done = items
        .iter()
        .filter(|it| it.state == Some(State::Done))
        .count();
    let blocked = items
        .iter()
        .filter(|it| it.state == Some(State::Blocked))
        .count();
    let len = items.len();
    let p = ctx.palette;
    let motion = ctx.motion.as_ref().map(|motion| motion.progress.clone()).unwrap_or_default();
    let stagger = (420. / len.max(1) as f32).min(55.);
    let span = ((len - 1) as f32 * stagger + 260.).max(360.);
    // Full screen keeps the web's `.ub-cl` size: its widest line, notes included, between 320 and 560 px.
    let width = items
        .iter()
        .map(|item| {
            let note = item.note.as_ref().map_or(0, |note| note.chars().count() * 12 / 13);
            item.label.chars().count().max(note)
        })
        .max()
        .unwrap_or(0);
    let width = (64. + width as f32 * 6.6).clamp(320., 560.);
    // Short lines pair up in two columns on a wide card, with the web's limits (checklist.tsx PAIR_*).
    let pair = len >= 4
        && items.iter().all(|item| {
            item.label.chars().count() <= 90 && item.note.as_ref().map_or(0, |note| note.chars().count()) <= 120
        });
    let zoom = ctx.stage.map_or(1., |stage| stage.scale);
    let text_zoom = ctx.text_scale.multiplier() * zoom;
    let note_size = crate::theme::TypeRole::Meta.scaled(text_zoom);
    let body = div()
        .px(px(16. * zoom))
        .pt(px(12. * zoom))
        .pb(px(4. * zoom))
        .flex()
        .flex_col()
        .child(
            MotionFade {
                body: div()
                .flex()
                .items_center()
                .gap(px(12. * zoom))
                .pb(px(10. * zoom))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(3.))
                        .text_size(note_size)
                        .line_height(note_size * 1.45)
                        .text_color(p.muted)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(done.to_string()))
                        .child(trf("of {len} done", &[("len", &len)]))
                        .when(blocked > 0, |tally| {
                            tally.child("·").child(div().text_color(p.red).child(trf("{n} blocked", &[("n", &blocked)])))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(48. * zoom))
                        .child(ChecklistMeter {
                            p,
                            value: done as f64 / len as f64,
                            height: px(4. * zoom),
                            motion: motion.clone(),
                            cue: Cue::new(80., span),
                        }),
                ),
                motion: motion.clone(),
                cue: Cue::new(0., CHECKLIST_TALLY),
            },
        )
        .child(div().id("checklist-items").role(Role::List).child(two_columns(
            items
                .into_iter()
                .enumerate()
                .map(|(i, item)| checklist_item(i, item, p, &motion, stagger, zoom, text_zoom, note_size))
                .collect(),
            pair.then_some(px(600. * zoom)),
            px(28. * zoom),
        )));
    Some(card(data, ctx, tr("Checklist"), width, body))
}

#[allow(clippy::too_many_arguments)]
fn checklist_item(
    i: usize,
    item: Entry,
    p: Palette,
    motion: &MotionProgress,
    stagger: f32,
    zoom: f32,
    text_zoom: f32,
    note_size: Pixels,
) -> AnyElement {
    let done = item.state == Some(State::Done);
    let blocked = item.state == Some(State::Blocked);
    let status = if done {
        tr("Done")
    } else if blocked {
        tr("Blocked")
    } else {
        tr("Not done")
    };
    let marker = div()
        .flex_none()
        .size(px(16. * zoom))
        .mt(px(2. * zoom))
        .rounded(px(4. * zoom))
        .flex()
        .justify_center()
        .items_center()
        .text_size(px(12. * zoom))
        .line_height(px(16. * zoom))
        .when(done, |el| el.bg(p.ink).text_color(p.bg).child("✓"))
        .when(blocked, |el| {
            el.bg(p.red.opacity(0.12))
                .border_1()
                .border_color(p.red)
                .text_color(p.red)
                .child("−")
        })
        .when(!done && !blocked, |el| el.border_1().border_color(p.line2));
    let marker = if done || blocked {
        MotionFade {
            body: marker,
            motion: motion.clone(),
            cue: Cue::new(120. + i as f32 * stagger, CHECKLIST_CHECK),
        }.into_any_element()
    } else {
        marker.into_any_element()
    };
    let body = div()
        .id(("checklist-item", i))
        .role(Role::ListItem)
        .aria_label(format!("{status}: {}", item.label))
        .flex()
        .items_start()
        .gap(px(10. * zoom))
        .py(px(7. * zoom))
        .border_t_1()
        .border_color(p.soft)
        .child(marker)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1. * zoom))
                .child(
                    div()
                        .line_height(px(20. * text_zoom))
                        .text_color(if done { p.muted } else { p.ink })
                        .child(inline_text(p, ("checklist-label", i), item.label)),
                )
                .children(item.note.map(|note| {
                    div()
                        .text_size(note_size)
                        .line_height(note_size * 1.45)
                        .text_color(if blocked { p.red } else { p.muted })
                        .child(inline_text(p, ("checklist-note", i), note))
                })),
        );
    MotionFade {
        body,
        motion: motion.clone(),
        cue: Cue::new(60. + i as f32 * stagger, CHECKLIST_ITEM),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct ChecklistMeter {
    p: Palette,
    value: f64,
    height: Pixels,
    motion: MotionProgress,
    cue: Cue,
}

impl RenderOnce for ChecklistMeter {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        meter(self.p, self.value * f64::from(self.motion.at(self.cue)), self.p.ink).h(self.height)
    }
}

fn row_cell(p: Palette, content: impl IntoElement, highlighted: bool) -> Div {
    div()
        .min_w_0()
        .flex_1()
        .px(px(15.))
        .py(px(8.))
        .line_height(px(21.))
        .border_b_1()
        .border_color(p.soft)
        // The web's `.ub-pk`: #f7faf6 in light, `--greenT` in dark, so green chips keep their fill.
        .when(highlighted, |el| {
            el.bg(if p.appearance.is_light() {
                gpui::rgb(0xf7faf6).into()
            } else {
                tone(p, "good").1
            })
        })
        .child(content)
}

#[derive(IntoElement)]
struct PinnedTable {
    id: &'static str,
    scroll: Rc<OnceCell<ScrollHandle>>,
    body: Div,
}

impl RenderOnce for PinnedTable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state(self.id, cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let _ = self.scroll.set(scroll.clone());
        div().id(self.id).overflow_x_scroll().track_scroll(&scroll).child(self.body)
    }
}

struct PinnedKey {
    scroll: Rc<OnceCell<ScrollHandle>>,
    cell: AnyElement,
}

impl IntoElement for PinnedKey {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for PinnedKey {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> { None }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }

    fn request_layout(
        &mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>,
        window: &mut Window, cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.cell.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>,
        _: gpui::Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App,
    ) {
        let x = self.scroll.get().map_or(px(0.), |scroll| -scroll.offset().x);
        window.with_element_offset(point(x, px(0.)), |window| self.cell.prepaint(window, cx));
    }

    fn paint(
        &mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>,
        _: gpui::Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App,
    ) {
        self.cell.paint(window, cx);
    }
}

pub(super) fn compare(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let items = diagnostic.checked(list(data, &["items"], 2, 4), format_args!("items: Expected 2 to 4 options"))?;
    let pick = diagnostic.checked(optional(data.get("pick"), strict_string), format_args!("pick: Expected a string"))?;
    let options = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let name = diagnostic.checked(item.get("name").and_then(strict_string), format_args!("items.{i}.name: Expected a string"))?;
            let tag = diagnostic.checked(optional(item.get("tag"), strict_string), format_args!("items.{i}.tag: Expected a string"))?;
            let note = diagnostic.checked(optional(item.get("note"), strict_string), format_args!("items.{i}.note: Expected a string"))?;
            let facts = diagnostic.checked(
                field(item, &["facts", "specs", "attributes", "values"]).and_then(Value::as_object),
                format_args!("items.{i}.facts: Expected an object"),
            )?;
            for (key, value) in facts {
                diagnostic.checked(fact(value), format_args!("items.{i}.facts.{key}: Expected text or a boolean"))?;
            }
            Some((name, tag, note, facts))
        })
        .collect::<Option<Vec<_>>>()?;
    let p = ctx.palette;
    let mut seen = HashSet::new();
    let keys: Vec<_> = options
        .iter()
        .flat_map(|(_, _, _, facts)| facts.keys())
        .filter(|key| seen.insert(*key))
        .collect();
    let label_width = (keys
        .iter()
        .map(|key| key.chars().count())
        .max()
        .unwrap_or(0) as f32
        * 8.
        * ctx.text_scale.multiplier()
        + 30.)
        .clamp(110., 170.);
    let scroll = Rc::new(OnceCell::new());
    let label_cell = |content: Div| PinnedKey {
        scroll: scroll.clone(),
        cell: row_cell(
            p,
            content.text_size(ctx.text_scale.reading_size(crate::theme::TypeRole::Meta)),
            false,
        )
            .flex_basis(px(label_width))
            .flex_shrink(1.)
            .min_w(px(110.))
            .bg(p.surface)
            .into_any_element(),
    };
    let option_widths: Vec<_> = options
        .iter()
        .map(|(name, _, note, facts)| {
            let longest = facts
                .values()
                .filter_map(fact)
                .map(|value| value.chars().count())
                .chain([
                    name.chars().count(),
                    note.as_ref().map_or(0, |note| note.chars().count()),
                ])
                .max()
                .unwrap_or(0);
            (longest as f32 * 6.8 + 28.).clamp(150., 240.)
        })
        .collect();
    // Paint the key after the options so it covers them while scrolling.
    let header = div().flex().flex_row_reverse().children(
        options
            .iter()
            .enumerate()
            .zip(&option_widths)
            .rev()
            .map(|((o, (name, badge, _, _)), width)| {
                let best = pick.as_ref() == Some(name);
                row_cell(
                    p,
                    // items_start keeps the tags hugging their text instead of the column width.
                    div().flex().flex_col().items_start().gap(px(4.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(SelectableText::new(("compare-name", o), name.clone())))
                        .when(best, |el| el.child(tag(p, tr("Recommended"), "good")))
                        .children(badge.clone().map(|badge| tag(p, badge, "neutral"))),
                    best,
                )
                .min_h(px(43.))
                .flex_basis(px(*width))
                .flex_shrink(1.)
                .min_w(px(150.))
            }),
    ).child(label_cell(div()));
    let body = div()
        .child(header)
        .children(keys.into_iter().enumerate().map(|(k, key)| {
            div().flex().flex_row_reverse().children(
                options
                    .iter()
                    .enumerate()
                    .zip(&option_widths)
                    .rev()
                    .map(|((o, (name, _, _, facts)), width)| {
                        let value = facts.get(key).and_then(fact).unwrap_or_else(|| "—".into());
                        row_cell(
                            p,
                            div().child(inline_text(p, ("compare-fact", k * 4 + o), value)),
                            pick.as_ref() == Some(name),
                        )
                        .flex_basis(px(*width))
                        .flex_shrink(1.)
                        .min_w(px(150.))
                    }),
            ).child(label_cell(muted_copy(p, ("compare-key", k), key.clone())))
        }))
        .when(options.iter().any(|(_, _, note, _)| note.is_some()), |el| {
            el.child(
                div().flex().flex_row_reverse().children(
                    options
                        .iter()
                        .enumerate()
                        .zip(&option_widths)
                        .rev()
                        .map(|((o, (name, _, note, _)), width)| {
                            row_cell(
                                p,
                                div().children(note.clone().map(|note| muted_inline(p, ("compare-note", o), note))),
                                pick.as_ref() == Some(name),
                            )
                            .flex_basis(px(*width))
                            .flex_shrink(1.)
                            .min_w(px(150.))
                        }),
                ).child(label_cell(muted(p, tr("Notes")))),
            )
        });
    let width = label_width + option_widths.iter().sum::<f32>();
    Some(card(
        data,
        ctx,
        tr("Comparison"),
        width,
        PinnedTable {
            id: "compare-table", scroll,
            body: body.w_full().min_w(px(110. + 150. * option_widths.len() as f32)),
        },
    ))
}

type KvRow = (String, String, Option<String>);
fn kv_rows(raw: &Value) -> Option<Vec<KvRow>> {
    let value_of = |value: Option<&Value>| match value {
        None | Some(Value::Null) => Some("—".into()),
        Some(value) => fact(value),
    };
    if let Some(map) = raw.as_object() {
        return map
            .iter()
            .map(|(key, value)| Some((key.clone(), value_of(Some(value))?, None)))
            .collect();
    }
    raw.as_array()?
        .iter()
        .map(|row| {
            if let Some(pair) = row.as_array() {
                return Some((text(pair.first()?)?, value_of(pair.get(1))?, None));
            }
            Some((
                string(row, &["key", "k", "label", "name", "term"])?,
                value_of(field(row, &["value", "v", "val", "definition"]))?,
                optional(field(row, &["hint", "note", "detail"]), text)?,
            ))
        })
        .collect()
}

pub(super) fn kv(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let mut groups = Vec::new();
    if let Some(items) = field(data, &["items", "rows", "facts", "entries", "data"]) {
        groups.push((None, diagnostic.checked(kv_rows(items), format_args!("items: Invalid fact rows"))?));
    }
    if let Some(raw) = data.get("groups") {
        if let Some(map) = raw.as_object() {
            for (name, rows) in map {
                groups.push((Some(name.clone()), diagnostic.checked(kv_rows(rows),
                    format_args!("groups.{name}: Invalid fact rows"))?));
            }
        } else {
            let list = diagnostic.checked(raw.as_array(), format_args!("groups: Expected a list or object"))?;
            for (i, group) in list.iter().enumerate() {
                groups.push((
                    diagnostic.checked(optional(field(group, &["title", "name", "label"]), text),
                        format_args!("groups.{i}.title: Expected text"))?,
                    diagnostic.checked(field(group, &["items", "rows", "facts", "entries"]).and_then(kv_rows),
                        format_args!("groups.{i}.items: Invalid fact rows"))?,
                ));
            }
        }
    }
    if !groups.iter().any(|(_, rows)| !rows.is_empty()) {
        return diagnostic.checked(None, format_args!("items: Expected at least one fact"));
    }
    let p = ctx.palette;
    let scale = ctx.text_scale.multiplier();
    // The key column fits the longest key, as the web's `fit-content(42%)`; glyph widths are estimated.
    let longest = groups.iter().flat_map(|(_, rows)| rows.iter().map(|(key, ..)| key.chars().count())).max().unwrap_or(0);
    let key_width = px((longest as f32 * 10.5 + 12.).clamp(64., 240.) * scale);
    let body = div()
        .px(px(16.))
        .py(px(6.))
        .children(groups.into_iter().enumerate().map(|(g, (name, rows))| {
            // Short pairs fill two columns on a wide card, with the web's limits (kv.tsx `paired`).
            let pair = rows.len() >= 4
                && rows.iter().all(|(key, value, hint)| {
                    key.chars().count() <= 24
                        && value.chars().count() <= 32
                        && hint.as_ref().map_or(0, |hint| hint.chars().count()) <= 40
                });
            div()
                .when(g > 0, |group| group.mt(px(6.)))
                .children(name.map(|name| {
                    muted_copy(p, ("kv-group", g), name).font_weight(FontWeight::SEMIBOLD).pt(px(10.)).pb(px(2.))
                }))
                // Rows keep the bottom rule of the one-column layout, so either column can end a group.
                .child(two_columns(
                    rows.into_iter().enumerate().map(|(r, (key, value, hint))| {
                        let at = g * 1000 + r;
                        div()
                            .flex()
                            .gap(px(20.))
                            .border_b_1()
                            .border_color(p.soft)
                            .py(px(7.))
                            .child(muted_copy(p, ("kv-key", at), key).w(key_width).max_w(relative(0.42)).flex_shrink_0())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(inline_text(p, ("kv-value", at), value))
                                    .children(hint.map(|hint| muted_inline(p, ("kv-hint", at), hint))),
                            )
                            .into_any_element()
                    }).collect(),
                    pair.then_some(px(608.)),
                    px(20.),
                ))
        }));
    Some(card(data, ctx, tr("Facts"), 560., body))
}

pub(super) fn proscons(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let items = match data.get("items") {
        Some(_) => list(data, &["items"], 1, 4),
        None if data.get("options").is_some_and(Value::is_array) => list(data, &["options"], 1, 4),
        None if data.get("pros").is_some() || data.get("cons").is_some() => {
            Some(std::slice::from_ref(data))
        }
        None => None,
    };
    let items = diagnostic.checked(items, format_args!("items: Expected 1 to 4 options"))?;
    let pick = diagnostic.checked(optional(data.get("pick"), text), format_args!("pick: Expected text"))?;
    let verdict = diagnostic.checked(optional(data.get("verdict"), text), format_args!("verdict: Expected text"))?;
    let p = ctx.palette;
    let points = |row: &Value, key: &str, index: usize| {
        diagnostic.checked(optional(row.get(key), |value| {
            value
                .as_array()?
                .iter()
                .map(|v| {
                    if let Some(text) = text(v) {
                        return Some(text);
                    }
                    v.as_object()?;
                    optional(field(v, &["text", "label", "title"]), text)
                        .map(Option::unwrap_or_default)
                })
                .collect::<Option<Vec<_>>>()
        }), format_args!("items.{index}.{key}: Expected a list of points"))
        .map(Option::unwrap_or_default)
    };
    let columns =
        |title: &'static str, mark: &'static str, kind: &'static str, values: Vec<String>, option: usize| {
            div().min_w_0().flex_1().child(muted(p, title))
                .when(values.iter().all(String::is_empty), |column| {
                    let scale = ctx.text_scale.multiplier() * ctx.stage.map_or(1., |stage| stage.scale);
                    column.child(div().text_size(crate::theme::TypeRole::Meta.scaled(scale)).text_color(p.faint).child(tr("None")))
                }).children(
                values
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .enumerate()
                    .map(move |(i, value)| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .py(px(3.))
                            .child(tag(p, mark, kind))
                            .child(div().min_w_0().child(inline_text(p, (title, option * 100 + i), value)))
                    }),
            )
        };
    let options = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            diagnostic.checked(item.as_object(), format_args!("items.{index}: Expected an option object"))?;
            let name = diagnostic.checked(optional(item.get("name"), text), format_args!("items.{index}.name: Expected text"))?;
            let best = name.is_some() && name == pick;
            let note = if std::ptr::eq(item, data) {
                None
            } else {
                diagnostic.checked(optional(item.get("verdict"), text),
                    format_args!("items.{index}.verdict: Expected text"))?
            };
            Some(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .mb(px(6.))
                            .children(name.map(|name| SelectableText::new(("proscons-name", index), name)))
                            .when(best, |el| el.child(tag(p, tr("Recommended"), "good"))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(24.))
                            .child(columns(tr("Pros"), "+", "good", points(item, "pros", index)?, index))
                            .child(columns(tr("Cons"), "−", "bad", points(item, "cons", index)?, index)),
                    )
                    .children(note.map(|note| muted_inline(p, ("proscons-verdict", index), note).mt(px(7.)))),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    Some(card(
        data,
        ctx,
        tr("Pros and cons"),
        640.,
        div()
            .children(options)
            .children(verdict.map(|value| muted_inline(p, "proscons-final", trf("Verdict · {value}", &[("value", &value)])).p(px(14.)))),
    ))
}

enum Score {
    Empty,
    Number(f64, String),
    Mark(f64, &'static str, &'static str),
    Text(String),
}

impl Score {
    fn parse(value: &Value) -> Option<Self> {
        let score = match value {
            Value::Null => Self::Empty,
            Value::Number(n) => Self::Number(n.as_f64()?, n.to_string()),
            Value::Bool(true) => Self::Mark(1., tr("Good"), "good"),
            Value::Bool(false) => Self::Mark(0., tr("Poor"), "bad"),
            Value::String(raw) if raw.is_empty() => Self::Empty,
            Value::String(raw) => {
                let label = raw
                    .split_once('/')
                    .filter(|(_, max)| max.trim().parse::<f64>().is_ok())
                    .map_or(raw.as_str(), |(label, _)| label)
                    .trim();
                if let Ok(number) = label.parse::<f64>()
                    && number.is_finite()
                {
                    return Some(Self::Number(number, label.into()));
                }
                match raw.trim().to_ascii_lowercase().as_str() {
                    "good" | "yes" | "y" | "true" | "pass" | "✓" | "✔" | "✅" | "+" => {
                        Self::Mark(1., tr("Good"), "good")
                    }
                    "ok" | "okay" | "partial" | "some" | "mixed" | "fair" | "~" | "±" => {
                        Self::Mark(0.5, tr("Partial"), "warning")
                    }
                    "bad" | "no" | "n" | "false" | "fail" | "poor" | "✗" | "✕" | "❌" | "-" => {
                        Self::Mark(0., tr("Poor"), "bad")
                    }
                    _ => Self::Text(raw.clone()),
                }
            }
            _ => return None,
        };
        Some(score)
    }

    fn value(&self, max: f64) -> Option<f64> {
        match self {
            Self::Number(value, _) => Some(*value),
            Self::Mark(value, ..) => Some(value * max),
            _ => None,
        }
    }
}

fn nonnegative(value: &Value) -> Option<f64> {
    let n = match value {
        Value::String(s) if s.trim().is_empty() => 0.,
        Value::String(s) => s.trim().parse().ok()?,
        Value::Bool(b) => f64::from(*b),
        Value::Null => 0.,
        _ => value.as_f64()?,
    };
    (n.is_finite() && n >= 0.).then_some(n)
}

pub(super) fn matrix(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let weights = diagnostic.checked(optional(data.get("weights"), |value| {
        value
            .as_array()?
            .iter()
            .map(nonnegative)
            .collect::<Option<Vec<_>>>()
    }), format_args!("weights: Expected a list of nonnegative weights"))?
    .unwrap_or_default();
    let pick = diagnostic.checked(optional(data.get("pick"), text), format_args!("pick: Expected text"))?;
    let limit = diagnostic.checked(optional(data.get("max"), |v| nonnegative(v).filter(|n| *n > 0.)),
        format_args!("max: Expected a positive number"))?;
    let criteria = diagnostic.checked(list(data, &["criteria", "columns"], 1, 12),
        format_args!("criteria: Expected 1 to 12 criteria"))?
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let weighted =
                |weight: Option<f64>| weight.or_else(|| weights.get(i).copied()).unwrap_or(1.);
            if let Some(name) = text(c) {
                return Some((name, weighted(None)));
            }
            Some((
                diagnostic.checked(c.get("name").and_then(text), format_args!("criteria.{i}.name: Expected text"))?,
                weighted(diagnostic.checked(optional(c.get("weight"), nonnegative),
                    format_args!("criteria.{i}.weight: Expected a nonnegative weight"))?),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let options = diagnostic.checked(list(data, &["options", "items", "rows"], 1, 6),
        format_args!("options: Expected 1 to 6 options"))?
        .iter()
        .enumerate()
        .map(|(i, option)| {
            let name = diagnostic.checked(option.get("name").and_then(text), format_args!("options.{i}.name: Expected text"))?;
            let tag = diagnostic.checked(optional(option.get("tag"), text), format_args!("options.{i}.tag: Expected text"))?;
            let raw = diagnostic.checked(option.get("scores"), format_args!("options.{i}.scores: Expected scores"))?;
            let parse_score = |value| diagnostic.checked(Score::parse(value), format_args!("options.{i}.scores: Invalid score"));
            let scores = if let Some(list) = raw.as_array() {
                let all = list.iter().map(parse_score).collect::<Option<Vec<_>>>()?;
                let mut scores: Vec<_> = all.into_iter().take(criteria.len()).collect();
                scores.resize_with(criteria.len(), || Score::Empty);
                scores
            } else {
                let obj = diagnostic.checked(raw.as_object(), format_args!("options.{i}.scores: Expected a list or object"))?;
                for value in obj.values() {
                    parse_score(value)?;
                }
                criteria
                    .iter()
                    .map(|(name, _)| Score::parse(obj.get(name).unwrap_or(&Value::Null)))
                    .collect::<Option<Vec<_>>>()?
            };
            Some((name, tag, scores))
        })
        .collect::<Option<Vec<_>>>()?;
    let numeric = options
        .iter()
        .flat_map(|(_, _, scores)| scores)
        .filter_map(|score| {
            if let Score::Number(n, _) = score {
                Some(*n)
            } else {
                None
            }
        })
        .reduce(f64::max);
    let max = numeric.map_or(100., |high| {
        limit.unwrap_or_else(|| {
            [1., 3., 5., 10., 100.]
                .into_iter()
                .find(|n| *n >= high)
                .unwrap_or(high)
        })
    });
    let totals: Vec<_> = options
        .iter()
        .map(|(_, _, scores)| {
            let (sum, weights) = scores
                .iter()
                .zip(&criteria)
                .filter_map(|(score, (_, w))| Some((score.value(max)? * w, w)))
                .fold((0., 0.), |(sum, ws), (value, w)| (sum + value, ws + w));
            (weights > 0.).then_some(sum / weights)
        })
        .collect();
    let show_total = criteria.len() > 1 && totals.iter().any(Option::is_some);
    let high = totals.iter().flatten().copied().reduce(f64::max);
    let leader = high.and_then(|high| {
        let mut best = totals
            .iter()
            .enumerate()
            .filter(|(_, score)| **score == Some(high));
        let first = best.next()?.0;
        best.next().is_none().then_some(first)
    });
    let best = if let Some(pick) = pick.as_ref() {
        options.iter().position(|(name, _, _)| name == pick)
    } else if show_total && options.len() > 1 {
        leader
    } else {
        None
    };
    let p = ctx.palette;
    let weighted = criteria.iter().any(|(_, w)| *w != 1.);
    // The web's `.ub-k` key column uses `--fs-meta`.
    let label_size = ctx.text_scale.reading_size(crate::theme::TypeRole::Meta);
    let scroll = Rc::new(OnceCell::new());
    let label_width = (criteria.iter().map(|(name, _)| name.chars().count()).max().unwrap_or_default()
        as f32 * 8. * ctx.text_scale.multiplier() + 30.).clamp(110., 190.);
    let label_cell = |content: Div| PinnedKey {
        scroll: scroll.clone(),
        cell: row_cell(p, content.text_size(label_size), false)
            .flex_basis(px(label_width)).min_w(px(110.)).max_w(px(190.))
            .flex().flex_col().justify_center()
            .bg(p.surface).into_any_element(),
    };
    let score_cell = |label: String, n: f64, lead| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().flex_1().max_w(px(84.)).child(meter(
                p,
                n / max,
                if lead {
                    p.ink
                } else {
                    color(p, "--dot", p.muted)
                },
            )))
            .child(label)
    };
    let header =
        div()
            .flex()
            .flex_row_reverse()
            .children(options.iter().enumerate().rev().map(|(i, (name, badge, _))| {
                row_cell(
                    p,
                    div()
                        .child(div().font_weight(FontWeight::MEDIUM).child(SelectableText::new(("matrix-name", i), name.clone())))
                        .when(best == Some(i) || badge.is_some(), |el| {
                            el.child(
                                div()
                                    .mt(px(5.))
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(4.))
                                    .when(best == Some(i), |chips| {
                                        chips.child(
                                            tag(
                                                p,
                                                if pick.is_some() {
                                                    tr("Recommended")
                                                } else {
                                                    tr("Top score")
                                                },
                                                "good",
                                            )
                                            .px(px(8.))
                                            .py(px(1.)),
                                        )
                                    })
                                    .children(badge.clone().map(|label| {
                                        tag(p, label, "neutral").px(px(8.)).py(px(1.))
                                    })),
                            )
                        }),
                    best == Some(i),
                ).min_w(px(124.))
            })).child(label_cell(div()));
    let rows = criteria.iter().enumerate().map(|(i, (name, weight))| {
        let row_top = options
            .iter()
            .filter_map(|(_, _, scores)| {
                if let Score::Number(n, _) = scores[i] {
                    Some(n)
                } else {
                    None
                }
            })
            .reduce(f64::max);
        div()
            .flex()
            .flex_row_reverse()
            .children(options.iter().enumerate().rev().map(|(j, (_, _, scores))| {
                row_cell(
                    p,
                    match &scores[i] {
                        Score::Empty => muted(p, "—").into_any_element(),
                        Score::Number(n, label) => {
                            score_cell(label.clone(), *n, row_top == Some(*n) && options.len() > 1)
                                .into_any_element()
                        }
                        Score::Mark(value, label, kind) => {
                            let (ink, fill) = tone(p, kind);
                            let label = *label;
                            div()
                                .id(("score-mark", i * options.len() + j))
                                .aria_label(label)
                                .tooltip(move |window, cx| {
                                    crate::theme::Tip::new(label).build(window, cx)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(20.))
                                .rounded(px(6.))
                                .bg(fill)
                                .text_color(ink)
                                .child(if *value == 1. {
                                    "✓"
                                } else if *value == 0. {
                                    "✕"
                                } else {
                                    "~"
                                })
                                .into_any_element()
                        }
                        Score::Text(value) => div()
                            .child(inline_text(p, ("matrix-text", i * options.len() + j), value.clone()))
                            .into_any_element(),
                    },
                    best == Some(j),
                ).min_w(px(124.)).flex().flex_col().justify_center()
            })).child(label_cell(div().flex().items_center().gap(px(6.))
                .child(muted_copy(p, ("matrix-key", i), name.clone()).min_w_0().whitespace_normal())
                .when(weighted, |el| el.child(muted(p, format!("×{weight}"))
                    .flex_shrink_0()
                    .id(("matrix-weight", i))
                    .tooltip(|window, cx| crate::theme::Tip::new(tr("Weight")).build(window, cx))))))
    });
    let body = div().child(header).children(rows).when(show_total, |el| {
        el.child(
            div()
                .flex()
                .flex_row_reverse()
                .children(totals.iter().enumerate().rev().map(|(j, n)| {
                    row_cell(
                        p,
                        match n {
                            Some(n) => score_cell(
                                if numeric.is_some() {
                                    format!("{n:.1}")
                                } else {
                                    format!("{n:.0}%")
                                },
                                *n,
                                leader == Some(j),
                            )
                            .font_weight(FontWeight::SEMIBOLD),
                            None => muted(p, "—"),
                        },
                        best == Some(j),
                    ).min_w(px(124.))
                }))
                .child(label_cell(muted(p, if weighted {
                    tr("Weighted score")
                } else if numeric.is_some() {
                    tr("Average")
                } else {
                    tr("Overall")
                }).text_color(p.ink))),
        )
    });
    let width = label_width + options.len() as f32 * 172.;
    Some(card_with_header(
        data,
        ctx,
        tr("Scores"),
        width,
        PinnedTable {
            id: "matrix-table", scroll,
            body: body.w_full().min_w(px(110. + options.len() as f32 * 124.)),
        },
        weighted.then(|| muted(p, tr("weighted")).into_any_element()),
    ))
}

fn file_status(raw: Option<String>) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match raw?.trim().to_ascii_lowercase().as_str() {
        "a" | "add" | "added" | "new" | "create" | "created" => ("A", "Added", "good"),
        "m" | "mod" | "modified" | "change" | "changed" | "edit" | "edited" | "update"
        | "updated" => ("M", "Modified", "warning"),
        "d" | "del" | "delete" | "deleted" | "remove" | "removed" => ("D", "Deleted", "bad"),
        "r" | "rename" | "renamed" | "move" | "moved" => ("R", "Renamed", "neutral"),
        _ => return None,
    })
}

pub(super) fn files(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let p = ctx.palette;
    let mut add = 0.;
    let mut del = 0.;
    let mut rows = Vec::new();
    for (index, item) in diagnostic.checked(list(data, &["items", "files", "paths"], 0, 60),
        format_args!("items: Expected a list of up to 60 files"))?
        .iter()
        .enumerate()
    {
        let (path, status, note) = if let Some(path) = text(item) {
            (path, None, None)
        } else {
            diagnostic.checked(item.as_object(), format_args!("items.{index}: Expected a path or file object"))?;
            (
                diagnostic.checked(optional(field(item, &["path", "file", "name"]), text),
                    format_args!("items.{index}.path: Expected text"))?.unwrap_or_default(),
                diagnostic.checked(optional(item.get("status"), text), format_args!("items.{index}.status: Expected text"))?,
                diagnostic.checked(optional(field(item, &["note", "why"]), text), format_args!("items.{index}.note: Expected text"))?,
            )
        };
        if path.is_empty() {
            continue;
        }
        let count = |keys: &[&str]| {
            keys.iter()
                .filter_map(|key| item.get(*key))
                .find_map(|v| nonnegative(v).filter(|n| n.fract() == 0.))
        };
        let plus = count(&["add", "additions", "insertions", "plus"]).unwrap_or(0.);
        let minus = count(&["del", "deletions", "removals", "minus"]).unwrap_or(0.);
        add += plus;
        del += minus;
        let (path, inline_line) = crate::conversation::file_location(&path);
        let video = std::path::Path::new(&path)
            .extension()
            .and_then(|extension| extension.to_str())
            // Videos and images open in the system's default player or viewer.
            .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(),
                "mp4" | "webm" | "mov" | "mkv" | "png" | "jpg" | "jpeg" | "gif" | "webp"));
        let line = count(&["line"]).map(|n| n as usize).or(inline_line);
        let status = file_status(status);
        let deleted = status.is_some_and(|(_, label, _)| label == "Deleted");
        let changed = status.is_some();
        let label = line.map_or_else(|| path.clone(), |line| format!("{path}:{line}"));
        let path_tip = if deleted { label.clone() } else { trf("Open {label}", &[("label", &label)]) };
        let path_tip = match status {
            Some((_, status, _)) => format!("{} · {path_tip}", tr(status)),
            None => path_tip,
        };
        let desktop = ctx.desktop.clone();
        let file = FilePath {
            desktop: desktop.clone(),
            path: path.clone(),
            line,
            deleted,
            p,
        };
        let session_id = ctx.session_id.to_owned();
        rows.push(
            div()
                .id(index)
                .rounded(px(7.))
                .px(px(10.))
                .aria_label(match status {
                    Some((_, status, _)) => format!("{}: {label}", tr(status)),
                    None => label.clone(),
                })
                .focusable()
                .tab_stop(true)
                .tooltip(move |window, cx| {
                    crate::theme::Tip::new(path_tip.clone()).build(window, cx)
                })
                .py(px(5.))
                .when(!deleted, |el| {
                    el.role(Role::Button)
                        .cursor_pointer()
                        .hover(|el| el.bg(p.hover))
                        .on_click(move |_, window, cx| {
                            let _ = desktop.update(cx, |app, cx| {
                                if !app.is_selected(&session_id) {
                                    return;
                                }
                                if video {
                                    if !app.request(crate::protocol::ClientMessage::OpenLocal {
                                        session_id: session_id.clone(),
                                        path: path.clone(),
                                    }) {
                                        app.store.notice = Some(tr("Could not open the file").into());
                                        cx.notify();
                                    }
                                } else if !(changed && app.open_latest_file_diff(&path, window, cx))
                                    && !app.open_file_view(&path, line, window, cx) {
                                    app.store.notice = Some(tr("Not in this session's folder").into());
                                    cx.notify();
                                }
                            });
                        })
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(file)
                        .when(plus > 0., |el| {
                            el.child(muted(p, format!("+{plus:.0}")).text_color(tone(p, "good").0))
                        })
                        .when(minus > 0., |el| {
                            el.child(muted(p, format!("−{minus:.0}")).text_color(p.red))
                        })
                        .children(status.map(|(mark, _, kind)| {
                            div()
                                .w(px(14.))
                                .text_center()
                                .text_size(ctx.text_scale.reading_size(TypeRole::Caption))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tone(p, kind).0)
                                .child(mark)
                        })),
                )
                .children(note.map(|note| muted(p, note).pl(px(26.)))),
        );
    }
    if rows.is_empty() {
        return diagnostic.checked(None, format_args!("items: Expected at least one file path"));
    }
    let label = format!(
        "{} {}",
        rows.len(),
        if rows.len() == 1 { "file" } else { "files" }
    );
    let body = div()
        .id("files-list")
        .role(Role::List)
        .px(px(6.))
        .py(px(6.))
        .children(rows)
        .when(add > 0. || del > 0., |el| {
            el.child(muted(p, format!("+{add:.0}  −{del:.0}")).pt(px(5.)))
        });
    Some(card(data, ctx, &label, 600., body))
}

#[derive(IntoElement)]
struct FilePath {
    desktop: WeakEntity<Desktop>,
    path: String,
    line: Option<usize>,
    deleted: bool,
    p: Palette,
}

impl RenderOnce for FilePath {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let desktop = self.desktop.upgrade();
        let store = desktop.as_ref().map(|desktop| &desktop.read(cx).store);
        let display = store
            .and_then(|store| store.selected())
            .and_then(|session| self.path.strip_prefix(session.cwd.trim_end_matches('/')))
            .and_then(|path| path.strip_prefix('/'))
            .map(str::to_owned)
            .or_else(|| {
                let home = &store?.home;
                if home.is_empty() {
                    return None;
                }
                let rest = self.path.strip_prefix(home)?.strip_prefix('/')?;
                Some(format!("~/{rest}"))
            })
            .unwrap_or_else(|| self.path.clone());
        let is_dir = display.ends_with('/');
        let display = display.trim_end_matches('/');
        let (directory, name) = display.rsplit_once('/').unwrap_or(("", display));
        let icon = crate::panels::file_icons::image(
            name,
            is_dir,
            false,
            !p.appearance.is_light(),
        );
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .children(icon.map(|icon| img(icon).size(px(16.)).flex_shrink_0().mr(px(10.))))
            .when(!directory.is_empty(), |el| {
                el.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.muted)
                        .child(format!("{directory}/")),
                )
            })
            // The directory gives way first, so the file name stays whole, as on the web.
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(gpui::relative(0.85))
                    .truncate()
                    .when(self.deleted, |el| el.line_through())
                    .child(if is_dir {
                        format!("{name}/")
                    } else {
                        name.to_owned()
                    }),
            )
            .children(self.line.map(|line| muted(p, format!(":{line}"))))
    }
}

pub(super) fn beforeafter(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let common = diagnostic.checked(optional(data.get("lang"), text), format_args!("lang: Expected text"))?;
    let note = diagnostic.checked(optional(data.get("note"), text), format_args!("note: Expected text"))?;
    let side = |name: &str| {
        let raw = diagnostic.checked(data.get(name), format_args!("{name}: Expected text or a code object"))?;
        if let Some(content) = text(raw) {
            return Some((content, None, common.clone()));
        }
        diagnostic.checked(raw.as_object(), format_args!("{name}: Expected text or a code object"))?;
        let code = diagnostic.checked(optional(raw.get("code"), text), format_args!("{name}.code: Expected text"))?;
        let fallback = diagnostic.checked(optional(raw.get("text"), text), format_args!("{name}.text: Expected text"))?;
        Some((
            code.or(fallback).unwrap_or_default(),
            diagnostic.checked(optional(raw.get("label"), text), format_args!("{name}.label: Expected text"))?,
            diagnostic.checked(optional(raw.get("lang"), text), format_args!("{name}.lang: Expected text"))?
                .or_else(|| common.clone()),
        ))
    };
    let (before, before_label, before_lang) = side("before")?;
    let (after, after_label, after_lang) = side("after")?;
    let a: Vec<_> = before.split('\n').collect();
    let b: Vec<_> = after.split('\n').collect();
    let (mut removed, mut added) = (vec![true; a.len()], vec![true; b.len()]);
    // The shared prefix and suffix also cover the common case of one contiguous edit.
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    removed[..head].fill(false);
    added[..head].fill(false);
    removed[a.len() - tail..].fill(false);
    added[b.len() - tail..].fill(false);
    let a_edit = &a[head..a.len() - tail];
    let b_edit = &b[head..b.len() - tail];
    if a_edit.len().saturating_mul(b_edit.len()) <= 100_000 {
        let stride = b_edit.len() + 1;
        let mut lengths = vec![0; (a_edit.len() + 1) * stride];
        for i in (0..a_edit.len()).rev() {
            for j in (0..b_edit.len()).rev() {
                let index = i * stride + j;
                lengths[index] = if a_edit[i] == b_edit[j] {
                    lengths[index + stride + 1] + 1
                } else {
                    lengths[index + stride].max(lengths[index + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a_edit.len() && j < b_edit.len() {
            if a_edit[i] == b_edit[j] {
                removed[head + i] = false;
                added[head + j] = false;
                i += 1;
                j += 1;
            } else if lengths[(i + 1) * stride + j] >= lengths[i * stride + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    let p = ctx.palette;
    if let Some(lang) = before_lang.as_ref().or(after_lang.as_ref()) {
        use std::fmt::Write as _;
        let mut patch = format!(
            "--- a/snippet\n+++ b/snippet\n@@ -1,{} +1,{} @@\n",
            a.len(),
            b.len()
        );
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && removed[i] {
                let _ = writeln!(patch, "-{}", a[i].trim_end_matches('\r'));
                i += 1;
            } else if j < b.len() && added[j] {
                let _ = writeln!(patch, "+{}", b[j].trim_end_matches('\r'));
                j += 1;
            } else if i < a.len() && j < b.len() {
                let _ = writeln!(patch, " {}", a[i].trim_end_matches('\r'));
                i += 1;
                j += 1;
            } else {
                break;
            }
        }
        if let Ok(files) = gpui_component::diff::DiffFile::parse(&patch) {
            let files = files
                .into_iter()
                .map(|file| file.with_language(lang.clone()))
                .collect();
            let heading = |label: Option<String>, fallback: &str, lang: Option<String>| {
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.))
                    .py(px(6.))
                    .child(
                        muted(p, label.unwrap_or_else(|| fallback.into()))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .children(lang.map(|lang| muted(p, lang).text_size(ctx.text_scale.reading_size(TypeRole::Caption))))
            };
            let height = ((a.len().max(b.len()) + 2) as f32 * 20.).clamp(64., 480.);
            return Some(card(
                data,
                ctx,
                tr("Before and after"),
                680.,
                div()
                    .child(
                        div()
                            .flex()
                            .border_b_1()
                            .border_color(p.line)
                            .child(heading(before_label, tr("Before"), before_lang))
                            .child(heading(after_label, tr("After"), after_lang)),
                    )
                    .child(CodeDiff { files, height })
                    .children(note.map(|note| muted_inline(p, "beforeafter-note", note).p(px(12.)))),
            ));
        }
    }
    let pane = |label: String, lang: Option<String>, lines: Vec<&str>, marks: Vec<bool>, after| {
        let (color, bg) = tone(p, if after { "good" } else { "bad" });
        let code = lang.is_some();
        div()
            .flex_1()
            .min_w_0()
            .border_r_1()
            .border_color(p.line)
            .py(px(8.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .px(px(12.))
                    .pb(px(6.))
                    .child(muted(p, label).font_weight(FontWeight::SEMIBOLD))
                    .children(lang.map(|lang| muted(p, lang))),
            )
            .children(lines.into_iter().zip(marks).map(|(line, changed)| {
                div()
                    .flex()
                    .items_start()
                    .when(code, |el| el.font_family(CODE_FONT).text_size(ctx.text_scale.reading_size(TypeRole::Meta)))
                    .when(changed, |el| el.bg(bg))
                    .child(
                        div()
                            .w(px(22.))
                            .flex_shrink_0()
                            .text_center()
                            .text_color(color)
                            .child(if !changed {
                                ""
                            } else if after {
                                "+"
                            } else {
                                "−"
                            }),
                    )
                    .child(div().min_w_0().pr(px(8.)).child(line.to_owned()))
            }))
    };
    Some(card(
        data,
        ctx,
        tr("Before and after"),
        680.,
        div()
            .child(
                div()
                    .flex()
                    .child(pane(
                        before_label.unwrap_or_else(|| tr("Before").into()),
                        before_lang,
                        a,
                        removed,
                        false,
                    ))
                    .child(pane(
                        after_label.unwrap_or_else(|| tr("After").into()),
                        after_lang,
                        b,
                        added,
                        true,
                    )),
            )
            .children(note.map(|note| muted_inline(p, "beforeafter-note", note).p(px(12.)))),
    ))
}

#[derive(IntoElement)]
struct CodeDiff {
    files: Vec<gpui_component::diff::DiffFile>,
    height: f32,
}

impl RenderOnce for CodeDiff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_component::diff::{Diff, DiffHunkSeparator, DiffMode, DiffState};
        let state = window.use_keyed_state("before-after-diff", cx, |_, cx| {
            DiffState::new(self.files, cx)
                .with_mode(DiffMode::Split)
                .with_context_lines(None)
        });
        div().w_full().h(px(self.height)).child(
            Diff::new(&state)
                .size_full()
                .header_visible(false)
                .hunk_separator(DiffHunkSeparator::Simple)
                .line_number(false)
                .soft_wrap(true),
        )
    }
}

struct Node {
    name: String,
    note: Option<String>,
    status: Option<(&'static str, &'static str, &'static str)>,
    highlight: bool,
    open: Option<bool>,
    directory: bool,
    children: Vec<Node>,
}

const TREE_CHEVRON: f32 = 0.150;
const TREE_CHILDREN: f32 = 0.180;

struct BranchMotion {
    started: Instant,
    from: f32,
}

impl BranchMotion {
    fn angle(&self, expanded: bool, now: Instant) -> f32 {
        let elapsed = now.duration_since(self.started).as_secs_f32();
        let at = crate::theme::bezier(crate::theme::OUT, (elapsed / TREE_CHEVRON).min(1.));
        let to = if expanded { 90. } else { 0. };
        self.from + (to - self.from) * at
    }
}

#[derive(Default)]
struct TreeBranches {
    flipped: BTreeSet<String>,
    motion: BTreeMap<String, BranchMotion>,
}

struct TreeRows<'a> {
    limit: Option<usize>,
    branches: &'a TreeBranches,
    palette: Palette,
    meta: Pixels,
    now: Instant,
    animate: bool,
    state: gpui::Entity<TreeBranches>,
}

impl Node {
    fn leaf(raw: &str) -> Self {
        let mark = [" — ", " # "]
            .into_iter()
            .filter_map(|sep| raw.find(sep).map(|index| (index, sep.len())))
            .min();
        let (base, note) = mark.map_or((raw, None), |(index, len)| {
            (&raw[..index], Some(raw[index + len..].into()))
        });
        let base = base.trim();
        Self {
            name: base.strip_suffix('/').unwrap_or(base).into(),
            note,
            status: None,
            highlight: false,
            open: None,
            directory: base.ends_with('/'),
            children: Vec::new(),
        }
    }

    fn parse(raw: &Value) -> Vec<Self> {
        if let Some(map) = raw.as_object() {
            return map
                .iter()
                .map(|(key, v)| {
                    let mut node = Self::leaf(key);
                    node.children = Self::parse(v);
                    node.note = text(v);
                    node.directory |= !node.children.is_empty();
                    node
                })
                .collect();
        }
        let mut nodes = vec![];
        for value in raw.as_array().into_iter().flatten() {
            if let Some(raw) = text(value) {
                let mut node = Self::leaf(&raw);
                let parts: Vec<_> = node
                    .name
                    .split('/')
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect();
                if let Some(name) = parts.last() {
                    node.name.clone_from(name);
                    node.insert(&mut nodes, &parts);
                }
            } else if let Some(name) =
                string(value, &["name", "label", "title", "path"]).filter(|name| !name.is_empty())
            {
                let mut node = Self::leaf(&name);
                node.note = string(value, &["note", "desc", "comment"]).or(node.note);
                node.status = file_status(string(value, &["status"]));
                node.highlight = field(value, &["hl", "highlight"]).is_some_and(|v| match v {
                    Value::Bool(b) => *b,
                    Value::Null => false,
                    Value::String(s) => !s.is_empty(),
                    Value::Number(n) => n.as_f64() != Some(0.),
                    _ => true,
                });
                node.open = ["open", "expanded"]
                    .into_iter()
                    .find_map(|key| value[key].as_bool())
                    .or_else(|| value["collapsed"].as_bool().map(|b| !b));
                node.children = field(value, &["children", "items", "nodes", "files"])
                    .map_or_else(Vec::new, Self::parse);
                node.directory |= !node.children.is_empty();
                nodes.push(node);
            }
        }
        nodes
    }

    fn insert(self, into: &mut Vec<Self>, parts: &[String]) {
        if let [name, rest @ ..] = parts {
            if rest.is_empty() {
                if self.directory
                    && let Some(existing) = into
                        .iter_mut()
                        .find(|old| old.name == *name && old.directory)
                {
                    existing.children.extend(self.children);
                } else {
                    into.push(self);
                }
            } else {
                let index = into
                    .iter()
                    .position(|node| node.name == *name)
                    .unwrap_or_else(|| {
                        into.push(Self::leaf(&format!("{name}/")));
                        into.len() - 1
                    });
                into[index].directory = true;
                self.insert(&mut into[index].children, rest);
            }
        }
    }

    fn render(
        &self,
        id: String,
        depth: usize,
        rows: &TreeRows<'_>,
    ) -> AnyElement {
        let p = rows.palette;
        let expanded = self
            .open
            .unwrap_or_else(|| rows.limit.is_none_or(|limit| depth < limit))
            != rows.branches.flipped.contains(&id);
        let branch = !self.children.is_empty();
        let duration = if expanded { TREE_CHILDREN } else { TREE_CHEVRON };
        let motion = rows.branches.motion.get(&id).filter(|motion| {
            rows.animate && rows.now.duration_since(motion.started).as_secs_f32() < duration
        });
        let angle = motion.map_or(if expanded { 90. } else { 0. }, |motion| {
            motion.angle(expanded, rows.now)
        });
        let children_at = motion.map_or(1., |motion| {
            rows.now.duration_since(motion.started).as_secs_f32() / TREE_CHILDREN
        });
        let name = self.name.clone();
        let icon = crate::panels::file_icons::image(
            &name,
            self.directory,
            expanded && branch,
            !p.appearance.is_light(),
        );
        let label = format!(
            "{}{name}",
            if self.directory { tr("Folder: ") } else { tr("File: ") }
        );
        let status_name = self.status.map(|(_, label, _)| label);
        let label = match status_name {
            Some(status) => format!("{label}, {status}"),
            None => label,
        };
        // The web's `.ub-tr-tx`: name and note wrap as a baseline row with a 10 px column gap.
        let heading = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(10.))
            .child(div().min_w_0().child(name))
            .when(self.highlight, |el| el.bg(p.selection))
            .children(
                self.note
                    .clone()
                    .map(|note| muted(p, note).text_size(rows.meta).flex_1().min_w_0()),
            );
        let row = div()
            .id(SharedString::from(id.clone()))
            .role(if branch { Role::Button } else { Role::ListItem })
            .aria_label(label)
            .when(branch || status_name.is_some(), |row| row.focusable().tab_stop(true))
            .when_some(status_name, |row, status| {
                row.tooltip(move |window, cx| {
                    crate::theme::Tip::new(status).build(window, cx)
                })
            })
            .relative()
            .flex()
            .items_start()
            .gap(px(6.))
            .min_h(px(26.))
            .pl(px(2.))
            .pr(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .line_height(px(20.))
            .child(
                div()
                    .w(px(14.))
                    .h(px(16.))
                    .mt(px(2.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.faint)
                    .children(branch.then(|| {
                        Icon::new(IconName::ChevronRight)
                            .size(px(10.))
                            .transform(gpui::Transformation::rotate(gpui::radians(angle.to_radians())))
                    })),
            )
            .children(icon.map(|icon| img(icon).size(px(16.)).mt(px(2.)).flex_none()))
            .child(heading)
            .children(self.status.map(|(short, _, kind)| tag(p, short, kind)))
            .when(motion.is_some(), |row| {
                row.child(canvas(|bounds, window, _| {
                    let visible = bounds.intersect(&window.content_mask().bounds).size;
                    if visible.width > px(0.) && visible.height > px(0.) {
                        window.request_animation_frame();
                    }
                }, |_, _, _, _| {}).absolute().inset_0())
            })
            .when(branch, |el| {
                let state = rows.state.clone();
                let key = id.clone();
                let animate = rows.animate;
                el.aria_expanded(expanded)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .on_click(move |_, window, cx| {
                        state.update(cx, |branches, cx| {
                            if !branches.flipped.remove(&key) {
                                branches.flipped.insert(key.clone());
                            }
                            let now = Instant::now();
                            branches.motion.retain(|_, motion| {
                                now.duration_since(motion.started).as_secs_f32() < TREE_CHILDREN
                            });
                            if animate {
                                let from = branches.motion.get(&key)
                                    .map_or(if expanded { 90. } else { 0. }, |motion| {
                                        motion.angle(expanded, now)
                                    });
                                branches.motion.insert(key.clone(), BranchMotion { started: now, from });
                            } else {
                                branches.motion.remove(&key);
                            }
                            cx.notify();
                        });
                        window.refresh();
                    })
            });
        div()
            .child(row)
            .when(expanded && branch, |el| {
                el.child(
                    div()
                        .relative()
                        .top(px(-4.) * (1. - crate::theme::bezier(crate::theme::OUT, children_at)))
                        .opacity(crate::theme::bezier([0.25, 0.1, 0.25, 1.], children_at))
                        .pl(px(16.))
                        .child(
                            div()
                                .absolute()
                                .left(px(8.5))
                                .top_0()
                                .bottom(px(6.))
                                .w(px(1.))
                                .bg(p.line2),
                        )
                        .children(self.children.iter().enumerate().map(|(i, node)| {
                            node.render(format!("{id}/{i}"), depth + 1, rows)
                        })),
                )
            })
            .into_any_element()
    }
}

pub(super) fn tree(data: &Value, ctx: &VisualContext<'_, '_>, diagnostic: &VisualDiagnostic) -> Option<AnyElement> {
    let root = diagnostic.checked(optional(data.get("root"), text), format_args!("root: Expected text"))?
        .filter(|value| !value.is_empty());
    diagnostic.checked(optional(data.get("paths"), |value| {
        value
            .as_array()?
            .iter()
            .map(text)
            .collect::<Option<Vec<_>>>()
    }), format_args!("paths: Expected a list of paths"))?;
    let limit = diagnostic.checked(optional(data.get("depth"), |v| {
        nonnegative(v).filter(|n| n.fract() == 0.)
    }), format_args!("depth: Expected a nonnegative whole number"))?
    .map(|n| n as usize);
    let mut nodes = ["items", "nodes", "tree", "paths"]
        .into_iter()
        .filter_map(|key| data.get(key))
        .find(|v| !v.is_null())
        .map_or_else(Vec::new, Node::parse);
    if let Some(root) = root {
        let mut root = Node::leaf(&root);
        root.directory = true;
        root.children = nodes;
        nodes = vec![root];
    }
    if nodes.is_empty() {
        return diagnostic.checked(None, format_args!("nodes: Expected at least one tree node"));
    }
    Some(card(
        data,
        ctx,
        tr("File tree"),
        600.,
        TreeBody {
            nodes,
            limit,
            palette: ctx.palette,
            meta: ctx.text_scale.reading_size(crate::theme::TypeRole::Meta),
            desktop: ctx.desktop.clone(),
        },
    ))
}

#[derive(IntoElement)]
struct TreeBody {
    nodes: Vec<Node>,
    limit: Option<usize>,
    palette: Palette,
    meta: gpui::Pixels,
    desktop: WeakEntity<Desktop>,
}

impl RenderOnce for TreeBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("tree-branches", cx, |_, _| TreeBranches::default());
        let lite = self.desktop.upgrade().is_some_and(|desktop| desktop.read(cx).lite_mode());
        let rows = TreeRows {
            limit: self.limit,
            branches: state.read(cx),
            palette: self.palette,
            meta: self.meta,
            now: Instant::now(),
            animate: window.is_visible() && !cx.reduce_motion() && !lite,
            state: state.clone(),
        };
        div()
            .id("tree-list")
            .role(Role::List)
            .pt(px(8.))
            .pr(px(10.))
            .pb(px(10.))
            .pl(px(8.))
            .children(self.nodes.iter().enumerate().map(|(i, node)| {
                node.render(i.to_string(), 0, &rows)
            }))
    }
}
