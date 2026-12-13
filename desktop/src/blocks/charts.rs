use crate::i18n::{tr, trf};
use super::*;
use crate::theme::block_motion::duration::{CHART_AXIS, CHART_BAR, CHART_LINE, DONUT_LEGEND, DONUT_SWEEP};
use gpui::{
    Bounds, FontWeight, PathBuilder, Pixels, Point, Size, Window, canvas, fill, point, rgb, size,
};
use gpui_component::chart::{AreaChart, LineChart};
use std::{f32::consts::{FRAC_PI_2, TAU}, time::Instant};

const Y_AXIS_LABEL_WIDTH: Pixels = px(34.);

fn display_number(number: f64, decimals: usize) -> String {
    if !crate::i18n::pt_br() {
        return number.to_string();
    }
    let rounded = format!("{number:.decimals$}");
    let (whole, fraction) = rounded.split_once('.').unwrap_or((&rounded, ""));
    let (sign, digits) = whole.strip_prefix('-').map_or(("", whole), |digits| ("-", digits));
    let mut text = sign.to_owned();
    for (index, digit) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push('.');
        }
        text.push(char::from(digit));
    }
    let fraction = fraction.trim_end_matches('0');
    if !fraction.is_empty() {
        text.push(',');
        text.push_str(fraction);
    }
    text
}

fn colors(p: Palette) -> [Hsla; 6] {
    ["--c1", "--c2", "--c3", "--c4", "--c5", "--c6"]
        .into_iter()
        .zip([0x2f74c0, 0xd4693f, 0xb0469a, 0x1f9a6c, 0xc98a00, 0xc94a4a])
        .map(|(key, fallback)| color(p, key, rgb(fallback).into()))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or([p.ink; 6])
}

fn labeled_plot(summary: String, plot: impl IntoElement) -> gpui::Stateful<Div> {
    div()
        .id("plot")
        .role(Role::Image)
        .aria_label(summary)
        .child(plot)
}

fn legend_item(ctx: &BlockContext<'_>, tint: Hsla, label: String) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(div().size(px(8.)).rounded(px(2.)).bg(tint))
        .child(
            div()
                .text_size(ctx.text_scale.reading_size(TypeRole::Caption))
                .text_color(ctx.palette.muted)
                .child(found_text(ctx, label)),
        )
}

fn values(value: &Value, min: usize, max: usize) -> Option<Vec<f64>> {
    let array = value.as_array()?;
    (min..=max).contains(&array.len()).then_some(())?;
    array.iter().map(Value::as_f64).collect()
}

fn chart_tone(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|name| matches!(*name, "good" | "bad" | "neutral"))
}

struct Series {
    name: String,
    values: Vec<f64>,
    tint: Hsla,
}

pub(super) fn chart(data: &Value, ctx: &VisualContext<'_, '_>) -> Option<AnyElement> {
    let raw = data.get("kind")?.as_str()?;
    if raw == "stat" && data.get("legacySpec").is_some() {
        let p = ctx.palette;
        let unit = data.get("unit").and_then(Value::as_str).unwrap_or_default();
        let values = data.get("series")?.as_array()?.first()?.get("values")?.as_array()?;
        let labels = data.get("labels")?.as_array()?;
        let body =
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .p(px(14.))
                .children(values.iter().enumerate().filter_map(|(index, value)| {
                    let value = value.as_f64()?;
                    let name = labels.get(index).and_then(Value::as_str).unwrap_or_default().to_owned();
                    Some(
                        div()
                            .w(px(140.))
                            .p(px(6.))
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(24. * ctx.text_scale.multiplier()))
                                    .child(format!("{}{unit}", display_number(value, 2))),
                            )
                            .child(muted(p, name)),
                    )
                }));
        return Some(card(data, ctx, tr("Stats"), 640., body));
    }
    let kind = match raw {
        "bar" | "column" | "line" | "area" => raw,
        raw if raw.eq_ignore_ascii_case("horizontal") => "bar",
        raw if raw.eq_ignore_ascii_case("vertical") => "column",
        _ => return None,
    };
    let mut labels = list(data, &["labels", "categories", "x"], 1, usize::MAX)?
        .iter()
        .map(text)
        .collect::<Option<Vec<_>>>()?;
    let unit = optional(data.get("unit"), strict_string)?.unwrap_or_default();
    let stacked = optional(data.get("stacked"), Value::as_bool)?.unwrap_or(false);
    let p = ctx.palette;
    let shades = colors(p);
    let series = list(data, &["series", "data", "datasets"], 1, 4)?;
    let single = series.len() == 1;
    let series = series
        .iter()
        .enumerate()
        .map(|(i, series)| {
            let name = optional(field(series, &["name", "label"]), strict_string)?
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| trf("Series {n}", &[("n", &(i + 1))]));
            Some(Series {
                name,
                values: values(field(series, &["values", "data"])?, 1, usize::MAX)?,
                tint: if single { p.ink } else { shades[i] },
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let count = series
        .iter()
        .fold(labels.len(), |n, series| n.max(series.values.len()));
    labels.extend((labels.len()..count).map(|i| (i + 1).to_string()));
    let summary = labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let values = series
                .iter()
                .filter_map(|s| s.values.get(i).map(|n| format!("{} {}{unit}", s.name, display_number(*n, 6))))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{label}: {values}")
        })
        .collect::<Vec<_>>()
        .join("; ");
    let stacked = stacked && matches!(kind, "bar" | "column");
    let heading = {
        let mut cells = vec![tr("Label").to_owned()];
        cells.extend(series.iter().map(|s| s.name.clone()));
        if stacked {
            cells.push(tr("Total").into());
        }
        cells
    };
    let records = labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let mut fields = vec![label.clone()];
            fields.extend(series.iter().map(|s| {
                s.values
                    .get(i)
                    .map_or_else(|| "—".into(), |value| format!("{}{unit}", display_number(*value, 2)))
            }));
            if stacked {
                let total: f64 = series.iter().filter_map(|s| s.values.get(i)).sum();
                fields.push(format!("{}{unit}", display_number(total, 2)));
            }
            fields
        })
        .collect();
    let horizontal = kind == "bar";
    let bars = horizontal || kind == "column";
    let zoom = ctx.stage.map_or(1., |stage| stage.scale);
    let motion = ctx.motion.as_ref().map(|motion| motion.progress.clone()).unwrap_or_default();
    let height = if horizontal {
        let row_height = if !stacked && series.len() > 1 {
            series.len() as f32 * 12. + 12.
        } else {
            30.
        };
        count as f32 * row_height
    } else {
        192.
    };
    let legend = div().flex().flex_wrap().gap(px(10.)).children(
        series
            .iter()
            .map(|s| legend_item(ctx, s.tint, s.name.clone())),
    );
    let legacy = data.get("legacySpec").is_some();
    let metadata = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(px(8.))
        .when(ctx.stage.is_some(), |el| el.px(px(16.)).pt(px(8.)))
        .when(!single, |el| el.child(legend))
        .when(
            !unit.is_empty()
                && !matches!(unit.as_str(), "%" | "$" | "€" | "£")
                && !(legacy && single && kind == "line"),
            |el| el.child(
                muted(p, unit.clone())
                    .when(ctx.stage.is_some() && single && !horizontal && (bars || legacy), |unit| {
                        unit.w(Y_AXIS_LABEL_WIDTH).text_right()
                    }),
            ),
        )
        .children((legacy && single && kind == "line").then(|| {
            muted(
                p,
                format!(
                    "{}{unit}",
                    series[0].values.last().copied().unwrap_or_default()
                ),
            )
        }))
        .into_any_element();
    let plot = if single && !legacy && !bars {
        let s = &series[0];
        let set: Vec<_> = labels
            .iter()
            .cloned()
            .zip(s.values.iter().copied())
            .collect();
        let name = s.name.clone();
        let tint = s.tint;
        let plot = match kind {
            "area" => AreaChart::new(set)
                .x(|(name, _)| name.clone())
                .y(|(_, n)| *n)
                .name(name)
                .stroke(tint)
                .fill(tint.opacity(0.12))
                .linear()
                .appear(false)
                .into_any_element(),
            _ => LineChart::new(set)
                .x(|(name, _)| name.clone())
                .y(|(_, n)| *n)
                .name(name)
                .stroke(tint)
                .linear()
                .appear(false)
                .dot()
                .into_any_element(),
        };
        MotionFade { body: div().size_full().child(plot), motion, cue: Cue::new(60., CHART_LINE) }
            .into_any_element()
    } else {
        let marks = if kind == "bar" {
            labels.iter().map(|label| found_text(ctx, label.replace(['\r', '\n'], " "))).collect()
        } else {
            Vec::new()
        };
        multi_plot(kind, labels, marks, series, stacked && bars, &unit, legacy, p, motion, ctx.text_scale.multiplier())
    };
    Some(card_with_header(
        data,
        ctx,
        tr("Chart"),
        640.,
        // Horizontal bars pad inside the readout so it spans the card, as the web's `.ub-plot`.
        div().when(!horizontal, |el| el.px(px(16.))).pt(px(if horizontal { 16. } else { 14. })).pb(px(if horizontal { 2. } else { 14. })).child(DataReadout {
            title: trf(
                if stacked { "{title}, stacked {kind} chart. Arrow keys read the values." }
                else { "{title}, {kind} chart. Arrow keys read the values." },
                &[("title", &data.get("title").and_then(Value::as_str).unwrap_or(tr("Chart"))),
                  ("kind", &tr(match kind {
                      "bar" => "bar##chart",
                      "line" => "line##chart",
                      "area" => "area##chart",
                      _ => "column##chart",
                  }))],
            ),
            focus_last: !bars,
            stride: 1,
            columns: heading,
            records,
            p,
            body: Box::new(move |_| labeled_plot(summary, div().relative().h(px(height * zoom)).w_full().child(plot))
                .when(horizontal, |el| el.px(px(16.)))
                .into_any_element()),
        }),
        Some(metadata),
    ))
}

