use crate::i18n::{tr, trf};
use super::*;
use crate::theme::block_motion::duration::{DIAGRAM_ARROW, DIAGRAM_EDGE, DIAGRAM_LABEL, DIAGRAM_NODE};
use gpui::{Bounds, FontWeight, PathBuilder, Pixels, Point, Size, canvas, point, size};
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

pub(super) fn diagram(data: &Value, ctx: &VisualContext<'_, '_>) -> Option<AnyElement> {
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
        return Some(card(data, ctx, tr("Diagram"), 360., div()));
    }

    Some(
        Diagram {
            data: data.clone(),
            key: block_key("diagram", data, ctx),
            session_id: ctx.session_id.to_owned(),
            desktop: ctx.desktop.clone(),
            palette: ctx.palette,
            text_scale: ctx.text_scale,
            stage: ctx.stage,
            motion: ctx.motion.clone(),
            graph,
            links,
            down: matches!(direction, Some("TB" | "down")),
        }
        .into_any_element(),
    )
}

#[derive(IntoElement)]
struct Diagram {
    data: Value,
    key: u64,
    session_id: String,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    text_scale: TextScale,
    stage: Option<FocusStage>,
    motion: Option<VisualMotion>,
    graph: Vec<Node>,
    links: Vec<Edge>,
    down: bool,
}

