use super::*;
use crate::theme::CODE_FONT;
use gpui::{FontWeight, RenderOnce, SharedString, Window, img};
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use std::collections::{BTreeSet, HashSet};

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

pub(super) fn topic(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let title = string(
        data,
        &["title", "topic", "heading", "name", "text", "label"],
    )?;
    if title.trim().is_empty() {
        return None;
    }
    Some(
        div()
            .id("topic")
            .role(Role::Heading)
            .aria_label(title.clone())
            .pt(px(12.))
            .pb(px(3.))
            .text_size(ctx.text_scale.size(crate::theme::TypeRole::Heading))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
            .into_any_element(),
    )
}

pub(super) fn callout(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let title = optional(data.get("title"), text)?.filter(|s| !s.is_empty());
    let body = optional(
        field(
            data,
            &[
                "body",
                "text",
                "message",
                "content",
                "detail",
                "description",
            ],
        ),
        |value| {
            if let Some(list) = value.as_array() {
                list.iter()
                    .map(text)
                    .collect::<Option<Vec<_>>>()
                    .map(|lines| lines.join("\n"))
            } else {
                text(value)
            }
        },
    )?;
    let body_is_empty = body.as_ref().is_none_or(String::is_empty);
    if title.is_none()
        && body_is_empty
        && !field(
            data,
            &[
                "body",
                "text",
                "message",
                "content",
                "detail",
                "description",
            ],
        )
        .is_some_and(Value::is_array)
    {
        return None;
    }
    let p = ctx.palette;
    let (label, icon, tint, bg) = match string(data, &["tone", "kind", "variant", "level"])
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "tip" | "hint" | "success" | "good" => {
            ("Tip", IconName::Star, tone(p, "good").0, tone(p, "good").1)
        }
        "warning" | "warn" | "caution" | "important" => {
            ("Warning", IconName::TriangleAlert, p.amber, p.amber_bg)
        }
        "risk" | "danger" | "error" | "critical" | "bad" => {
            ("Risk", IconName::CircleAlert, p.red, tone(p, "bad").1)
        }
        _ => (
            "Note",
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
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tint)
                            .child(title)
                    }))
                    .children(body.iter().flat_map(|body| {
                        body.lines()
                            .filter(|line| !line.trim().is_empty())
                            .map(|line| div().child(line.to_owned()))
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
    keys: &[&str],
    max: usize,
    label: &[&str],
    note: &[&str],
    checklist: bool,
    dated: bool,
) -> Option<Vec<Entry>> {
    list(data, keys, 1, max)?
        .iter()
        .map(|item| {
            if let Some(label) = text(item) {
                return Some(Entry {
                    label,
                    note: None,
                    date: None,
                    state: None,
                });
            }
            let label = string(item, label)?;
            let note = optional(field(item, note), text)?;
            let date = if dated {
                optional(field(item, &["date", "when", "time", "at"]), text)?
            } else {
                None
            };
            let parsed = state(field(item, &["state", "status"]));
            let state = if checklist {
                let marked = optional(item.get("done"), |v| {
                    Some(match v {
                        Value::Bool(v) => *v,
                        Value::Number(v) => v.as_f64() == Some(1.),
                        Value::String(v) => matches!(
                            v.trim().to_ascii_lowercase().as_str(),
                            "true" | "yes" | "done" | "x" | "1"
                        ),
                        _ => return None,
                    })
                })?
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
        Some(State::Done) => ("Done", "✓".into(), tone(p, "good").0, tone(p, "good").1),
        Some(State::Blocked) => ("Blocked", "−".into(), p.amber, p.amber_bg),
        Some(State::Current) => (
            "Current",
            if number {
                (index + 1).to_string()
            } else {
                "●".into()
            },
            p.accent_text,
            p.selection,
        ),
        Some(State::Next) | None => (
            "Upcoming",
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

pub(super) fn timeline(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let items = entries(
        data,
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
                        muted(p, item.date.clone().unwrap_or_default())
                            .w(date_width)
                            .flex_shrink_0()
                            .text_right()
                            .text_size(ctx.text_scale.size(crate::theme::TypeRole::Meta))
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
                                        .child(item.label.clone()),
                                )
                                .when(active, |el| el.child(tag(p, "Now", "warning"))),
                        )
                        .children(item.note.clone().map(|note| {
                            muted(p, note).text_size(ctx.text_scale.size(crate::theme::TypeRole::Meta))
                        })),
                )
        })
        .collect::<Vec<_>>();
    Some(card(
        data,
        ctx,
        "Timeline",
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

pub(super) fn steps(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let mut items = entries(
        data,
        &["items", "steps"],
        12,
        &["title", "label", "name", "text", "step"],
        &["detail", "description", "desc", "details", "body", "note"],
        false,
        false,
    )?;
    let current = optional(field(data, &["current", "active", "now"]), text)?;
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
    let width = match items.len() {
        2 => 440.,
        3 => 560.,
        4 => 690.,
        5 => 800.,
        _ => 560.,
    };
    Some(card(
        data,
        ctx,
        "Steps",
        width,
        StepsBody {
            items,
            palette: ctx.palette,
            text_scale: ctx.text_scale,
        },
    ))
}

fn entry_label(item: &Entry) -> String {
    let state = match item.state {
        Some(State::Done) => "Done",
        Some(State::Current) => "Current",
        Some(State::Next) => "Upcoming",
        Some(State::Blocked) => "Blocked",
        None => return item.label.clone(),
    };
    format!("{}, {state}", item.label)
}

#[derive(IntoElement)]
struct StepsBody {
    items: Vec<Entry>,
    palette: Palette,
    text_scale: crate::theme::TextScale,
}

impl RenderOnce for StepsBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let count = self.items.len();
        let state = window.use_keyed_state("steps-layout", cx, |_, _| false);
        let horizontal = *state.read(cx);
        div()
            .on_children_prepainted(move |bounds, window, cx| {
                let next = (2..=5).contains(&count)
                    && bounds
                        .first()
                        .is_some_and(|b| b.size.width >= px(count as f32 * 140.));
                if next != *state.read(cx) {
                    let state = state.clone();
                    window.on_next_frame(move |_, cx| {
                        state.update(cx, |current, cx| {
                            *current = next;
                            cx.notify();
                        })
                    });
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
                            .text_size(px(12.))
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
                            .aria_label(format!("Step {}. {}", index + 1, entry_label(item)))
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
                                            .child(item.label.clone()),
                                    )
                                    .children(item.note.clone().map(|note| {
                                        muted(p, note)
                                            .text_size(self.text_scale.size(crate::theme::TypeRole::Meta))
                                            .line_height(px(17.4 * self.text_scale.multiplier()))
                                    })),
                            )
                    })),
            )
    }
}

pub(super) fn checklist(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let items = entries(
        data,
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
    // The web's `.ub-cl` sizes to its widest line, notes included, between 320 and 560 px.
    let width = items
        .iter()
        .map(|item| {
            let note = item.note.as_ref().map_or(0, |note| note.chars().count() * 12 / 13);
            item.label.chars().count().max(note)
        })
        .max()
        .unwrap_or(0);
    let width = (64. + width as f32 * 6.6).clamp(320., 560.);
    let body = div()
        .px(px(16.))
        .pt(px(12.))
        .pb(px(4.))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .pb(px(10.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(3.))
                        .text_size(ctx.text_scale.size(crate::theme::TypeRole::Meta))
                        .text_color(p.muted)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(done.to_string()))
                        .child(format!("of {len} done"))
                        .when(blocked > 0, |tally| {
                            tally.child("·").child(div().text_color(p.red).child(format!("{blocked} blocked")))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(48.))
                        .child(meter(p, done as f64 / len as f64, p.ink).h(px(4.))),
                ),
        )
        .child(div().id("checklist-items").role(Role::List).children(
            items.into_iter().enumerate().map(|(i, item)| {
                let done = item.state == Some(State::Done);
                let blocked = item.state == Some(State::Blocked);
                let status = if done {
                    "Done"
                } else if blocked {
                    "Blocked"
                } else {
                    "Not done"
                };
                let marker = div()
                    .flex_none()
                    .size(px(16.))
                    .mt(px(2.))
                    .rounded(px(4.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .text_size(px(12.))
                    .when(done, |el| el.bg(p.ink).text_color(p.bg).child("✓"))
                    .when(blocked, |el| {
                        el.bg(p.red.opacity(0.12))
                            .border_1()
                            .border_color(p.red)
                            .text_color(p.red)
                            .child("−")
                    })
                    .when(!done && !blocked, |el| el.border_1().border_color(p.line2));
                div()
                    .id(("checklist-item", i))
                    .role(Role::ListItem)
                    .aria_label(format!("{status}: {}", item.label))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .py(px(7.))
                    .border_t_1()
                    .border_color(p.soft)
                    .child(marker)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_color(if done { p.muted } else { p.ink })
                                    .child(gpui_base::SelectableText::new(("checklist-label", i), item.label)),
                            )
                            .children(item.note.map(|note| {
                                muted(p, "")
                                    .text_color(if blocked { p.red } else { p.muted })
                                    .child(gpui_base::SelectableText::new(("checklist-note", i), note))
                            })),
                    )
            }),
        ));
    let title = string(data, &["title"])
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "Checklist".into());
    Some(frame(p, ctx.text_scale, title, width, body, None))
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
            el.bg(if p.appearance == crate::theme::Appearance::Light {
                gpui::rgb(0xf7faf6).into()
            } else {
                tone(p, "good").1
            })
        })
        .child(content)
}