#[allow(clippy::too_many_arguments)]
fn multi_plot(
    kind: &str,
    labels: Vec<String>,
    marks: Vec<AnyElement>,
    series: Vec<Series>,
    stacked: bool,
    unit: &str,
    legacy: bool,
    p: Palette,
    motion: MotionProgress,
    text_scale: f32,
) -> AnyElement {
    let horizontal = kind == "bar";
    let bars = horizontal || kind == "column";
    let area = kind == "area" || (legacy && kind == "line" && series.len() == 1);
    let count = labels.len();
    let mut ranges = vec![Vec::with_capacity(series.len()); count];
    let mut lo = 0_f64;
    let mut hi = 0_f64;
    for (i, row) in ranges.iter_mut().enumerate() {
        let (mut positive, mut negative) = (0., 0.);
        for (j, s) in series.iter().enumerate() {
            let Some(value) = s.values.get(i).copied() else {
                continue;
            };
            let baseline = if !stacked {
                0.
            } else if value >= 0. {
                let previous = positive;
                positive += value;
                previous
            } else {
                let previous = negative;
                negative += value;
                previous
            };
            lo = lo.min(baseline + value);
            hi = hi.max(baseline + value);
            row.push((j, baseline, baseline + value));
        }
    }
    let intervals = if legacy { 2 } else { 4 };
    let approximate = (hi - lo) / f64::from(intervals);
    // Horizontal bars have no axis, so the web scales them to the data and the longest bar fills the row.
    if !horizontal && approximate.is_finite() && approximate > 0. {
        let magnitude = 10_f64.powf(approximate.log10().floor());
        if let Some(step) = [1., 2., 2.5, 5., 10.]
            .map(|n| n * magnitude)
            .into_iter()
            .find(|step| *step >= approximate)
        {
            let min = (lo / step).floor() * step;
            let max = min + f64::from(intervals) * step;
            if max.is_finite() && max >= hi {
                lo = min;
                hi = max;
            }
        }
    } else if hi == lo {
        hi = 1.;
    }
    let span = (hi - lo).max(f64::EPSILON);
    let strongest = (series.len() == 1 && (horizontal || (legacy && bars))).then(|| {
        series[0]
            .values
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
    });
    let mut tips = Vec::with_capacity(count);
    let readouts = labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let mut rows = series
                .iter()
                .filter_map(|series| {
                    let value = series.values.get(i)?;
                    Some((series.tint, series.name.clone(), format!("{}{unit}", display_number(*value, 2))))
                })
                .collect::<Vec<_>>();
            if stacked {
                let total: f64 = series.iter().filter_map(|s| s.values.get(i)).sum();
                rows.push((p.surface, tr("Total").to_owned(), format!("{}{unit}", display_number(total, 2))));
            }
            let accessibility = rows
                .iter()
                .map(|(_, name, value)| format!("{name}: {value}"))
                .collect::<Vec<_>>()
                .join(", ");
            let cell = div()
                .id(("plot-point", i))
                .group("plot-band")
                .role(Role::Group)
                .aria_label(format!("{label}: {accessibility}"))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .when(!bars, |el| {
                    el.flex().justify_center().child(
                        div()
                            .id("plot-guide")
                            .w(px(1.))
                            .h_full()
                            .bg(p.muted.opacity(0.55))
                            .opacity(0.)
                            .group_hover("plot-band", |el| el.opacity(1.)),
                    )
                })
                .hover(|el| el.bg(p.hover.opacity(0.24)));
            tips.push((label.clone(), rows));
            if !bars && (i == 0 || i + 1 == count) && count > 1 {
                cell.flex_grow(0.5)
            } else {
                cell
            }
        })
        .collect::<Vec<_>>();
    let value_unit = if horizontal { String::new() } else { unit.to_owned() };
    let value_room = ranges.iter().flatten()
        .map(|(_, start, end)| format!("{}{value_unit}", display_number(end - start, 2)).chars().count())
        .max().unwrap_or_default() as f32 * 6. + 10.;
    // Where the web's readout points for row i: past the bar's value label, a column's top, a line's mean.
    let anchor: TipAnchor = {
        let ranges = ranges.clone();
        let value_unit = value_unit.clone();
        Rc::new(move |i, area, window| {
            let (w, h) = (area.width, area.height);
            let row = ranges.get(i).map(Vec::as_slice).unwrap_or_default();
            if horizontal {
                let room = value_room * f32::from(u8::from(lo < 0.) + u8::from(hi > 0.));
                let plot_width = (w - px(room)).max(px(40.));
                let negative_room = if lo < 0. { px(value_room) } else { px(0.) };
                let x = |value: f64| negative_room + plot_width * (((value - lo) / span) as f32);
                let slot = h / count as f32;
                let end = row.iter().fold(x(0_f64.max(lo)), |far, &(_, start, end)| {
                    let label = if stacked {
                        0.
                    } else {
                        5. + text_width(window, &format!("{}{value_unit}", display_number(end - start, 2)), px(11.))
                    };
                    far.max(x(start).max(x(end)) + px(label))
                });
                point(end, slot * i as f32 + slot / 2.)
            } else if bars {
                let plot_height = (h - px(16.)).max(px(1.));
                let y = |value: f64| h - plot_height * ((value - lo) / span) as f32;
                let slot = w / count as f32;
                let top = row
                    .iter()
                    .fold(y(0_f64.max(lo)), |top, &(_, _, end)| top.min(y(end.max(0.))));
                point(slot * i as f32 + slot / 2., top + px(8.))
            } else {
                let y = |value: f64| h - h * ((value - lo) / span) as f32;
                let spacing = w / count.saturating_sub(1).max(1) as f32;
                let mean = if row.is_empty() {
                    h / 2.
                } else {
                    row.iter().fold(px(0.), |sum, &(_, _, end)| sum + y(end)) / row.len() as f32
                };
                point(spacing * i as f32, mean)
            }
        })
    };
    let chart = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let w = bounds.size.width;
            let h = bounds.size.height;
            let plot_width = if horizontal {
                (w - px(value_room * f32::from(u8::from(lo < 0.) + u8::from(hi > 0.)))).max(px(40.))
            } else {
                w
            };
            let plot_height = if bars && !horizontal {
                (h - px(16.)).max(px(1.))
            } else {
                h
            };
            let negative_room = if horizontal && lo < 0. { px(value_room) } else { px(0.) };
            let x = |value: f64| negative_room + plot_width * (((value - lo) / span) as f32);
            let y = |value: f64| h - plot_height * ((value - lo) / span) as f32;
            let origin = bounds.origin;
            let rect = |x, y, w, h| Bounds {
                origin: origin + point(x, y),
                size: size(w, h),
            };
            if !horizontal {
                for line in 0..=intervals {
                    let value = lo + span * f64::from(line) / f64::from(intervals);
                    window.paint_quad(fill(rect(px(0.), y(value), w, px(1.)),
                        p.line.opacity(motion.at(Cue::new(0., CHART_AXIS)))));
                }
            }
            if bars {
                let slot = if horizontal { h } else { w } / count as f32;
                let width = if horizontal {
                    px(if !stacked && series.len() > 1 { 12. } else { 18. })
                } else {
                    slot * 0.66 / if stacked { 1. } else { series.len() as f32 }
                };
                for (i, row) in ranges.iter().enumerate() {
                    for &(j, start, end) in row {
                        let step = (320. / count.max(1) as f32).min(60.);
                        let delay = i as f32 * step + if stacked { 0. } else { j as f32 * 40. };
                        let progress = motion.at(Cue::new(delay, CHART_BAR));
                        let value = end - start;
                        let base = if stacked { start * f64::from(progress) } else { start };
                        let end = base + value * f64::from(progress);
                        let row_padding = if horizontal {
                            (slot - width * if stacked { 1. } else { series.len() as f32 } + px(2.)) / 2.
                        } else {
                            slot * 0.17
                        };
                        let cross = slot * i as f32 + row_padding
                            + if stacked { px(0.) } else { width * j as f32 };
                        let square = if horizontal {
                            rect(
                                x(base).min(x(end)),
                                cross,
                                (x(end) - x(base)).abs(),
                                (width - px(2.)).max(px(1.)),
                            )
                        } else {
                            rect(
                                cross,
                                y(base).min(y(end)),
                                (width - px(2.)).max(px(1.)),
                                (y(end) - y(base)).abs(),
                            )
                        };
                        let highlight = strongest.is_none_or(|best| start + value >= best);
                        let ink = if horizontal && strongest.is_some() {
                            if highlight { p.ink } else { p.muted.opacity(0.55) }
                        } else {
                            series[j].tint.opacity(if highlight { 1. } else { 0.45 })
                        };
                        let bar = fill(square, ink);
                        window.paint_quad(if horizontal || legacy {
                            bar.corner_radii(px(3.))
                        } else {
                            bar
                        });
                        let label_room = if horizontal { px(10.) } else { px(18.) };
                        if !stacked && (series.len() == 1 || width >= label_room) {
                            let label_opacity = motion.at(Cue::new(delay + 270., 250.));
                            if label_opacity <= 0. {
                                continue;
                            }
                            let label: SharedString = format!("{}{value_unit}", display_number(value, 2)).into();
                            let style = window.text_style();
                            let run = gpui::TextRun {
                                len: label.len(),
                                font: style.font(),
                                color: p.ink.opacity(label_opacity),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let text =
                                window
                                    .text_system()
                                    .shape_line(label, px(11.), &[run], None);
                            let position = if horizontal {
                                point(
                                    x(base).max(x(end)) + px(5.),
                                    cross + (width - px(14.)) / 2.,
                                )
                            } else {
                                point(
                                    cross + (width - text.width) / 2.,
                                    y(base).min(y(end)) - px(16.),
                                )
                            };
                            let _ = text.paint(
                                origin + position,
                                px(14.),
                                gpui::TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                }
            } else {
                let spacing = w / count.saturating_sub(1).max(1) as f32;
                for (j, s) in series.iter().enumerate() {
                    let progress = motion.at(Cue::new(60. + j as f32 * 70., CHART_LINE).draw());
                    let last_x = origin.x + spacing * s.values.len().saturating_sub(1) as f32 * progress;
                    let mut points = s
                        .values
                        .iter()
                        .enumerate()
                        .map(|(i, n)| origin + point(spacing * i as f32, y(*n)));
                    let Some(first) = points.next() else { continue };
                    let mut stroke = PathBuilder::stroke(px(2.));
                    let mut shape = PathBuilder::fill();
                    let base = origin.y + y(0.);
                    stroke.move_to(first);
                    shape.move_to(point(first.x, base));
                    shape.line_to(first);
                    let mut last = first;
                    for p in points {
                        if p.x > last_x {
                            let t = (last_x - last.x) / (p.x - last.x);
                            let point = last + (p - last) * t;
                            stroke.line_to(point);
                            shape.line_to(point);
                            last = point;
                            break;
                        }
                        stroke.line_to(p);
                        shape.line_to(p);
                        last = p;
                    }
                    if area {
                        shape.line_to(point(last.x, base));
                        shape.close();
                        if let Ok(path) = shape.build() {
                            window.paint_path(path, s.tint.opacity(0.12));
                        }
                    }
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, s.tint);
                    }
                    for (i, value) in s.values.iter().enumerate().filter(|(i, _)| {
                        (!area && count <= 24) || (legacy && i + 1 == s.values.len())
                    }) {
                        if origin.x + spacing * i as f32 > last_x {
                            continue;
                        }
                        let last = i + 1 == s.values.len();
                        let radius = px(if last { 3. } else { 2. });
                        window.paint_quad(fill(
                            rect(
                                spacing * i as f32 - radius,
                                y(*value) - radius,
                                radius * 2.,
                                radius * 2.,
                            ),
                            if legacy && last { p.red } else { s.tint },
                        ));
                    }
                }
            }
        },
    )
    .size_full();
    let horizontal_labels = || {
        let stride = count.div_ceil(8).max(1);
        div()
            .flex()
            .gap(px(3.))
            .children(labels.iter().enumerate().map(|(i, name)| {
                muted(
                    p,
                    if i == 0
                        || i + 1 == count
                        || (legacy && i == count / 2)
                        || (!legacy && i % stride == 0)
                    {
                        name.clone()
                    } else {
                        String::new()
                    },
                )
                .flex_1()
                .min_w_0()
                .text_size(px(11. * text_scale))
                .truncate()
                .text_center()
                .when(!bars && i == 0, |label| label.text_left())
                .when(!bars && i + 1 == count, |label| label.text_right())
            }))
    };
    let interactive_plot = PlotTips {
        horizontal,
        chart: chart.into_any_element(),
        cells: readouts,
        tips,
        anchor,
        p,
    };
    if horizontal {
        div()
            .size_full()
            .flex()
            .child(BarLabels { labels, marks, palette: p, text_scale })
            .child(div().flex_1().min_w_0().h_full().child(interactive_plot))
            .into_any_element()
    } else {
        div()
            .size_full()
            .flex()
            .gap(px(7.))
            .child(
                div()
                    .flex_none()
                    .w(Y_AXIS_LABEL_WIDTH)
                    .pb(px(18.))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .items_end()
                    .children((0..=intervals).rev().map(|i| {
                        let value = lo + span * f64::from(i) / f64::from(intervals);
                        muted(
                            p,
                            if value.abs() >= 1_000_000. || (value != 0. && value.abs() < 0.01) {
                                format!("{value:.1e}")
                            } else {
                                format!("{value:.2}")
                                    .trim_end_matches('0')
                                    .trim_end_matches('.')
                                    .to_owned()
                            },
                        )
                        .text_size(px(10. * text_scale))
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(interactive_plot))
                    .child(horizontal_labels()),
            )
            .into_any_element()
    }
}

#[derive(IntoElement)]
struct BarLabels {
    labels: Vec<String>,
    marks: Vec<AnyElement>,
    palette: Palette,
    text_scale: f32,
}

impl RenderOnce for BarLabels {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let label_size = px(11. * self.text_scale);
        // Size the column for its scaled labels, up to the web's width cap.
        let width = self.labels.iter().flat_map(|label| label.lines())
            .map(|label| text_width(window, label, px(12. * self.text_scale)))
            .fold(0_f32, f32::max);
        div()
            .flex()
            .flex_col()
            .h_full()
            .w(px(width.min(220.).ceil() + 12.))
            .max_w(relative(0.4))
            .flex_none()
            .pr(px(12.))
            .children(self.labels.into_iter().zip(self.marks).enumerate().map(|(index, (name, mark))| {
                div()
                    .id(("bar-label", index))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_color(self.palette.muted)
                            .child(mark)
                            .w_full()
                            .min_w_0()
                            .text_size(label_size)
                            .truncate(),
                    )
                    .tooltip(move |window, cx| {
                        crate::theme::Tip::new(name.clone()).build(window, cx)
                    })
            }))
    }
}