impl RenderOnce for Diagram {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fallback = f32::from(window.viewport_size().width).clamp(1., 880.);
        let occurrence = self.motion.as_ref().map(|motion| motion.key.clone());
        let measured = occurrence_state(window, cx, "diagram-width", occurrence, || fallback);
        let width = self.stage.map_or(*measured.read(cx), |stage| f32::from(stage.size.width) - 2.);
        let scale = self.text_scale.multiplier() * self.stage.map_or(1., |stage| stage.scale);
        let label_font = px(12. * scale);
        let name_font = px(13. * scale);
        let measure = |window: &mut Window, text: &str, font_size, weight| {
            let text = text.replace('\n', " ");
            let mut font = gpui::font(crate::theme::UI_FONT);
            font.weight = weight;
            let run = gpui::TextRun {
                font,
                ..window.text_style().to_run(text.len())
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(text.into(), font_size, &[run], None)
                    .width,
            )
        };
        let cache = window.use_keyed_state(("diagram-layout", self.key), cx, |_, _| {
            None::<(f32, f32, Rc<Layout>)>
        });
        let layout = cache
            .read(cx)
            .as_ref()
            .filter(|(w, s, _)| *w == width && *s == scale)
            .map(|(_, _, layout)| layout.clone())
            .unwrap_or_else(|| {
                let max_node = (width - 28.).clamp(64., 260. * scale);
                let sizes = self
                    .graph
                    .iter()
                    .map(|node| {
                        let name = measure(window, &node.name, name_font, FontWeight::MEDIUM);
                        let sub = node.subtitle.as_deref().map_or(0., |text| {
                            measure(window, text, label_font, FontWeight::NORMAL)
                        });
                        let width = (name.max(sub).ceil() + 28.).clamp(64., max_node);
                        let height = node.subtitle.as_ref().map_or(36. * scale, |subtitle| {
                            let line_height = px(15. * scale);
                            let run = gpui::TextRun {
                                font: gpui::font(crate::theme::UI_FONT),
                                ..window.text_style().to_run(subtitle.len())
                            };
                            let wrapped = window.text_system().shape_text(
                                subtitle.clone().into(), label_font, &[run], Some(px(width - 20.)), None,
                            ).map_or(line_height, |lines| lines.iter().map(|line| line.size(line_height).height).sum());
                            35. * scale + f32::from(wrapped)
                        });
                        (width, height)
                    })
                    .collect::<Vec<_>>();
                let label_widths = self
                    .links
                    .iter()
                    .map(|edge| {
                        edge.label
                            .as_deref()
                            .filter(|text| !text.trim().is_empty())
                            .map(|text| {
                                px(12.
                                    + measure(window, text, label_font, FontWeight::NORMAL)
                                        .ceil()
                                        .min(880. - 40.))
                            })
                    })
                    .collect::<Vec<_>>();
                let layout = Rc::new(layout(
                    &sizes,
                    &self.links,
                    &label_widths,
                    width,
                    scale,
                    self.down,
                ));
                #[cfg(debug_assertions)]
                if std::env::var_os("TARCSWEB_GPUI_DEBUG_DIAGRAM_LAYOUT").is_some() {
                    let labels = layout.labels.iter().map(|label| label.map(|label| label.rect));
                    let tips = layout.routes.iter().map(Route::tip).collect::<Vec<_>>();
                    eprintln!("diagram room={width} scale={scale} nodes={:?} labels={:?} tips={tips:?}", layout.nodes, labels.collect::<Vec<_>>());
                }
                cache.update(cx, |entry, _| *entry = Some((width, scale, layout.clone())));
                layout
            });
        let body = drawing(
            &self.graph,
            &self.links,
            layout.clone(),
            self.palette,
            scale,
            self.motion.as_ref().map(|motion| motion.progress.clone()).unwrap_or_default(),
        );
        let outline = window.is_a11y_active().then(|| {
            div().id("diagram-outline").role(Role::List).aria_label(tr("Diagram outline"))
                .absolute().size(px(0.)).overflow_hidden()
                .children(self.graph.iter().enumerate().map(|(i, node)| {
                    div().id(("outline-node", i)).role(Role::ListItem)
                        .aria_label(node.name.clone())
                }))
                .children(self.links.iter().enumerate().map(|(i, edge)| {
                    let label = trf("{from} to {to}", &[
                        ("from", &self.graph[edge.source].name),
                        ("to", &self.graph[edge.destination].name),
                    ]);
                    let label = edge.label.as_ref().map_or_else(
                        || label.clone(),
                        |name| format!("{label}{}", trf(" via {label}", &[("label", name)])),
                    );
                    div().id(("outline-edge", i)).role(Role::ListItem).aria_label(label)
                }))
        });
        let context = BlockContext {
            session_id: &self.session_id,
            desktop: self.desktop,
            palette: self.palette,
            text_scale: self.text_scale,
            find: None,
        };
        div()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |bounds, window, cx| {
                let Some(host) = bounds.first() else { return };
                let next = (f32::from(host.size.width) - 2.).floor().clamp(1., 880.);
                if next != *measured.read(cx) {
                    let measured = measured.clone();
                    window.on_next_frame(move |window, cx| {
                        update_measurement(&measured, next, window, cx);
                    });
                }
            })
            .child(div().w_full().min_w_0().child(card(
                &self.data,
                &VisualContext { block: &context, stage: self.stage, motion: self.motion },
                tr("Diagram"),
                f32::from(layout.size.width).max(220.) + 2.,
                div().relative().child(body).children(outline),
            )))
    }
}

type Position = Point<Pixels>;
type Rect = Bounds<Pixels>;

struct Layout {
    nodes: Vec<Rect>,
    node_delays: Vec<f32>,
    routes: Vec<Route>,
    edge_delays: Vec<f32>,
    labels: Vec<Option<LabelPosition>>,
    offset: Position,
    size: Size<Pixels>,
}