pub(super) fn compare(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let items = list(data, &["items"], 2, 4)?;
    let pick = optional(data.get("pick"), strict_string)?;
    let options = items
        .iter()
        .map(|item| {
            let name = strict_string(item.get("name")?)?;
            let tag = optional(item.get("tag"), strict_string)?;
            let note = optional(item.get("note"), strict_string)?;
            let facts = field(item, &["facts", "specs", "attributes", "values"])?.as_object()?;
            facts.values().map(fact).collect::<Option<Vec<_>>>()?;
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
    let label_cell = |text: String| {
        row_cell(
            p,
            muted(p, text).text_size(ctx.text_scale.size(crate::theme::TypeRole::Meta)),
            false,
        )
            .flex_basis(px(label_width))
            .flex_shrink(1.)
            .min_w(px(110.))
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
    let header = div().flex().child(label_cell(String::new())).children(
        options
            .iter()
            .zip(&option_widths)
            .map(|((name, badge, _, _), width)| {
                let best = pick.as_ref() == Some(name);
                row_cell(
                    p,
                    div()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                        .when(best, |el| el.child(tag(p, "Recommended", "good")))
                        .children(badge.clone().map(|badge| tag(p, badge, "neutral"))),
                    best,
                )
                .min_h(px(43.))
                .flex_basis(px(*width))
                .flex_shrink(1.)
                .min_w(px(150.))
            }),
    );
    let body = div()
        .child(header)
        .children(keys.into_iter().map(|key| {
            div().flex().child(label_cell(key.clone())).children(
                options
                    .iter()
                    .zip(&option_widths)
                    .map(|((name, _, _, facts), width)| {
                        row_cell(
                            p,
                            div()
                                .child(facts.get(key).and_then(fact).unwrap_or_else(|| "—".into())),
                            pick.as_ref() == Some(name),
                        )
                        .flex_basis(px(*width))
                        .flex_shrink(1.)
                        .min_w(px(150.))
                    }),
            )
        }))
        .when(options.iter().any(|(_, _, note, _)| note.is_some()), |el| {
            el.child(
                div().flex().child(label_cell("Notes".into())).children(
                    options
                        .iter()
                        .zip(&option_widths)
                        .map(|((name, _, note, _), width)| {
                            row_cell(
                                p,
                                muted(p, note.clone().unwrap_or_default()),
                                pick.as_ref() == Some(name),
                            )
                            .flex_basis(px(*width))
                            .flex_shrink(1.)
                            .min_w(px(150.))
                        }),
                ),
            )
        });
    let width = label_width + option_widths.iter().sum::<f32>();
    Some(card(
        data,
        ctx,
        "Compare",
        width,
        div()
            .id("compare-table")
            .overflow_x_scroll()
            // As the web's auto table layout: columns shrink toward their minimums before the card scrolls.
            .child(body.w_full().min_w(px(label_width.min(110.) + 150. * option_widths.len() as f32))),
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

pub(super) fn kv(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let mut groups = Vec::new();
    if let Some(items) = field(data, &["items", "rows", "facts", "entries", "data"]) {
        groups.push((None, kv_rows(items)?));
    }
    if let Some(raw) = data.get("groups") {
        if let Some(map) = raw.as_object() {
            for (name, rows) in map {
                groups.push((Some(name.clone()), kv_rows(rows)?));
            }
        } else {
            for group in raw.as_array()? {
                groups.push((
                    optional(field(group, &["title", "name", "label"]), text)?,
                    kv_rows(field(group, &["items", "rows", "facts", "entries"])?)?,
                ));
            }
        }
    }
    if !groups.iter().any(|(_, rows)| !rows.is_empty()) {
        return None;
    }
    let p = ctx.palette;
    let body = div()
        .px(px(16.))
        .py(px(6.))
        .children(groups.into_iter().map(|(name, rows)| {
            div()
                .children(
                    name.map(|name| muted(p, name).font_weight(FontWeight::SEMIBOLD).mt(px(7.))),
                )
                .children(rows.into_iter().map(|(key, value, hint)| {
                    div()
                        .flex()
                        .gap(px(20.))
                        .border_b_1()
                        .border_color(p.soft)
                        .py(px(7.))
                        .child(muted(p, key).w(relative(0.37)).flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(value)
                                .children(hint.map(|hint| muted(p, hint))),
                        )
                }))
        }));
    Some(card(data, ctx, "Details", 560., body))
}

pub(super) fn proscons(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let items = match data.get("items") {
        Some(_) => list(data, &["items"], 1, 4)?,
        None if data.get("options").is_some_and(Value::is_array) => list(data, &["options"], 1, 4)?,
        None if data.get("pros").is_some() || data.get("cons").is_some() => {
            std::slice::from_ref(data)
        }
        None => return None,
    };
    let pick = optional(data.get("pick"), text)?;
    let verdict = optional(data.get("verdict"), text)?;
    let p = ctx.palette;
    let points = |row: &Value, key: &str| {
        optional(row.get(key), |value| {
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
        })
        .map(Option::unwrap_or_default)
    };
    let columns =
        |title: &'static str, mark: &'static str, kind: &'static str, values: Vec<String>| {
            div().min_w_0().flex_1().child(muted(p, title)).children(
                values
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .map(move |value| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .py(px(3.))
                            .child(tag(p, mark, kind))
                            .child(div().min_w_0().child(value))
                    }),
            )
        };
    let options = items
        .iter()
        .map(|item| {
            item.as_object()?;
            let name = optional(item.get("name"), text)?;
            let best = name.is_some() && name == pick;
            let note = if std::ptr::eq(item, data) {
                None
            } else {
                optional(item.get("verdict"), text)?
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
                            .children(name)
                            .when(best, |el| el.child(tag(p, "Recommended", "good"))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(24.))
                            .child(columns("Pros", "+", "good", points(item, "pros")?))
                            .child(columns("Cons", "−", "bad", points(item, "cons")?)),
                    )
                    .children(note.map(|note| muted(p, note).mt(px(7.)))),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    Some(card(
        data,
        ctx,
        "Pros and cons",
        640.,
        div()
            .children(options)
            .children(verdict.map(|value| muted(p, format!("Verdict · {value}")).p(px(14.)))),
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
            Value::Bool(true) => Self::Mark(1., "Good", "good"),
            Value::Bool(false) => Self::Mark(0., "Poor", "bad"),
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
                        Self::Mark(1., "Good", "good")
                    }
                    "ok" | "okay" | "partial" | "some" | "mixed" | "fair" | "~" | "±" => {
                        Self::Mark(0.5, "Partial", "warning")
                    }
                    "bad" | "no" | "n" | "false" | "fail" | "poor" | "✗" | "✕" | "❌" | "-" => {
                        Self::Mark(0., "Poor", "bad")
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

pub(super) fn matrix(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let weights = optional(data.get("weights"), |value| {
        value
            .as_array()?
            .iter()
            .map(nonnegative)
            .collect::<Option<Vec<_>>>()
    })?
    .unwrap_or_default();
    let pick = optional(data.get("pick"), text)?;
    let limit = optional(data.get("max"), |v| nonnegative(v).filter(|n| *n > 0.))?;
    let criteria = list(data, &["criteria", "columns"], 1, 12)?
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let weighted =
                |weight: Option<f64>| weight.or_else(|| weights.get(i).copied()).unwrap_or(1.);
            if let Some(name) = text(c) {
                return Some((name, weighted(None)));
            }
            Some((
                text(c.get("name")?)?,
                weighted(optional(c.get("weight"), nonnegative)?),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let options = list(data, &["options", "items", "rows"], 1, 6)?
        .iter()
        .map(|option| {
            let name = text(option.get("name")?)?;
            let tag = optional(option.get("tag"), text)?;
            let raw = option.get("scores")?;
            let scores = if let Some(list) = raw.as_array() {
                let all = list.iter().map(Score::parse).collect::<Option<Vec<_>>>()?;
                let mut scores: Vec<_> = all.into_iter().take(criteria.len()).collect();
                scores.resize_with(criteria.len(), || Score::Empty);
                scores
            } else {
                let obj = raw.as_object()?;
                for value in obj.values() {
                    Score::parse(value)?;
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
    let label_size = ctx.text_scale.size(crate::theme::TypeRole::Meta);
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
            .child(row_cell(p, div(), false))
            .children(options.iter().enumerate().map(|(i, (name, badge, _))| {
                row_cell(
                    p,
                    div()
                        .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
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
                                                    "Recommended"
                                                } else {
                                                    "Top score"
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
                )
            }));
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
            .child(row_cell(
                p,
                muted(
                    p,
                    if weighted {
                        format!("{name} ×{weight}")
                    } else {
                        name.clone()
                    },
                )
                .text_size(label_size),
                false,
            ))
            .children(options.iter().enumerate().map(|(j, (_, _, scores))| {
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
                            div()
                                .id(("score-mark", i * options.len() + j))
                                .aria_label(*label)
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
                        Score::Text(value) => div().child(value.clone()).into_any_element(),
                    },
                    best == Some(j),
                )
            }))
    });
    let body = div().child(header).children(rows).when(show_total, |el| {
        el.child(
            div()
                .flex()
                .child(row_cell(
                    p,
                    muted(
                        p,
                        if weighted {
                            "Weighted score"
                        } else if numeric.is_some() {
                            "Average"
                        } else {
                            "Overall"
                        },
                    )
                    .text_size(label_size)
                    .text_color(p.ink),
                    false,
                ))
                .children(totals.iter().enumerate().map(|(j, n)| {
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
                    )
                })),
        )
    });
    let width = 140. + options.len() as f32 * 172.;
    Some(card_with_header(
        data,
        ctx,
        "Scores",
        width,
        div()
            .id("matrix-table")
            .overflow_x_scroll()
            .child(body.min_w(px(110. + options.len() as f32 * 124.))),
        weighted.then(|| muted(p, "weighted").into_any_element()),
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

pub(super) fn files(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let p = ctx.palette;
    let mut add = 0.;
    let mut del = 0.;
    let mut rows = Vec::new();
    for (index, item) in list(data, &["items", "files", "paths"], 0, 60)?
        .iter()
        .enumerate()
    {
        let (path, status, note) = if let Some(path) = text(item) {
            (path, None, None)
        } else {
            item.as_object()?;
            (
                optional(field(item, &["path", "file", "name"]), text)?.unwrap_or_default(),
                optional(item.get("status"), text)?,
                optional(field(item, &["note", "why"]), text)?,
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
        let line = count(&["line"]).map(|n| n as usize).or(inline_line);
        let status = file_status(status);
        let deleted = status.is_some_and(|(_, label, _)| label == "Deleted");
        let changed = status.is_some();
        let label = line.map_or_else(|| path.clone(), |line| format!("{path}:{line}"));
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
                    Some((_, status, _)) => format!("{status}: {label}"),
                    None => label.clone(),
                })
                .py(px(5.))
                .when(!deleted, |el| {
                    el.role(Role::Button)
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .hover(|el| el.bg(p.hover))
                        .on_click(move |_, window, cx| {
                            let _ = desktop.update(cx, |app, cx| {
                                if app.is_selected(&session_id)
                                    && !(changed && app.open_latest_file_diff(&path, window, cx))
                                    && !app.open_file_view(&path, line, window, cx)
                                {
                                    app.store.notice = Some("Not in this session's folder".into());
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
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tone(p, kind).0)
                                .child(mark)
                        })),
                )
                .children(note.map(|note| muted(p, note).pl(px(26.)))),
        );
    }
    if rows.is_empty() {
        return None;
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
            p.appearance != crate::theme::Appearance::Light,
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
            .child(
                div()
                    .min_w_0()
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

pub(super) fn beforeafter(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let common = optional(data.get("lang"), text)?;
    let note = optional(data.get("note"), text)?;
    let side = |name: &str| {
        let raw = data.get(name)?;
        if let Some(content) = text(raw) {
            return Some((content, None, common.clone()));
        }
        raw.as_object()?;
        let code = optional(raw.get("code"), text)?;
        let fallback = optional(raw.get("text"), text)?;
        Some((
            code.or(fallback).unwrap_or_default(),
            optional(raw.get("label"), text)?,
            optional(raw.get("lang"), text)?.or_else(|| common.clone()),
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
                    .children(lang.map(|lang| muted(p, lang).text_size(px(12.))))
            };
            let height = ((a.len().max(b.len()) + 2) as f32 * 20.).clamp(64., 480.);
            return Some(card(
                data,
                ctx,
                "Before and after",
                680.,
                div()
                    .child(
                        div()
                            .flex()
                            .border_b_1()
                            .border_color(p.line)
                            .child(heading(before_label, "Before", before_lang))
                            .child(heading(after_label, "After", after_lang)),
                    )
                    .child(CodeDiff { files, height })
                    .children(note.map(|note| muted(p, note).p(px(12.)))),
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
                    .when(code, |el| el.font_family(CODE_FONT).text_size(px(12.)))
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
        "Before and after",
        680.,
        div()
            .child(
                div()
                    .flex()
                    .child(pane(
                        before_label.unwrap_or_else(|| "Before".into()),
                        before_lang,
                        a,
                        removed,
                        false,
                    ))
                    .child(pane(
                        after_label.unwrap_or_else(|| "After".into()),
                        after_lang,
                        b,
                        added,
                        true,
                    )),
            )
            .children(note.map(|note| muted(p, note).p(px(12.)))),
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
        limit: Option<usize>,
        closed: &BTreeSet<String>,
        p: Palette,
        meta: gpui::Pixels,
        toggle: &Rc<dyn Fn(String, &mut App)>,
    ) -> AnyElement {
        let expanded = self
            .open
            .unwrap_or_else(|| limit.is_none_or(|limit| depth < limit))
            != closed.contains(&id);
        let branch = !self.children.is_empty();
        let name = self.name.clone();
        let icon = crate::panels::file_icons::image(
            &name,
            self.directory,
            expanded && branch,
            p.appearance != crate::theme::Appearance::Light,
        );
        let label = format!(
            "{}{name}",
            if self.directory { "Folder: " } else { "File: " }
        );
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
                    .map(|note| muted(p, note).text_size(meta).flex_1().min_w_0()),
            );
        let row = div()
            .id(SharedString::from(id.clone()))
            .role(if branch { Role::Button } else { Role::ListItem })
            .aria_label(label)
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
                    .flex_shrink_0()
                    .text_color(color(p, "--faint", p.muted))
                    .children(branch.then_some(if expanded { "⌄" } else { "›" })),
            )
            .children(icon.map(|icon| img(icon).size(px(16.)).mt(px(2.)).flex_none()))
            .child(heading)
            .children(self.status.map(|(short, _, kind)| tag(p, short, kind)))
            .when(branch, |el| {
                let toggle = toggle.clone();
                let key = id.clone();
                el.aria_expanded(expanded)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .on_click(move |_, _, cx| toggle(key.clone(), cx))
            });
        div()
            .child(row)
            .when(expanded && branch, |el| {
                el.child(
                    div()
                        .relative()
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
                            node.render(format!("{id}/{i}"), depth + 1, limit, closed, p, meta, toggle)
                        })),
                )
            })
            .into_any_element()
    }
}

pub(super) fn tree(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let root = optional(data.get("root"), text)?.filter(|value| !value.is_empty());
    optional(data.get("paths"), |value| {
        value
            .as_array()?
            .iter()
            .map(text)
            .collect::<Option<Vec<_>>>()
    })?;
    let limit = optional(data.get("depth"), |v| {
        nonnegative(v).filter(|n| n.fract() == 0.)
    })?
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
        return None;
    }
    Some(card(
        data,
        ctx,
        "File tree",
        600.,
        TreeBody {
            nodes,
            limit,
            palette: ctx.palette,
            meta: ctx.text_scale.size(crate::theme::TypeRole::Meta),
        },
    ))
}

#[derive(IntoElement)]
struct TreeBody {
    nodes: Vec<Node>,
    limit: Option<usize>,
    palette: Palette,
    meta: gpui::Pixels,
}

impl RenderOnce for TreeBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("tree-branches", cx, |_, _| BTreeSet::<String>::new());
        let closed = state.read(cx);
        let handle = state.clone();
        let toggle: Rc<dyn Fn(String, &mut App)> = Rc::new(move |id, cx| {
            handle.update(cx, |closed, cx| {
                if !closed.remove(&id) {
                    closed.insert(id);
                }
                cx.notify();
            });
        });
        div()
            .id("tree-list")
            .role(Role::List)
            .pt(px(8.))
            .pr(px(10.))
            .pb(px(10.))
            .pl(px(8.))
            .children(self.nodes.iter().enumerate().map(|(i, node)| {
                node.render(i.to_string(), 0, self.limit, closed, self.palette, self.meta, &toggle)
            }))
    }
}