#[derive(IntoElement)]
struct DataReadout {
    title: String,
    focus_last: bool,
    stride: usize,
    columns: Vec<String>,
    records: Vec<Vec<String>>,
    body: Box<dyn FnOnce(Option<usize>) -> AnyElement>,
    p: Palette,
}

fn chart_data_table(columns: &[String], records: &[Vec<String>]) -> gpui::Stateful<Div> {
    div()
        .id("plot-data")
        .role(Role::Table)
        .aria_label(tr("Chart values"))
        .absolute()
        .size(px(0.))
        .overflow_hidden()
        .children(std::iter::once(columns).chain(records.iter().map(Vec::as_slice))
            .enumerate().map(|(row, values)| {
                div().id(("plot-record", row)).role(Role::Row).children(
                    values.iter().enumerate().map(|(cell, value)| {
                        div().id(("plot-value", cell))
                            .role(if row == 0 { Role::ColumnHeader } else { Role::Cell })
                            .aria_label(value.clone())
                    }),
                )
            }))
}

impl RenderOnce for DataReadout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let last = self.records.len().saturating_sub(1);
        let first = if self.focus_last { last } else { 0 };
        let stride = self.stride;
        let state = window.use_keyed_state("data-readout", cx, |_, cx| {
            (cx.focus_handle(), None::<Option<usize>>)
        });
        let (focus, selected) = state.read(cx);
        let focus = focus.clone();
        let focused = focus.is_focused(window);
        if !focused && selected.is_some() {
            let state = state.clone();
            window.on_next_frame(move |window, cx| {
                state.update(cx, |(focus, selected), _| {
                    if !focus.is_focused(window) {
                        *selected = None;
                    }
                });
            });
        }
        let active = focused
            .then_some(selected.unwrap_or(Some(first)))
            .flatten();
        let live = active
            .and_then(|index| self.records.get(index))
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(index, value)| {
                        if index == 0 {
                            value.clone()
                        } else {
                            format!("{}: {value}", self.columns[index])
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            });
        let table = window.is_a11y_active().then(|| chart_data_table(&self.columns, &self.records));
        div()
            .id("data-readout-plot")
            .role(Role::Group)
            .aria_label(self.title)
            .track_focus(&focus)
            .tab_stop(true)
            .on_key_down(move |event, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if !matches!(
                    key,
                    "left" | "right" | "up" | "down" | "home" | "end" | "escape"
                ) {
                    return;
                }
                cx.stop_propagation();
                state.update(cx, |(_, selection), cx| {
                    let current = selection.flatten().unwrap_or(first);
                    *selection = Some(match key {
                        "left" => Some(current.saturating_sub(1)),
                        "right" => Some(current.saturating_add(1).min(last)),
                        "up" => Some(current.saturating_sub(stride)),
                        "down" => Some(current.saturating_add(stride).min(last)),
                        "home" => Some(0),
                        "end" => Some(last),
                        _ => None,
                    });
                    cx.notify();
                });
            })
            .child((self.body)(active))
            .children(live.map(|text| {
                div()
                    .id("plot-readout")
                    .role(Role::Status)
                    .aria_label(text.clone())
                    .mt(px(6.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .text_color(p.ink)
                    .bg(p.soft)
                    .child(text)
            }))
            .children(table)
    }
}