fn layout(
    sizes: &[(f32, f32)],
    links: &[Edge],
    label_widths: &[Option<Pixels>],
    room: f32,
    scale: f32,
    down: bool,
) -> Layout {
    let mut pairs = HashMap::<_, Vec<_>>::new();
    for (i, edge) in links.iter().enumerate() {
        pairs
            .entry((edge.source, edge.destination))
            .or_default()
            .push(i);
    }
    let mut lanes = vec![(0, 1); links.len()];
    for indices in pairs.values_mut() {
        indices.sort_by_key(|&i| std::cmp::Reverse(label_widths[i]));
        for (lane, &i) in indices.iter().enumerate() {
            lanes[i] = (lane, indices.len());
        }
    }
    let mut outgoing = vec![Vec::new(); sizes.len()];
    for edge in links {
        outgoing[edge.source].push(edge.destination);
    }
    let mut order = Vec::with_capacity(sizes.len());
    let mut active = vec![false; sizes.len()];
    let mut seen = vec![false; sizes.len()];
    let mut backward = Vec::new();
    for i in 0..sizes.len() {
        visit(
            i,
            &outgoing,
            &mut active,
            &mut seen,
            &mut order,
            &mut backward,
        );
    }
    let mut depth = vec![0; sizes.len()];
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
                .zip(label_widths)
                .filter(|(edge, _)| forward(edge) && depth[edge.source] == l)
                .filter_map(|(_, width)| width.map(f32::from))
                .fold(0., f32::max)
                + 20.)
                .clamp(44., 132.)
        })
        .collect::<Vec<_>>();
    let wide = 28. + column_widths.iter().sum::<f32>() + gaps.iter().sum::<f32>();
    let vertical = down || wide > room;
    let mut positions = vec![point(px(0.), px(0.)); sizes.len()];
    if vertical {
        let mut y = 10.;
        let mut widest: f32 = 0.;
        for (layer, group) in groups.iter().enumerate() {
            let mut rows = vec![(Vec::new(), 0_f32)];
            for &node in group {
                let current = rows.last_mut().expect("layout has a row");
                if current.1 + 14. + sizes[node].0 > room - 28. && !current.0.is_empty() {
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
                let labelled_lanes = links
                    .iter()
                    .zip(&lanes)
                    .zip(label_widths)
                    .filter(|((edge, _), width)| {
                        forward(edge) && depth[edge.source] == layer && width.is_some()
                    })
                    .map(|((_, &(_, count)), _)| count)
                    .max()
                    .unwrap_or(0);
                y += match labelled_lanes {
                    0 => 24.,
                    1 => 36.,
                    count => 20. + (18. * scale + 12.) * count as f32,
                };
            }
        }
        for at in &mut positions {
            at.x -= px((room - widest) / 2. - 14.);
        }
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
    }
    let nodes = positions
        .into_iter()
        .zip(sizes)
        .map(|(origin, &(w, h))| Rect {
            origin,
            size: size(px(w), px(h)),
        })
        .collect::<Vec<_>>();

    let mut ports = vec![[(0, 1); 2]; links.len()];
    for node in 0..nodes.len() {
        for direction in 0..4 {
            let out = direction % 2 == 0;
            let fwd = direction < 2;
            let mut edges = links
                .iter()
                .enumerate()
                .filter(|(_, edge)| {
                    forward(edge) == fwd
                        && if out {
                            edge.source == node
                        } else {
                            edge.destination == node
                        }
                })
                .collect::<Vec<_>>();
            edges.sort_by_key(|&(i, edge)| {
                let peer = if out { edge.destination } else { edge.source };
                let center = nodes[peer].center();
                (
                    if vertical == fwd { center.x } else { center.y },
                    peer,
                    lanes[i].0,
                )
            });
            for (i, &(edge, _)) in edges.iter().enumerate() {
                ports[edge][usize::from(!out)] = (i, edges.len());
            }
        }
    }
    let routes = links
        .iter()
        .zip(ports)
        .zip(lanes)
        .map(|((edge, ports), (lane, count))| {
            let along_x = vertical != forward(edge);
            let axis = |at: Position| if along_x { at } else { point(at.y, at.x) };
            let port = |node: usize, (i, count): (usize, usize), end: bool| {
                let bounds = nodes[node];
                let center = axis(bounds.center());
                let half = axis(point(bounds.size.width, bounds.size.height)) / 2.;
                let steps = count.saturating_sub(1);
                let space = f32::from(half.y * 2. - px(16.)).max(0.);
                let spread = if steps == 0 {
                    0.
                } else {
                    let spacing: f32 = if end { 18. } else { 9. };
                    (i as f32 - steps as f32 / 2.) * spacing.min(space / steps as f32)
                };
                let x = if !end || !forward(edge) {
                    center.x + half.x + px(if end { 1. } else { 0. })
                } else {
                    center.x - half.x - px(1.)
                };
                point(x, center.y + px(spread))
            };
            let start = port(edge.source, ports[0], false);
            let end = port(edge.destination, ports[1], true);
            let after_start = start + point(px(6.), px(0.));
            let before_end = end + point(px(if forward(edge) { -6. } else { 6. }), px(0.));
            let obstacles = nodes
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != edge.source && *i != edge.destination)
                .map(|(_, rect)| rect.dilate(px(3.)))
                .collect::<Vec<_>>();
            let bend = ((end.x - start.x) / 2.).max(px(14.));
            let loop_x = nodes
                .iter()
                .map(|node| axis(node.bottom_right()).x)
                .max()
                .unwrap_or(end.x)
                + px(26. + ports[0].0.max(ports[1].0) as f32 * 9.);
            let control = if forward(edge) {
                [point(start.x + bend, start.y), point(end.x - bend, end.y)]
            } else {
                [point(loop_x, start.y), point(loop_x, end.y)]
            };
            let cubic = [start, control[0], control[1], end].map(axis);
            let samples = (0..=32)
                .map(|i| {
                    let t = i as f32 / 32.;
                    let u = 1. - t;
                    cubic[0] * (u * u * u)
                        + cubic[1] * (3. * u * u * t)
                        + cubic[2] * (3. * u * t * t)
                        + cubic[3] * (t * t * t)
                })
                .collect::<Vec<_>>();
            if clear(&samples, &obstacles) && count == 1 {
                return Route {
                    cubic: Some(cubic),
                    points: samples,
                };
            }

            let order = if start.y > end.y {
                lane
            } else {
                count - lane - 1
            };
            let fraction = (order + 1) as f32 / (count + 1) as f32;
            let middle = after_start.x + (before_end.x - after_start.x) * fraction;
            let axis_rects = nodes
                .iter()
                .map(|node| Rect::from_corners(axis(node.origin), axis(node.bottom_right())))
                .collect::<Vec<_>>();
            let cross_lanes = axis_rects
                .iter()
                .filter(|rect| {
                    !clear(
                        &samples,
                        &[
                            Rect::from_corners(axis(rect.origin), axis(rect.bottom_right()))
                                .dilate(px(3.)),
                        ],
                    )
                })
                .flat_map(|rect| {
                    let spacing = px(36. + 9. * lane as f32);
                    [rect.top() - spacing, rect.bottom() + spacing]
                });
            let primary_lanes = std::iter::once(if forward(edge) { middle } else { loop_x }).chain(
                axis_rects
                    .iter()
                    .flat_map(|rect| [rect.left() - px(8.), rect.right() + px(8.)]),
            );
            let cross_routes = cross_lanes.map(|y| {
                [
                    start,
                    after_start,
                    point(after_start.x, y),
                    point(before_end.x, y),
                    before_end,
                    end,
                ]
            });
            let primary_routes = primary_lanes.map(|x| {
                [
                    start,
                    after_start,
                    point(x, start.y),
                    point(x, end.y),
                    before_end,
                    end,
                ]
            });
            // Include endpoint boxes when checking detours so they cannot double back through a node.
            let mut boxes = obstacles;
            boxes.extend([nodes[edge.source], nodes[edge.destination]]);
            let mut candidates = primary_routes
                .chain(cross_routes)
                .map(|route| route.map(axis));
            let preferred = candidates
                .next()
                .filter(|route| clear(&route[1..5], &boxes));
            let points = preferred.or_else(|| {
                candidates
                    .filter(|route| clear(&route[1..5], &boxes))
                    .min_by_key(|route| {
                        route
                            .windows(2)
                            .map(|p| distance(p[0], p[1]))
                            .sum::<Pixels>()
                    })
            });
            if let Some(points) = points {
                let mut points = points.to_vec();
                points.dedup();
                Route {
                    cubic: None,
                    points,
                }
            } else {
                Route {
                    cubic: Some(cubic),
                    points: samples,
                }
            }
        })
        .collect::<Vec<_>>();

    let mut labels = vec![None; links.len()];
    let height = px((18. * scale).max(18.));
    let tips = routes.iter().map(Route::tip).collect::<Vec<_>>();
    let mut extents = nodes
        .iter()
        .copied()
        .reduce(|a, b| a.union(&b))
        .unwrap_or_default();
    for (route, tip) in routes.iter().zip(&tips) {
        for at in route.points.iter().chain(tip) {
            extents = extents.union(&Rect {
                origin: *at,
                size: size(px(0.), px(0.)),
            });
        }
    }
    let mut fallback_top = extents.top() - px(12.);
    let mut labelled = label_widths
        .iter()
        .enumerate()
        .filter_map(|(i, width)| width.map(|width| (i, width)))
        .collect::<Vec<_>>();
    labelled.sort_by_key(|&(_, width)| std::cmp::Reverse(width));
    for (i, width) in labelled {
        let route = &routes[i];
        let half = point(width / 2., height / 2.);
        let fits = |rect: Rect| {
            let padded = rect.dilate(px(2.));
            !nodes.iter().any(|node| padded.intersects(node))
                && !labels
                    .iter()
                    .flatten()
                    .any(|label: &LabelPosition| padded.intersects(&label.rect))
                && routes
                    .iter()
                    .enumerate()
                    .all(|(j, other)| j == i || clear(&other.points, &[padded]))
                && tips.iter().all(|tip| clear(tip, &[padded]))
        };
        let rect_at = |at: Position| Rect {
            origin: at - half,
            size: size(width, height),
        };
        let mut anchored = None;
        for step in 0..31 {
            let from_center = (step + 1) / 2;
            let sign = if step % 2 == 0 { 1. } else { -1. };
            let at = route.at(0.5 + sign * from_center as f32 / 32.);
            let offsets = [
                point(px(0.), px(0.)),
                point(half.x - px(2.), px(0.)),
                point(-half.x + px(2.), px(0.)),
                point(px(0.), -half.y + px(2.)),
                point(px(0.), half.y - px(2.)),
            ];
            let diagonal = offsets[1..3]
                .iter()
                .flat_map(|x| offsets[3..].iter().map(move |y| (*x + *y) * 0.85));
            if let Some(rect) = offsets
                .iter()
                .copied()
                .chain(diagonal)
                .map(|offset| rect_at(at + offset))
                .find(|&rect| fits(rect))
            {
                anchored = Some(LabelPosition { rect, leader: None });
                break;
            }
        }
        let label = anchored.unwrap_or_else(|| {
            let at = route.at(0.5);
            let center = point(at.x, fallback_top - half.y);
            fallback_top -= height + px(6.);
            LabelPosition {
                rect: rect_at(center),
                leader: Some([at, center + point(px(0.), half.y)]),
            }
        });
        extents = extents.union(&label.rect);
        labels[i] = Some(label);
    }
    let offset = point(px(14.), px(10.)) - extents.origin;
    let size = extents.size + size(px(28.), px(20.));
    let stagger = (280. / layers.saturating_sub(1).max(1) as f32).min(70.);
    let mut node_delays = vec![0.; nodes.len()];
    for (depth, group) in groups.iter().enumerate() {
        for (order, &node) in group.iter().enumerate() {
            node_delays[node] = depth as f32 * stagger + order.min(4) as f32 * 24.;
        }
    }
    let mut counts = vec![0; nodes.len()];
    let edge_delays = links.iter().map(|edge| {
        if forward(edge) {
            let order = counts[edge.source];
            counts[edge.source] += 1;
            node_delays[edge.source] + 200. + order as f32 * 30.
        } else {
            node_delays[edge.source].max(node_delays[edge.destination]) + 180.
        }
    }).collect();
    Layout {
        nodes,
        node_delays,
        routes,
        edge_delays,
        labels,
        offset,
        size,
    }
}

