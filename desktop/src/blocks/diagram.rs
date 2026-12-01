use super::*;
use gpui::{FontWeight, PathBuilder, canvas, point};
use std::collections::HashMap;

struct Node {
    name: String,
    subtitle: Option<String>,
    accented: bool,
}

struct Edge {
    source: usize,
    destination: usize,
    label: Option<String>,
    accented: bool,
}

pub(super) fn diagram(data: &Value, ctx: &BlockContext<'_>) -> Option<AnyElement> {
    let nodes = optional(data.get("nodes"), Value::as_array)?
        .map(Vec::as_slice)
        .unwrap_or_default();
    let edges = optional(
        ["edges", "links", "arrows"]
            .iter()
            .filter_map(|key| data.get(key))
            .find(|v| !v.is_null()),
        Value::as_array,
    )?
    .map(Vec::as_slice)
    .unwrap_or_default();
    if nodes.len() > 40 || edges.len() > 80 || nodes.len() + edges.len() == 0 {
        return None;
    }
    let accent = optional(data.get("accent"), |raw| {
        raw.as_array()?.iter().map(text).collect::<Option<Vec<_>>>()
    })?
    .unwrap_or_default();
    let direction = optional(data.get("direction"), |v| {
        v.as_str()
            .filter(|s| matches!(*s, "LR" | "TB" | "right" | "down"))
    })?;
    let mut graph = Vec::new();
    let mut ids = HashMap::new();
    let add = |id: String,
               name: String,
               subtitle: Option<String>,
               graph: &mut Vec<Node>,
               ids: &mut HashMap<String, usize>| {
        *ids.entry(id).or_insert_with(|| {
            graph.push(Node {
                name,
                subtitle,
                accented: false,
            });
            graph.len() - 1
        })
    };
    for node in nodes {
        let (id, label, subtitle) = if let Some(id) = text(node) {
            (id.clone(), id, None)
        } else {
            node.as_object()?;
            let id = optional(node.get("id"), text)?;
            let label = optional(node.get("label"), text)?;
            let name = optional(node.get("name"), text)?;
            let title = optional(node.get("title"), text)?;
            let sub = optional(node.get("sub"), text)?;
            let note = optional(node.get("note"), text)?;
            let label = label.or(name).or(title);
            (
                id.clone().or_else(|| label.clone()).unwrap_or_default(),
                label.or(id).unwrap_or_default(),
                sub.or(note),
            )
        };
        if !id.is_empty() {
            let label = if label.is_empty() { id.clone() } else { label };
            add(id, label, subtitle, &mut graph, &mut ids);
        }
    }
    let mut links = Vec::new();
    for edge in edges {
        let (from, to, label, highlighted) = if let Some(parts) = edge.as_array() {
            if !(2..=3).contains(&parts.len()) {
                return None;
            }
            (
                text(&parts[0])?,
                text(&parts[1])?,
                optional(parts.get(2), text)?,
                false,
            )
        } else {
            edge.as_object()?;
            let from = optional(edge.get("from"), text)?;
            let source = optional(edge.get("source"), text)?;
            let to = optional(edge.get("to"), text)?;
            let target = optional(edge.get("target"), text)?;
            (
                from.or(source).unwrap_or_default(),
                to.or(target).unwrap_or_default(),
                optional(edge.get("label"), text)?,
                optional(edge.get("accent"), Value::as_bool)?.unwrap_or(false),
            )
        };
        if from.is_empty() || to.is_empty() || from == to {
            continue;
        }
        let accented = highlighted
            || accent
                .windows(2)
                .any(|pair| pair[0] == from && pair[1] == to);
        let source = add(from.clone(), from, None, &mut graph, &mut ids);
        let destination = add(to.clone(), to, None, &mut graph, &mut ids);
        graph[source].accented |= accented;
        graph[destination].accented |= accented;
        links.push(Edge {
            source,
            destination,
            label,
            accented,
        });
    }
    if graph.is_empty() {
        return Some(card(data, ctx, "Diagram", 360., div()));
    }

    let mut outgoing = vec![Vec::new(); graph.len()];
    for edge in &links {
        outgoing[edge.source].push(edge.destination);
    }
    let mut order = Vec::with_capacity(graph.len());
    let mut active = vec![false; graph.len()];
    let mut seen = vec![false; graph.len()];
    let mut backward = Vec::new();
    for i in 0..graph.len() {
        visit(
            i,
            &outgoing,
            &mut active,
            &mut seen,
            &mut order,
            &mut backward,
        );
    }
    let mut depth = vec![0; graph.len()];
    for i in order.into_iter().rev() {
        for &dest in &outgoing[i] {
            if !backward.contains(&(i, dest)) {
                depth[dest] = depth[dest].max(depth[i] + 1);
            }
        }
    }
    let layers = depth.iter().copied().max().unwrap_or(0) + 1;
    let mut groups = vec![Vec::new(); layers];
    for (i, &layer) in depth.iter().enumerate() {
        groups[layer].push(i);
    }
    let forward = |edge: &Edge| !backward.contains(&(edge.source, edge.destination));
    let mut order: Vec<_> = depth
        .iter()
        .enumerate()
        .map(|(node, &layer)| groups[layer].iter().position(|&i| i == node).unwrap_or(0))
        .collect();
    for pass in 0..4 {
        let down = pass % 2 == 0;
        for layer in 0..layers.saturating_sub(1) {
            let l = if down { layer + 1 } else { layers - 2 - layer };
            let position =
                |node: usize| (order[node] as f32 + 0.5) / groups[depth[node]].len() as f32;
            let mut ranked = groups[l]
                .iter()
                .map(|&node| {
                    let peers = links
                        .iter()
                        .filter(|edge| forward(edge))
                        .filter_map(|edge| {
                            if down && edge.destination == node {
                                Some(edge.source)
                            } else if !down && edge.source == node {
                                Some(edge.destination)
                            } else {
                                None
                            }
                        });
                    let (total, count) = peers.fold((0., 0), |(sum, count), peer| {
                        (sum + position(peer), count + 1)
                    });
                    let score = if count > 0 {
                        total / count as f32
                    } else {
                        position(node)
                    };
                    (node, score)
                })
                .collect::<Vec<_>>();
            ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then(order[a.0].cmp(&order[b.0])));
            for (i, (node, _)) in ranked.into_iter().enumerate() {
                groups[l][i] = node;
                order[node] = i;
            }
        }
    }
    let label_width = |label: &str| (label.chars().count() as f32 * 6.6).min(120.) + 12.;
    let sizes = graph
        .iter()
        .map(|node| {
            let width = (node.name.chars().count() as f32 * 7.4).max(
                node.subtitle
                    .as_ref()
                    .map_or(0., |sub| sub.chars().count() as f32 * 6.6),
            );
            let width = (width + 28.).clamp(64., 176.);
            // Text that hits the width cap wraps, so the box grows by its estimated line count.
            let lines = |text: &str, glyph: f32| {
                ((text.chars().count() as f32 * glyph) / ((width - 14.) * 0.9)).ceil().max(1.)
            };
            let name = lines(&node.name, 7.4);
            let sub = node.subtitle.as_deref().map_or(0., |sub| lines(sub, 6.6));
            (width, 19. + 17. * name + 15. * sub)
        })
        .collect::<Vec<_>>();
    let column_widths = groups
        .iter()
        .map(|group| group.iter().map(|&node| sizes[node].0).fold(0., f32::max))
        .collect::<Vec<_>>();
    let gaps = (0..layers)
        .map(|l| {
            if l + 1 == layers {
                return 0.;
            }
            (links
                .iter()
                .filter(|edge| forward(edge) && depth[edge.source] == l)
                .filter_map(|edge| edge.label.as_deref().map(label_width))
                .fold(0., f32::max)
                + 20.)
                .clamp(44., 132.)
        })
        .collect::<Vec<_>>();
    let wide = 28. + column_widths.iter().sum::<f32>() + gaps.iter().sum::<f32>();
    let room = 760.;
    let vertical = matches!(direction, Some("TB" | "down")) || wide > room;
    let mut positions = vec![point(px(0.), px(0.)); graph.len()];
    let (extent_x, extent_y) = if vertical {
        let mut y = 10.;
        let mut widest: f32 = 0.;
        for (layer, group) in groups.iter().enumerate() {
            let mut rows = vec![(Vec::new(), 0_f32)];
            for &node in group {
                let current = rows.last_mut().expect("layout has a row");
                if current.1 + 14. + sizes[node].0 > room - 62. && !current.0.is_empty() {
                    rows.push((vec![node], sizes[node].0));
                } else {
                    current.1 += sizes[node].0 + if current.0.is_empty() { 0. } else { 14. };
                    current.0.push(node);
                }
            }
            for (nodes, width) in rows {
                widest = widest.max(width);
                let height = nodes.iter().map(|&i| sizes[i].1).fold(0., f32::max);
                let mut x = (room - width) / 2.;
                for node in nodes {
                    let (w, h) = sizes[node];
                    positions[node] = point(px(x), px(y + (height - h) / 2.));
                    x += w + 14.;
                }
                y += height + 12.;
            }
            if layer + 1 != layers {
                y += if links
                    .iter()
                    .any(|e| forward(e) && depth[e.source] == layer && e.label.is_some())
                {
                    36.
                } else {
                    24.
                };
            }
        }
        for at in &mut positions {
            at.x -= px((room - widest) / 2. - 14.);
        }
        (
            widest + 28. + if backward.is_empty() { 0. } else { 34. },
            y - 2.,
        )
    } else {
        let heights = groups
            .iter()
            .map(|group| {
                group.iter().map(|&node| sizes[node].1).sum::<f32>()
                    + 16. * group.len().saturating_sub(1) as f32
            })
            .collect::<Vec<_>>();
        let inner = heights.iter().copied().fold(0., f32::max);
        let mut x = 14.;
        for (l, group) in groups.iter().enumerate() {
            let mut y = 10. + (inner - heights[l]) / 2.;
            for &node in group {
                let (w, h) = sizes[node];
                positions[node] = point(px(x + (column_widths[l] - w) / 2.), px(y));
                y += h + 16.;
            }
            x += column_widths[l] + gaps[l];
        }
        (
            wide,
            inner + 20. + if backward.is_empty() { 0. } else { 34. },
        )
    };
    let centers = positions
        .iter()
        .zip(&sizes)
        .map(|(&at, &(w, h))| at + point(px(w / 2.), px(h / 2.)))
        .collect::<Vec<_>>();
    let right = positions
        .iter()
        .zip(&sizes)
        .map(|(at, &(w, _))| at.x + px(w))
        .max()
        .unwrap_or(px(0.));
    let bottom = positions
        .iter()
        .zip(&sizes)
        .map(|(at, &(_, h))| at.y + px(h))
        .max()
        .unwrap_or(px(0.));
    let mut incoming = vec![(0, 1); links.len()];
    let mut outgoing = vec![(0, 1); links.len()];
    for node in 0..graph.len() {
        for (out, ports) in [(true, &mut outgoing), (false, &mut incoming)] {
            let mut edges = links
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    forward(e)
                        && if out {
                            e.source == node
                        } else {
                            e.destination == node
                        }
                })
                .collect::<Vec<_>>();
            let cross = |e: &Edge| {
                let at = centers[if out { e.destination } else { e.source }];
                if vertical { at.x } else { at.y }
            };
            edges.sort_by(|a, b| cross(a.1).cmp(&cross(b.1)));
            for (i, &(edge, _)) in edges.iter().enumerate() {
                ports[edge] = (i, edges.len());
            }
        }
    }

    let p = ctx.palette;
    let mut summary = graph
        .iter()
        .map(|node| node.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let mut paths = Vec::new();
    let mut labels = Vec::new();
    for (i, edge) in links.iter().enumerate() {
        let a = positions[edge.source];
        let b = positions[edge.destination];
        let (aw, ah) = sizes[edge.source];
        let (bw, bh) = sizes[edge.destination];
        let spread = |(i, count): (usize, usize), room: f32| {
            let steps = count.saturating_sub(1);
            if steps == 0 {
                return px(0.);
            }
            px((i as f32 - steps as f32 / 2.) * 9_f32.min(room / steps as f32))
        };
        let s = centers[edge.source];
        let t = centers[edge.destination];
        let (start, end, control_a, control_b) = match (vertical, forward(edge)) {
            (false, false) => {
                let y = bottom + px(26.);
                (
                    point(s.x, a.y + px(ah)),
                    point(t.x, b.y + px(bh + 1.)),
                    point(s.x, y),
                    point(t.x, y),
                )
            }
            (true, false) => {
                let x = (right + px(26.)).min(px(extent_x - 4.));
                (
                    point(a.x + px(aw), s.y),
                    point(b.x + px(bw + 1.), t.y),
                    point(x, s.y),
                    point(x, t.y),
                )
            }
            (false, true) => {
                let start = point(a.x + px(aw), s.y + spread(outgoing[i], ah - 16.));
                let end = point(b.x - px(1.), t.y + spread(incoming[i], bh - 16.));
                let bend = ((end.x - start.x) / 2.).max(px(18.));
                (
                    start,
                    end,
                    point(start.x + bend, start.y),
                    point(end.x - bend, end.y),
                )
            }
            (true, true) => {
                let start = point(s.x + spread(outgoing[i], aw - 24.), a.y + px(ah));
                let end = point(t.x + spread(incoming[i], bw - 24.), b.y - px(1.));
                let bend = ((end.y - start.y) / 2.).max(px(14.));
                (
                    start,
                    end,
                    point(start.x, start.y + bend),
                    point(end.x, end.y - bend),
                )
            }
        };
        let tint = if edge.accented { p.accent } else { p.muted };
        let weight = px(if edge.accented { 1.8 } else { 1.2 });
        if let Some(label) = edge.label.as_ref() {
            let middle = (start + control_a * 3. + control_b * 3. + end) / 8.;
            let width = px(label_width(label));
            let left =
                (middle.x - width / 2.).clamp(px(2.), (px(extent_x - 2.) - width).max(px(2.)));
            labels.push(
                div()
                    .id(("edge-label", i))
                    .absolute()
                    .left(left)
                    .top(middle.y - px(11.))
                    .w(width)
                    .truncate()
                    .text_center()
                    .text_size(px(12.))
                    .text_color(tint)
                    .rounded(px(4.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.line)
                    .child(label.clone()),
            );
        }
        summary.push_str(&format!(
            "; {} to {}{}",
            graph[edge.source].name,
            graph[edge.destination].name,
            edge.label
                .as_ref()
                .map_or(String::new(), |label| format!(" via {label}"))
        ));
        paths.push((start, end, control_a, control_b, tint, weight));
    }
    let paint = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for &(start, end, c1, c2, tint, weight) in &paths {
                let offset = bounds.origin;
                let mut path = PathBuilder::stroke(weight);
                path.move_to(start + offset);
                path.cubic_bezier_to(end + offset, c1 + offset, c2 + offset);
                let delta = end - c2;
                let angle = f32::from(delta.y).atan2(f32::from(delta.x));
                for turn in [-0.55_f32, 0.55] {
                    path.move_to(end + offset);
                    path.line_to(
                        end + offset
                            - point(px(8. * (angle + turn).cos()), px(8. * (angle + turn).sin())),
                    );
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint);
                }
            }
        },
    )
    .size_full();
    let diagram = div()
        .id("diagram")
        .role(Role::Image)
        .aria_label(summary)
        .w(px(extent_x))
        .h(px(extent_y))
        .flex_none()
        .relative()
        .child(paint)
        .children(graph.into_iter().zip(positions).zip(sizes).map(
            |((node, at), (node_w, node_h))| {
                div()
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .w(px(node_w))
                    .h(px(node_h))
                    .px(px(7.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if node.accented { p.accent } else { p.line2 })
                    .bg(if node.accented { p.bg } else { p.surface })
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(13.))
                            .text_center()
                            .child(node.name),
                    )
                    .children(
                        node.subtitle
                            .map(|sub| muted(p, sub).text_size(px(12.)).text_center()),
                    )
            },
        ))
        .children(labels);
    Some(card(
        data,
        ctx,
        "Diagram",
        extent_x.clamp(400., 760.),
        div()
            .id("diagram-scroll")
            .overflow_x_scroll()
            .child(div().w_full().min_w(px(extent_x)).flex().justify_center().child(diagram)),
    ))
}

fn visit(
    i: usize,
    outgoing: &[Vec<usize>],
    active: &mut [bool],
    seen: &mut [bool],
    order: &mut Vec<usize>,
    backward: &mut Vec<(usize, usize)>,
) {
    if seen[i] {
        return;
    }
    seen[i] = true;
    active[i] = true;
    for &dest in &outgoing[i] {
        if active[dest] {
            backward.push((i, dest));
        } else {
            visit(dest, outgoing, active, seen, order, backward);
        }
    }
    active[i] = false;
    order.push(i);
}