type TipAnchor = Rc<dyn Fn(usize, Size<Pixels>, &mut Window) -> Point<Pixels>>;

/// The web's `.ub-tip`: shown at once on hover, beside the hovered row's marks, flipped left near the edge.
#[derive(IntoElement)]
struct PlotTips {
    horizontal: bool,
    chart: AnyElement,
    cells: Vec<gpui::Stateful<gpui::Div>>,
    tips: Vec<(String, Vec<(Hsla, String, String)>)>,
    anchor: TipAnchor,
    p: Palette,
}

impl RenderOnce for PlotTips {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let state = window.use_keyed_state("plot-tips", cx, |_, _| {
            (None::<usize>, Size::<Pixels>::default())
        });
        let (active, area) = *state.read(cx);
        let tip = active
            .filter(|_| area.width > px(0.))
            .and_then(|i| Some((i, self.tips.get(i)?)))
            .map(|(i, (name, rows))| {
                let at = (self.anchor)(i, area, window);
                let meta = px(13.);
                let title = text_width(window, name, meta);
                let widest = rows.iter().fold(title, |widest, (_, label, value)| {
                    let label = if label.is_empty() { 0. } else { 7. + text_width(window, label, meta) };
                    widest.max(19. + text_width(window, value, meta) + label)
                });
                let tw = px(widest.min(240.) + 22.);
                let th = px(17. + 18.2 * (rows.len() + 1) as f32);
                let x = if at.x + px(14.) + tw <= area.width - px(4.) {
                    at.x + px(14.)
                } else {
                    (at.x - px(14.) - tw).max(px(4.))
                };
                let y = (at.y - th / 2.).max(px(2.)).min(area.height - th - px(2.));
                let spoken = rows
                    .iter()
                    .map(|(_, label, value)| format!("{label} {value}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                div()
                    .id("plot-tip")
                    .role(Role::Status)
                    .aria_label(format!("{name}: {spoken}"))
                    .absolute()
                    .left(x)
                    .top(y)
                    .max_w(px(260.))
                    .pt(px(6.))
                    .pb(px(7.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.surface)
                    .shadow_md()
                    .text_size(meta)
                    .line_height(relative(1.4))
                    .whitespace_nowrap()
                    .child(muted(p, name.clone()).mb(px(2.)).truncate())
                    .children(rows.iter().map(|(tint, label, value)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(div().flex_none().w(px(12.)).h(px(2.)).rounded(px(1.)).bg(*tint))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(value.clone()),
                            )
                            .when(!label.is_empty(), |row| row.child(muted(p, label.clone())))
                    }))
            });
        let measure = state.clone();
        div()
            .relative()
            .size_full()
            .child(self.chart)
            .child(
                canvas(
                    move |bounds, _, cx| measure.update(cx, |s, _| s.1 = bounds.size),
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .when(self.horizontal, |el| el.flex_col())
                    .children(self.cells.into_iter().enumerate().map(|(i, cell)| {
                        let state = state.clone();
                        cell.on_hover(move |hovered, _, cx| {
                            state.update(cx, |s, cx| {
                                if *hovered {
                                    s.0 = Some(i);
                                } else if s.0 == Some(i) {
                                    s.0 = None;
                                }
                                cx.notify();
                            })
                        })
                    })),
            )
            .children(tip)
    }
}

pub(super) fn stats(data: &Value, ctx: &VisualContext<'_, '_>) -> Option<AnyElement> {
    let p = ctx.palette;
    let items = list(data, &["items", "metrics"], 1, 6)?;
    let columns = if items.len() > 4 { 3 } else { items.len() };
    let tiles = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let label = strict_string(field(item, &["label", "name", "title"])?)?;
            let value = text(item.get("value")?)?;
            let delta = optional(item.get("delta"), text)?;
            let trend = optional(item.get("trend"), |value| values(value, 2, 60))?;
            let style = optional(item.get("tone"), chart_tone)?.unwrap_or("neutral");
            let hint = optional(item.get("hint"), strict_string)?;
            let body = div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .gap(px(3.))
                .px(px(18.))
                .py(px(14.))
                .border_b_1()
                .border_r_1()
                .border_color(p.soft)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .w_full()
                        .min_w_0()
                        .gap(px(6.))
                        .child(
                            // Like the web, a value too wide for its tile wraps instead of being cut.
                            div()
                                .min_w_0()
                                .max_w_full()
                                .text_size(px(24. * ctx.text_scale.multiplier()))
                                .line_height(px(29. * ctx.text_scale.multiplier()))
                                .font_weight(FontWeight::BOLD)
                                .child(value),
                        )
                        .children(delta.map(|value| tag(p, value, style))),
                )
                .child(muted(p, label).min_w_0().text_size(ctx.text_scale.reading_size(crate::theme::TypeRole::Meta)))
                .children(hint.map(|s| muted_inline(p, ("stat-hint", i), s).text_size(ctx.text_scale.reading_size(TypeRole::Caption))))
                .children(trend.map(|series| {
                    let summary = trf("Trend: {series}", &[("series", &format_args!("{series:?}"))]);
                    let chart = LineChart::new(series.into_iter().enumerate())
                        .id(("spark", i))
                        .x(|(i, _)| i.to_string())
                        .y(|(_, value)| *value)
                        .stroke(p.accent)
                        .appear(false)
                        .interactive(false)
                        .x_axis(false)
                        .y_axis(false)
                        .grid(false);
                    labeled_plot(summary, div().mt(px(9.)).h(px(28.)).child(chart))
                }));
            Some(body)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(card(
        data,
        ctx,
        tr("Stats"),
        columns as f32 * 190. - 1.,
        StatsGrid { tiles, columns, occurrence: ctx.motion.as_ref().map(|motion| motion.key.clone()) },
    ))
}