#[derive(Clone, Copy)]
struct LabelPosition {
    rect: Rect,
    leader: Option<[Position; 2]>,
}

struct Route {
    cubic: Option<[Position; 4]>,
    points: Vec<Position>,
}

impl Route {
    fn at(&self, fraction: f32) -> Position {
        let total = self
            .points
            .windows(2)
            .map(|p| distance(p[0], p[1]))
            .sum::<Pixels>();
        let mut remaining = total * fraction;
        for pair in self.points.windows(2) {
            let length = distance(pair[0], pair[1]);
            if length > px(0.) && remaining <= length {
                return pair[0] + (pair[1] - pair[0]) * (remaining / length);
            }
            remaining -= length;
        }
        *self.points.last().expect("route has an endpoint")
    }

    fn tip(&self) -> [Position; 3] {
        let [before, end] = if let Some([_, _, before, end]) = self.cubic {
            [before, end]
        } else {
            self.points[self.points.len() - 2..]
                .try_into()
                .expect("route has two endpoints")
        };
        let delta = end - before;
        let length = distance(before, end).max(px(1.));
        let unit = delta / f32::from(length);
        let across = point(-unit.y, unit.x);
        [
            end - unit * 6. + across * 4.,
            end,
            end - unit * 6. - across * 4.,
        ]
    }
}