// The web's `.ub-stats` container queries: fewer columns when the card body is narrow.
#[derive(IntoElement)]
struct StatsGrid {
    tiles: Vec<gpui::Div>,
    columns: usize,
    occurrence: Option<ElementId>,
}

impl gpui::RenderOnce for StatsGrid {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let count = self.tiles.len();
        let natural = self.columns;
        let fit = move |width: gpui::Pixels| {
            if width < px(340.) {
                1
            } else if (count == 4 && width < px(640.)) || (count >= 3 && count != 4 && width < px(520.)) {
                2.min(natural)
            } else {
                natural
            }
        };
        let state = occurrence_state(window, cx, "stats-columns", self.occurrence, || natural);
        let columns = (*state.read(cx)).clamp(1, natural);
        let mut rows = Vec::new();
        let mut rest = self.tiles.into_iter().peekable();
        while rest.peek().is_some() {
            rows.push(div().flex().children(rest.by_ref().take(columns)));
        }
        div()
            .on_children_prepainted(move |bounds, window, cx| {
                let Some(bounds) = bounds.first() else { return };
                let next = fit(bounds.size.width);
                if next != *state.read(cx) {
                    let state = state.clone();
                    window.on_next_frame(move |window, cx| update_measurement(&state, next, window, cx));
                }
            })
            .id("stats-grid")
            .child(div().w_full().children(rows))
    }
}

pub(super) fn donut(data: &Value, ctx: &VisualContext<'_, '_>) -> Option<AnyElement> {
    let p = ctx.palette;
    let unit = optional(data.get("unit"), strict_string)?.unwrap_or_default();
    let suffix = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    let center = optional(data.get("center"), strict_string)?.unwrap_or_else(|| tr("Total").into());
    let title = optional(data.get("total"), text)?;
    let shades = colors(p);
    let items = list(data, &["items"], 1, 6)?
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let n = item.get("value")?.as_f64()?;
            (n >= 0.).then_some((text(item.get("label")?)?, n, shades[i]))
        })
        .collect::<Option<Vec<_>>>()?;
    let total = items.iter().map(|(_, value, _)| value).sum::<f64>();
    if total <= 0. {
        return None;
    }
    let parts: Vec<_> = items
        .iter()
        .map(|(name, value, _)| format!("{name} {value}{suffix}, {:.0}%", value / total * 100.))
        .collect();
    let summary = trf("Total {total}{suffix}; {parts}", &[("total", &display_number(total, 2)), ("suffix", &suffix), ("parts", &parts.join("; "))]);
    let labels = items.iter().map(|(label, _, _)| found_text(ctx, label.clone())).collect();
    Some(card_with_header(
        data,
        ctx,
        tr("Share"),
        500.,
        DonutPlot {
            items, labels, total, suffix, center, summary, p,
            title: title.unwrap_or_else(|| total.to_string()),
            zoom: ctx.stage.map_or(1., |stage| stage.scale),
            text_scale: ctx.text_scale.multiplier(),
            lite: ctx.motion.as_ref().is_some_and(|motion| motion.lite),
            motion: ctx.motion.as_ref().map(|motion| motion.progress.clone()).unwrap_or_default(),
        },
        (!unit.is_empty()).then(|| muted(p, unit).into_any_element()),
    ))
}

#[derive(IntoElement)]
struct DonutPlot {
    items: Vec<(String, f64, Hsla)>,
    labels: Vec<AnyElement>,
    total: f64,
    suffix: String,
    center: String,
    summary: String,
    title: String,
    p: Palette,
    zoom: f32,
    text_scale: f32,
    lite: bool,
    motion: MotionProgress,
}

#[derive(Default)]
struct DonutHover {
    index: Option<usize>,
    from: [f32; 6],
    started: Option<Instant>,
}

impl DonutHover {
    fn shade(&self, i: usize) -> f32 {
        let target = f32::from(self.index.is_some_and(|on| on != i));
        self.started.map_or(target, |at| {
            let t = crate::theme::bezier([0.25, 0.1, 0.25, 1.], (at.elapsed().as_secs_f32() / 0.15).min(1.));
            self.from[i] + (target - self.from[i]) * t
        })
    }

    fn select(&mut self, index: Option<usize>, animated: bool) {
        if self.index != index {
            self.from = std::array::from_fn(|i| self.shade(i));
            self.index = index;
            self.started = animated.then(Instant::now);
        }
    }
}

impl RenderOnce for DonutPlot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let state = window.use_keyed_state("donut-hover", cx, |_, _| DonutHover::default());
        let narrow = window.use_keyed_state("donut-width", cx, |window, _| window.viewport_size().width < px(400.));
        let stacked = *narrow.read(cx);
        let hover = state.read(cx);
        let active = hover.index;
        let animate = !self.lite && !cx.reduce_motion();
        let redraw = animate && hover.started.is_some_and(|at| at.elapsed().as_millis() < 150);
        let shade = std::array::from_fn::<_, 6, _>(|i| if animate {
            hover.shade(i)
        } else {
            f32::from(active.is_some_and(|on| on != i))
        });
        let radius = 63. * self.zoom;
        let sweep = self.motion.at(Cue::new(0., DONUT_SWEEP).draw()) * TAU;
        let gap = if self.items.iter().filter(|(_, n, _)| *n > 0.).count() > 1 {
            2. * self.zoom / radius
        } else {
            0.
        };
        let mut arcs = [(0., 0., p.ink); 6];
        let mut start = 0.;
        for (i, (_, value, tint)) in self.items.iter().enumerate() {
            let end = start + (*value / self.total) as f32 * TAU;
            let middle = (start + end) / 2.;
            arcs[i] = ((start + gap / 2.).min(middle), (end - gap / 2.).max(middle), *tint);
            start = end;
        }
        let ring_bounds = Rc::new(Cell::new(gpui::Bounds::default()));
        let painted = ring_bounds.clone();
        let stroke = 22. * self.zoom;
        let ring = canvas(move |bounds, _, _| painted.set(bounds), move |bounds, _, window, _| {
            let center = bounds.center();
            let at = |angle: f32| {
                let (sin, cos) = (angle - FRAC_PI_2).sin_cos();
                center + point(px(radius * cos), px(radius * sin))
            };
            for (i, (start, end, tint)) in arcs.into_iter().enumerate() {
                let end = end.min(sweep);
                if end - start < 0.0001 {
                    continue;
                }
                let mut path = PathBuilder::stroke(px(stroke));
                let mid = (start + end) / 2.;
                path.move_to(at(start));
                for angle in [mid, end] {
                    path.arc_to(point(px(radius), px(radius)), px(0.), false, true, at(angle));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint.opacity(1. - 0.72 * shade[i]));
                }
            }
        }).absolute().size_full();
        let (main, caption) = active.and_then(|i| self.items.get(i)).map_or_else(
            || (self.title, self.center),
            |(label, value, _)| (format!("{}{}", display_number(*value, 2), self.suffix), format!("{} · {label}", donut_percent(*value, self.total))),
        );
        let width = self.items.iter().map(|(_, n, _)| n.to_string().len()).max().unwrap_or(1);
        let ring_state = state.clone();
        let leave = state.clone();
        let keyboard = state.clone();
        let count = self.items.len();
        let table = window.is_a11y_active().then(|| {
            let columns = [tr("Label"), tr("Value"), tr("Share")].map(str::to_owned);
            let records = self.items.iter().map(|(label, value, _)| vec![
                label.clone(),
                format!("{}{}", display_number(*value, 2), self.suffix),
                donut_percent(*value, self.total),
            ]).collect::<Vec<_>>();
            chart_data_table(&columns, &records)
        });
        div()
            .id("donut-plot")
            .role(Role::Group)
            .aria_label(self.summary)
            .focusable()
            .tab_stop(true)
            .flex()
            .relative()
            .when(stacked, |el| el.flex_col())
            .when(!stacked, |el| el.items_center())
            .w_full()
            .gap(px(22. * self.zoom))
            .px(px(18.))
            .py(px(16.))
            .on_hover(move |inside, window, cx| {
                if !inside {
                    leave.update(cx, |hover, _| hover.select(None, animate));
                    window.refresh();
                }
            })
            .on_key_down(move |event, window, cx| {
                let index = keyboard.read(cx).index;
                let next = match event.keystroke.key.as_str() {
                    "right" | "down" => Some(index.map_or(0, |i| (i + 1) % count)),
                    "left" | "up" => Some(index.map_or(count - 1, |i| (i + count - 1) % count)),
                    "home" => Some(0),
                    "end" => Some(count - 1),
                    "escape" => None,
                    _ => return,
                };
                keyboard.update(cx, |hover, _| hover.select(next, animate));
                cx.stop_propagation();
                window.refresh();
            })
            .child(div().id("donut-ring").relative().flex_none().self_center().size(px(148. * self.zoom))
                .on_mouse_move(move |event, window, cx| {
                    let local = event.position - ring_bounds.get().center();
                    let (x, y) = (f32::from(local.x), f32::from(local.y));
                    if (x.hypot(y) - radius).abs() > stroke / 2. {
                        return;
                    }
                    let angle = (y.atan2(x) + FRAC_PI_2).rem_euclid(TAU);
                    let next = arcs.iter().position(|(start, end, _)| angle >= *start && angle < *end);
                    if next.is_some() && next != ring_state.read(cx).index {
                        ring_state.update(cx, |hover, _| hover.select(next, animate));
                        window.refresh();
                    }
                })
                .child(ring)
                .child(div().absolute().inset_0().flex().flex_col().items_center().justify_center()
                    .child(div().max_w_full().truncate().text_size(px(22. * self.zoom * self.text_scale)).font_weight(FontWeight::BOLD).child(main))
                    .child(muted(p, caption).max_w(px(92. * self.zoom)).text_size(px(12. * self.zoom * self.text_scale)).truncate())))
            .child(div().flex_1().min_w_0().flex().flex_col()
                .children(self.items.into_iter().zip(self.labels).enumerate().map(|(i, ((_, value, tint), label))| {
                    let state = state.clone();
                    let entrance = self.motion.at(Cue::new(arcs[i].0 / TAU * DONUT_SWEEP, DONUT_LEGEND));
                    div().id(("donut-legend", i)).flex().items_center().gap(px(10.))
                        .px(px(6.)).py(px(4.)).rounded(px(6.)).opacity(entrance * (1. - 0.55 * shade[i]))
                        .when(active == Some(i), |el| el.bg(color(p, "--surface2", p.soft)))
                        .on_hover(move |entered, window, cx| {
                            if *entered && state.read(cx).index != Some(i) {
                                state.update(cx, |hover, _| hover.select(Some(i), animate));
                                window.refresh();
                            }
                        })
                        .child(div().size(px(10.)).flex_none().rounded(px(3.)).bg(tint))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .child(div().flex_none().min_w(px(width as f32 * 8.)).whitespace_nowrap().text_right().child(value.to_string()))
                        .child(muted(p, donut_percent(value, self.total)).w(px(44.)).text_right())
                })))
            .children(table)
            .child(canvas(move |bounds, window, cx| {
                if redraw && window.is_visible() && bounds.intersects(&window.content_mask().bounds) {
                    window.request_animation_frame();
                }
                let stacked = bounds.size.width <= px(400. * self.zoom);
                if stacked != *narrow.read(cx) {
                    let narrow = narrow.clone();
                    window.defer(cx, move |window, cx| {
                        narrow.update(cx, |value, _| *value = stacked);
                        window.refresh();
                    });
                }
            }, |_, _, _, _| {}).absolute().inset_0().size_full())
    }
}