fn distance(a: Position, b: Position) -> Pixels {
    let delta = b - a;
    px(f32::from(delta.x).hypot(f32::from(delta.y)))
}

fn clear(points: &[Position], rects: &[Rect]) -> bool {
    points.windows(2).all(|segment| {
        !rects.iter().any(|rect| {
            let [a, b] = [segment[0], segment[1]];
            let delta = b - a;
            let mut start: f32 = 0.;
            let mut end: f32 = 1.;
            for (at, change, min, max) in [
                (a.x, delta.x, rect.left(), rect.right()),
                (a.y, delta.y, rect.top(), rect.bottom()),
            ] {
                if change == px(0.) {
                    if at < min || at > max {
                        return false;
                    }
                } else {
                    let near = (min - at) / change;
                    let far = (max - at) / change;
                    start = start.max(near.min(far));
                    end = end.min(near.max(far));
                }
            }
            start <= end
        })
    })
}

fn drawing(graph: &[Node], links: &[Edge], layout: Rc<Layout>, p: Palette, scale: f32, motion: MotionProgress) -> Div {
    let mut summary = graph
        .iter()
        .map(|node| node.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut labels = Vec::new();
    for (i, (edge, placement)) in links.iter().zip(&layout.labels).enumerate() {
        summary.push_str(&trf(
            "; {from} to {to}",
            &[("from", &graph[edge.source].name), ("to", &graph[edge.destination].name)],
        ));
        if let (Some(label), Some(placement)) = (&edge.label, placement) {
            summary.push_str(&trf(" via {label}", &[("label", label)]));
            let rect = placement.rect;
            let at = rect.origin + layout.offset;
            labels.push(MotionFade {
                body: div()
                    .id(("edge-label", i))
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .px(px(5.))
                    .rounded(rect.size.height / 2.)
                    .border_1()
                    .border_color(p.line)
                    .bg(p.surface)
                    .font_family(crate::theme::UI_FONT)
                    .text_size(px(12. * scale))
                    .text_center()
                    .line_height(rect.size.height - px(2.))
                    .text_color(if edge.accented {
                        p.accent_text
                    } else {
                        p.muted
                    })
                    .truncate()
                    .child(label.clone()),
                motion: motion.clone(),
                cue: Cue::new(layout.edge_delays[i] + DIAGRAM_EDGE * 0.45, DIAGRAM_LABEL),
            });
        }
    }

    let paint_layout = layout.clone();
    let edge_motion = motion.clone();
    let tints = links.iter().map(|e| e.accented).collect::<Vec<_>>();
    let paint = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let offset = bounds.origin + paint_layout.offset;
            for (i, route) in paint_layout.routes.iter().enumerate() {
                let accented = tints[i];
                let tint = if accented {
                    p.accent
                } else {
                    color(p, "--dot", p.muted)
                };
                let weight = px(if accented { 1.75 } else { 1.25 });
                let start = paint_layout.edge_delays[i];
                let progress = edge_motion.at(Cue::new(start, DIAGRAM_EDGE).draw());
                let mut path = PathBuilder::stroke(weight);
                if let Some([start, c1, c2, end]) = route.cubic.filter(|_| progress >= 1.) {
                    path.move_to(start + offset);
                    path.cubic_bezier_to(end + offset, c1 + offset, c2 + offset);
                } else {
                    path.move_to(route.points[0] + offset);
                    let total = route.points.windows(2).map(|pair| distance(pair[0], pair[1])).sum::<Pixels>();
                    let mut remaining = total * progress;
                    for pair in route.points.windows(2) {
                        let length = distance(pair[0], pair[1]);
                        if remaining < length {
                            path.line_to(pair[0] + (pair[1] - pair[0]) * (remaining / length) + offset);
                            break;
                        }
                        path.line_to(pair[1] + offset);
                        remaining -= length;
                    }
                }
                if progress > 0. && let Ok(path) = path.build() {
                    window.paint_path(path, tint);
                }
                let [a, tip, b] = route.tip();
                let arrow = edge_motion.at(Cue::new(start + DIAGRAM_EDGE - 90., DIAGRAM_ARROW));
                if arrow > 0. {
                    let mut path = PathBuilder::stroke(weight);
                    path.move_to(a + offset);
                    path.line_to(tip + offset);
                    path.line_to(b + offset);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, tint.opacity(arrow));
                    }
                }
                if let Some([from, to]) = paint_layout.labels[i].and_then(|label| label.leader) {
                    let mut path = PathBuilder::stroke(weight);
                    path.move_to(from + offset);
                    path.line_to(to + offset);
                    if let Ok(path) = path.build() {
                        let opacity = edge_motion.at(Cue::new(start + DIAGRAM_EDGE * 0.45, DIAGRAM_LABEL));
                        window.paint_path(path, tint.opacity(opacity));
                    }
                }
            }
        },
    )
    .size_full();

    let diagram = div()
        .id("diagram")
        .role(Role::Image)
        .aria_label(summary)
        .w(layout.size.width)
        .h(layout.size.height)
        .flex_none()
        .relative()
        .child(paint)
        .children(labels)
        .children(graph.iter().zip(&layout.nodes).enumerate().map(|(i, (node, rect))| {
            let at = rect.origin + layout.offset;
            let body = div()
                .absolute()
                .left(at.x)
                .top(at.y)
                .w(rect.size.width)
                .h(rect.size.height)
                .px(px(9.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .rounded(px(8.))
                .border_1()
                .border_color(if node.accented { p.accent } else { p.line2 })
                .bg(if node.accented { p.soft } else { p.surface })
                .font_family(crate::theme::UI_FONT)
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13. * scale))
                        .line_height(px(16. * scale))
                        .text_center()
                        .child(node.name.clone()),
                )
                .children(node.subtitle.as_ref().map(|sub| {
                    muted(p, sub.clone())
                        .w_full()
                        .text_size(px(12. * scale))
                        .line_height(px(15. * scale))
                        .text_center()
                }));
            MotionFade { body, motion: motion.clone(), cue: Cue::new(layout.node_delays[i], DIAGRAM_NODE) }
        }));
    div().child(
        div()
            .id("diagram-scroll")
            .w_full()
            .overflow_x_scroll()
            .py(px(6.))
            .child(
                div()
                    .w_full()
                    .min_w(layout.size.width)
                    .flex()
                    .justify_center()
                    .child(diagram),
            ),
    )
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