fn donut_percent(value: f64, total: f64) -> String {
    let p = value / total * 100.;
    if p >= 10. || p == 0. { format!("{p:.0}%") } else { format!("{p:.1}%") }
}

struct Progress {
    label: String,
    value: f64,
    max: f64,
    target: Option<f64>,
    unit: String,
    hint: Option<String>,
    tint: Hsla,
}

pub(super) fn progress(data: &Value, ctx: &VisualContext<'_, '_>) -> Option<AnyElement> {
    let p = ctx.palette;
    let positive = |v: &Value| v.as_f64().filter(|n| *n > 0.);
    let maximum = optional(data.get("max"), positive)?.unwrap_or(100.);
    let unit = optional(data.get("unit"), strict_string)?.unwrap_or_default();
    let mode = optional(data.get("kind"), |v| {
        v.as_str().filter(|s| matches!(*s, "bar" | "gauge"))
    })?
    .unwrap_or("bar");
    let items = list(data, &["items"], 1, 8)?
        .iter()
        .map(|item| {
            let label = text(item.get("label")?)?;
            let value = item.get("value")?.as_f64()?;
            let max = optional(item.get("max"), positive)?.unwrap_or(maximum);
            let target = optional(item.get("target"), Value::as_f64)?;
            let unit = optional(item.get("unit"), strict_string)?.unwrap_or_else(|| unit.clone());
            let hint = optional(item.get("hint"), strict_string)?;
            let style = optional(item.get("tone"), chart_tone)?.unwrap_or("neutral");
            let tint = if style == "neutral" {
                p.ink
            } else {
                tone(p, style).0
            };
            Some(Progress {
                label,
                value,
                max,
                target,
                unit,
                hint,
                tint,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let records = items
        .iter()
        .map(|item| {
            let unit = &item.unit;
            let detail = item.target.map_or_else(
                || "—".into(),
                |target| {
                    if item.value >= target {
                        trf("{target}{unit}, reached", &[("target", &display_number(target, 2)), ("unit", unit)])
                    } else {
                        trf("{target}{unit}, {delta}{unit} to go", &[("target", &display_number(target, 2)), ("delta", &display_number(target - item.value, 2)), ("unit", unit)])
                    }
                },
            );
            vec![
                item.label.clone(),
                format!("{}{unit}", display_number(item.value, 2)),
                format!("{:.0}%", 100. * item.value / item.max),
                detail,
            ]
        })
        .collect();
    let width = if mode == "gauge" {
        32. + 164. * items.len().min(4) as f32
    } else {
        560.
    };
    let row = div()
        .p(px(14.))
        .flex()
        .gap(px(14.))
        .map(|el| {
            if mode == "gauge" {
                el.flex_wrap()
            } else {
                el.flex_col()
            }
        })
        .children(items.into_iter().enumerate().map(|(i, it)| it.render(p, mode == "gauge", i, ctx.text_scale)));
    Some(card(
        data,
        ctx,
        tr("Progress"),
        width,
        DataReadout {
            title: tr("Progress. Arrow keys read the values.").into(),
            focus_last: false,
            stride: 1,
            columns: [tr("Item"), tr("Value"), tr("Of maximum"), tr("Target")]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            records,
            p,
            body: Box::new(move |_| row.into_any_element()),
        },
    ))
}

impl Progress {
    fn render(self, p: Palette, gauge: bool, index: usize, scale: TextScale) -> AnyElement {
        let value = self.value / self.max;
        let max = if self.unit.is_empty() {
            display_number(self.max, 2)
        } else {
            format!("{} {}", display_number(self.max, 2), self.unit)
        };
        let total = if self.unit.is_empty() && self.max == 100. {
            format!("{}%", display_number(self.value, 2))
        } else {
            format!("{} / {max}", display_number(self.value, 2))
        };
        let target = self.target.map(|n| trf("target {n}", &[("n", &display_number(n, 2))]));
        let marker = self.target.map(|n| (n / self.max).clamp(0., 1.) as f32);
        let summary = format!(
            "{}: {total}{}",
            self.label,
            target.as_ref().map_or(String::new(), |t| format!(", {t}"))
        );
        let remaining = self.target.map_or_else(String::new, |target| {
                if self.value >= target {
                    tr(" · target reached").into()
                } else {
                    trf(" · {n} to go", &[("n", &display_number(target - self.value, 2))])
                }
        });
        let readout = trf(
            "{summary}, {pct}% of maximum{remaining}",
            &[("summary", &summary), ("pct", &format_args!("{:.0}", value * 100.)), ("remaining", &remaining)],
        );
        let track = color(p, "--track", p.soft);
        let tint = self.tint;
        let bar = if gauge {
            let dial = canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = bounds.origin + point(px(66.), px(67.));
                    let angle_at = |t: f32| std::f32::consts::PI * (1. - t);
                    let at = |t, radius: f32| {
                        let angle = angle_at(t);
                        center + point(px(radius * angle.cos()), px(-radius * angle.sin()))
                    };
                    for (fraction, tint) in [(1., track), (value.clamp(0., 1.) as f32, tint)] {
                        if fraction <= 0. {
                            continue;
                        }
                        let mut path = PathBuilder::stroke(px(11.));
                        path.move_to(at(0., 58.));
                        for i in 1..=32 {
                            path.line_to(at(fraction * i as f32 / 32., 58.));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, tint);
                        }
                    }
                    if let Some(target) = marker {
                        let mut path = PathBuilder::stroke(px(2.));
                        path.move_to(at(target, 50.));
                        path.line_to(at(target, 65.));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, p.ink);
                        }
                    }
                },
            )
            .w(px(132.))
            .h(px(70.));
            div()
                .relative()
                .child(dial)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .text_center()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(19. * scale.multiplier()))
                        .child(self.value.to_string()),
                )
                .into_any_element()
        } else {
            div()
                .relative()
                .child(meter(p, value, tint))
                .children(marker.map(|target| {
                    div()
                        .absolute()
                        .left(relative(target))
                        .top(px(-2.))
                        .w(px(2.))
                        .h(px(9.))
                        .bg(p.ink)
                }))
                .into_any_element()
        };
        div()
            .id(gpui::SharedString::from(self.label.clone()))
            .role(Role::Group)
            .aria_label(summary)
            .tooltip(move |window, cx| {
                crate::theme::Tip::new(readout.clone()).build(window, cx)
            })
            .flex()
            .flex_col()
            .gap(px(5.))
            .when(gauge, |el| el.items_center().w(px(150.)))
            .when(!gauge, |el| {
                el.child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(6.))
                        .items_center()
                        .child(div().child(self.label.clone()))
                        .child(muted(p, total)),
                )
            })
            .child(bar)
            .when(gauge, |el| {
                el.child(self.label).child(muted(
                    p,
                    trf(
                        "of {max}{target}",
                        &[("max", &max),
                          ("target", &target.map_or_else(String::new, |target| format!(" · {target}")))],
                    ),
                ))
            })
            .children(self.hint.map(|hint| muted_inline(p, ("progress-hint", index), hint)))
            .into_any_element()
    }
}

pub(super) fn heatmap(data: &Value, ctx: &VisualContext<'_, '_>) -> Option<AnyElement> {
    let rows = list(data, &["rows"], 1, 24)?
        .iter()
        .map(text)
        .collect::<Option<Vec<_>>>()?;
    let cols = list(data, &["cols"], 1, 60)?
        .iter()
        .map(text)
        .collect::<Option<Vec<_>>>()?;
    let grid = list(data, &["values"], 1, usize::MAX)?
        .iter()
        .map(|row| {
            row.as_array()?
                .iter()
                .map(|v| {
                    if v.is_null() {
                        Some(None)
                    } else {
                        v.as_f64().map(Some)
                    }
                })
                .collect::<Option<Vec<_>>>()
        })
        .collect::<Option<Vec<_>>>()?;
    let unit = optional(data.get("unit"), strict_string)?.unwrap_or_default();
    let p = ctx.palette;
    let light_ramp = [
        0xcde2fb, 0xb7d3f6, 0x9ec5f4, 0x86b6ef, 0x6da7ec, 0x5598e7, 0x3987e5, 0x2a78d6, 0x256abf,
        0x1c5cab, 0x184f95, 0x104281, 0x0d366b,
    ];
    let ramp: [Hsla; 13] =
        std::array::from_fn(|i| color(p, &format!("--hm{i}"), rgb(light_ramp[i]).into()));
    let dark = !p.appearance.is_light();
    let mut values = grid.iter().flat_map(|row| row.iter().copied().flatten());
    let (lo, hi) = if let Some(first) = values.next() {
        let (lo, hi) = values.fold((first, first), |(lo, hi), n| (lo.min(n), hi.max(n)));
        (if lo >= 0. && lo <= hi * 0.35 { 0. } else { lo }, hi)
    } else {
        (0., 1.)
    };
    let cell = (480. / cols.len() as f32).clamp(10., 55.);
    let cell_height = if cols.len() <= 10 { 27. } else { 18. };
    let show_values = cell > 12. && rows.len() * cols.len() <= 60;
    let missing = (0..rows.len()).any(|row| {
        grid.get(row).is_none_or(|values| values.len() < cols.len() || values.iter().take(cols.len()).any(Option::is_none))
    });
    let records = rows
        .iter()
        .enumerate()
        .flat_map(|(r, name)| {
            let row = grid.get(r);
            let unit = &unit;
            cols.iter().enumerate().map(move |(c, col)| {
                let value = row
                    .and_then(|row| row.get(c))
                    .copied()
                    .flatten()
                    .map_or_else(|| tr("No data").into(), |value| format!("{}{unit}", display_number(value, 2)));
                vec![format!("{name} · {col}"), value]
            })
        })
        .collect();
    let stride = cols.len();
    let text_scale = ctx.text_scale.multiplier();
    let body = move |active: Option<usize>| {
        let active_row = active.map(|i| i / stride);
        let active_col = active.map(|i| i % stride);
        let col_header = div()
            .flex()
            .gap(px(2.))
            .pl(px(74.))
            .children(cols.iter().enumerate().map(|(c, name)| {
                // Columns share the card's width up to 160px and shrink to fit it, as the web's heatmap pitch.
                muted(p, name.clone())
                    .text_size(px(12. * text_scale))
                    .flex_1()
                    .min_w_0()
                    .max_w(px(160.))
                    .when(active_col == Some(c), |el| el.text_color(p.ink).bg(p.selection))
                    .truncate()
            }));
        let unit_label = unit.as_str();
        let body = div()
            .id("heat-grid")
            .overflow_x_scroll()
            .p(px(14.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(col_header)
                    .children(rows.iter().enumerate().map(|(r, name)| {
                        let row = grid.get(r);
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(muted(p, name.clone()).w(px(72.)).truncate()
                                .when(active_row == Some(r), |el| el.text_color(p.ink).bg(p.selection)))
                            .children(cols.iter().enumerate().map(move |(c, col)| {
                                let value = row.and_then(|row| row.get(c)).copied().flatten();
                                let index = value.map(|n| {
                                    let ratio = if hi == lo {
                                        0.6
                                    } else {
                                        ((n - lo) / (hi - lo)).clamp(0., 1.)
                                    };
                                    (ratio * 12.).round() as usize
                                });
                                let shade = index.map_or(p.soft, |i| ramp[i]);
                                let label = format!(
                                    "{name} · {col}: {}",
                                    value.map_or_else(|| tr("No data").into(), |n| format!("{}{unit_label}", display_number(n, 6)))
                                );
                                div()
                                    .id(format!("heat-{r}-{c}"))
                                    .role(Role::Cell)
                                    .aria_label(label.clone())
                                    .tooltip(move |window, cx| {
                                        crate::theme::Tip::new(label.clone())
                                            .build(window, cx)
                                    })
                                    .flex_1()
                                    .min_w_0()
                                    .max_w(px(160.))
                                    .h(px(cell_height))
                                    .rounded(px(3.))
                                    .border_2()
                                    .border_color(gpui::transparent_black())
                                    .when(active_row == Some(r) || active_col == Some(c), |el| el.border_color(p.selection))
                                    .when(active == Some(r * stride + c), |el| el.border_color(p.ink))
                                    .hover(|style| style.border_color(p.ink))
                                    .bg(shade)
                                    .when_some(value.filter(|_| show_values), |el, n| {
                                        el.text_size(px(10. * text_scale))
                                            .text_center()
                                            .text_color(if (index.unwrap_or_default() > 5) != dark {
                                                Hsla::from(rgb(0xffffff))
                                            } else {
                                                Hsla::from(rgb(0x17253e))
                                            })
                                            .child(n.to_string())
                                    })
                            }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pt(px(8.))
                    .pl(px(74.))
                    .child(muted(p, format!("{}{unit}", display_number(lo, 2))))
                    .child(
                        div()
                            .flex()
                            .w(px(96.))
                            .h(px(8.))
                            .rounded(px(2.))
                            .overflow_hidden()
                            .children(ramp.map(|shade| div().flex_1().bg(shade))),
                    )
                    .child(muted(p, format!("{}{unit}", display_number(hi, 2))))
                    .when(missing, |key| key
                        .child(div().ml(px(10.)).size(px(10.)).rounded(px(2.)).bg(p.soft))
                        .child(muted(p, tr("No data")))),
            );
        body.into_any_element()
    };
    Some(card(
        data,
        ctx,
        tr("Heatmap"),
        640.,
        DataReadout {
            title: tr("Heatmap. Arrow keys read the cells.").into(),
            focus_last: false,
            stride,
            columns: vec![tr("Cell").into(), tr("Value").into()],
            records,
            p,
            body: Box::new(body),
        },
    ))
}
