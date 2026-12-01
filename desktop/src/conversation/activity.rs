use super::{
    DraftText, Row, action, disclosure,
    images::{attach_thumbnail, open_viewer},
    markdown::{browser_url, image_source, local_image_path, markdown_view, thumbnail_size},
    rows::{Activity, Tool},
};
use crate::{
    blocks::{BlockContext, local_request},
    protocol::{
        ClientMessage, DiffDetail, DiffDetailKind, DiffLineValueField1, ServerEvent, ServerMessage,
        ToolDetail,
    },
    shell::Desktop,
    theme::{CODE_FONT, Palette, TextScale, TypeRole},
};
use gpui::{
    AnyElement, App, ElementId, Entity, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, StyledText, WeakEntity, Window, div, img,
    prelude::FluentBuilder, px,
};

use std::time::{Duration, Instant};

const GROUP_MOTION: Duration = Duration::from_millis(240);

impl Desktop {
    pub(crate) fn open_latest_file_diff(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        let Some(session) = self.store.selected() else {
            return false;
        };
        let cwd = std::path::Path::new(&session.cwd);
        let wanted = cwd.join(path);
        let detail = self
            .store
            .active
            .transcript
            .rows
            .iter()
            .rev()
            .flat_map(|row| row.activities.iter().rev())
            .filter_map(|activity| match activity {
                Activity::Tool(tool) if !tool.replaced => tool.detail.as_ref(),
                _ => None,
            })
            .find_map(|detail| match detail {
                ToolDetail::Diff { path, .. } if cwd.join(path) == wanted => {
                    Self::panel_diff_detail(detail)
                }
                _ => None,
            });
        if let Some(detail) = detail {
            self.open_tool_diff(&detail, window, cx);
            true
        } else {
            false
        }
    }

    pub(super) fn render_activity(
        &self,
        row: &Row,
        index: usize,
        column_width: gpui::Pixels,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let transcript = &self.store.active.transcript;
        let tools = row
            .activities
            .iter()
            .filter_map(|item| match item {
                Activity::Tool(tool) if transcript.shows_tool(tool) => Some(tool.as_ref()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let roots = tools
            .iter()
            .copied()
            .filter(|tool| {
                tool.parent
                    .as_ref()
                    .is_none_or(|parent| !tools.iter().any(|other| &other.id == parent))
            })
            .collect::<Vec<_>>();
        let palette = self.palette;
        let show_reasoning = self
            .store
            .settings
            .as_ref()
            .and_then(|settings| settings.show_reasoning)
            .unwrap_or(true);
        let open = row.open.contains("activity");
        let tail = (transcript.status == crate::protocol::Status::Working)
            .then(|| {
                roots
                    .iter()
                    .rev()
                    .copied()
                    .find(|tool| tool.result.is_none())
                    .or_else(|| {
                        (index + 1 == transcript.rows.len())
                            .then(|| roots.last().copied())
                            .flatten()
                    })
            })
            .flatten();
        let after_last_call = row.activities.iter().rposition(|item| {
            matches!(item, Activity::Tool(tool) if roots.iter().any(|root| root.id == tool.id))
        }).map_or(0, |position| position + 1);
        let (folded, trailing) = row.activities.split_at(after_last_call);
        let thought_time = show_reasoning
            .then(|| {
                folded
                    .iter()
                    .filter_map(|item| match item {
                        Activity::Thought {
                            text, since, end, ..
                        } if !text.trim().is_empty() => Some(
                            since
                                .zip(*end)
                                .map_or(0, |(since, end)| thought_seconds(since, end)),
                        ),
                        _ => None,
                    })
                    .reduce(|a, b| a + b)
            })
            .flatten();
        let summary_width = (column_width.min(px(1000.))
            - px(if tail.is_some() { 35. } else { 24. }))
        .max(px(0.));
        let summary = tool_summary(&roots, &tools, tail, thought_time, palette, summary_width);
        let accessible = summary.text.clone();
        let activity = div()
            .id("activity-group")
            .role(Role::Group)
            .aria_label(accessible.clone())
            .flex()
            .flex_col()
            .items_start()
            .gap(px(2.))
            .min_w_0()
            .max_w(px(1000.))
            .w_full()
            .text_size(self.text_scale.size(TypeRole::Meta))
            .text_color(palette.muted);
        if roots.is_empty() {
            if !show_reasoning {
                return div().into_any_element();
            }
            return activity
                .children(
                    row.activities
                        .iter()
                        .filter_map(|item| self.render_thought(item, row, index, entity)),
                )
                .into_any_element();
        }
        let expanding = row
            .activity_changed_at
            .filter(|at| at.elapsed() < GROUP_MOTION);
        activity
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        disclosure("activity", accessible.clone(), open, row, index, entity)
                            .flex_shrink(1.)
                            .min_w_0()
                            .max_w_full()
                            .tooltip(accessible)
                            .px_0()
                            .h(px(23.))
                            .gap(px(8.))
                            .text_color(if tail.is_some() {
                                palette.ink
                            } else {
                                palette.muted
                            })
                            .child(
                                div()
                                    .max_w(summary_width)
                                    .text_size(self.text_scale.size(TypeRole::Ui))
                                    .min_w_0()
                                    .truncate()
                                    .child(summary),
                            ),
                    )
                    .when(tail.is_some(), |el| {
                        el.child(
                            div()
                                .id("running-tool-group")
                                .role(Role::Status)
                                .aria_label("Running")
                                .flex_none()
                                .size(px(5.))
                                .rounded_full()
                                .bg(palette.accent),
                        )
                    }),
            )
            .when(open || expanding.is_some(), |activity| {
                activity.child(ActivityBody {
                    open,
                    changed: expanding,
                    index,
                    list: self.list.clone(),
                    content: div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .w_full()
                        .pt(px(6.))
                        .pl(px(20.))
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .line_height(self.text_scale.size(TypeRole::Meta) * 1.9)
                        .children(folded.iter().filter_map(|item| match item {
                            Activity::Tool(tool) if roots.iter().any(|root| root.id == tool.id) => {
                                Some(self.render_tool(tool, &tools, row, index, entity))
                            }
                            _ => self.render_thought(item, row, index, entity),
                        })),
                })
            })
            .when(!open, |activity| {
                activity.children(roots.iter().filter_map(|tool| {
                    tool.note
                        .as_ref()
                        .map(|note| {
                            div()
                                .ml(px(20.))
                                .pl(px(10.))
                                .py(px(2.))
                                .border_l_2()
                                .border_color(palette.red.opacity(0.18))
                                .text_size(self.text_scale.size(TypeRole::Ui))
                                .child(note.clone())
                        })
                }))
            })
            .children(
                roots
                    .iter()
                    .filter_map(|tool| self.render_tool_image(tool, entity)),
            )
            .children(
                trailing
                    .iter()
                    .filter_map(|item| self.render_thought(item, row, index, entity)),
            )
            .into_any_element()
    }

    fn render_tool_image(&self, tool: &Tool, entity: &Entity<Self>) -> Option<AnyElement> {
        let Some(ServerEvent::ToolResult { img: Some(src), .. }) = tool.result.as_deref() else {
            return None;
        };
        let id = (ElementId::from("tool-image"), tool.id.clone());
        let url = browser_url(src, self.web_url().as_deref());
        if let (Some(source), Some(path)) = (image_source(src), local_image_path(src)) {
            let label = tool.summary.clone();
            let desktop = entity.downgrade();
            return Some(
                div()
                    .id(id)
                    .relative()
                    .group("attachable-image")
                    .role(Role::Button)
                    .focusable()
                    .tab_stop(true)
                    .aria_label(format!("Open image: {label}"))
                    .cursor_pointer()
                    .max_w_full()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .child(
                        img(source)
                            .rounded(px(10.))
                            .max_h(px(320.))
                            .max_w_full()
                            .object_fit(ObjectFit::Contain)
                            .with_fallback({
                                let label = label.clone();
                                move || div().child(label.clone()).into_any_element()
                            })
                            .when_some(thumbnail_size(src, 320.), |image, (width, height)| {
                                image.w(px(width)).h(px(height))
                            }),
                    )
                    .child(attach_thumbnail(path.clone(), desktop.clone()))
                    .on_click(move |_, window, cx| {
                        open_viewer(path.clone(), label.clone(), desktop.clone(), window, cx)
                    })
                    .into_any_element(),
            );
        }
        url.map(|url| {
            action(id, "Open image")
                .label("Open image")
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        })
    }

    fn render_thought(
        &self,
        item: &Activity,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> Option<AnyElement> {
        let Activity::Thought {
            id,
            text,
            since,
            end,
        } = item
        else {
            return None;
        };
        if text.trim().is_empty()
            || self
                .store
                .settings
                .as_ref()
                .and_then(|settings| settings.show_reasoning)
                == Some(false)
        {
            return None;
        }
        let open = row.open.contains(id);
        let live = end.is_none()
            && self.store.active.transcript.group_is_live(index)
            && row
                .activities
                .iter()
                .rev()
                .take_while(|item| matches!(item, Activity::Thought { .. }))
                .any(|candidate| std::ptr::eq(candidate, item));
        let label = if live { "Thinking" } else { "Thought" };
        let time = since
            .zip(*end)
            .map(|(since, end)| format!("{}s", thought_seconds(since, end)));
        let faint = self
            .palette
            .appearance
            .color("--faint")
            .unwrap_or(self.palette.muted);
        let preview = text
            .trim_start()
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches('#')
            .trim_start()
            .chars()
            .take(320)
            .filter(|ch| !matches!(ch, '*' | '`'))
            .collect::<String>();
        let peek = (live && !open && self.window_visible && !self.lite_mode())
            .then(|| {
                text.chars()
                    .rev()
                    .filter(|ch| *ch != '`')
                    .take(1024)
                    .collect::<Vec<_>>()
            })
            .map(|tail| tail.into_iter().rev().collect::<String>().trim_end().to_owned());
        Some(
            div()
                .id((ElementId::from("thinking"), id.clone()))
                .role(Role::Group)
                .aria_label(label)
                .flex()
                .flex_col()
                .items_start()
                .max_w(px(1000.))
                .w_full()
                .child(
                    disclosure(id.clone(), label.into(), open, row, index, entity)
                        .max_w_full()
                        .px_0()
                        .h(px(36.))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(self.text_scale.size(TypeRole::Ui))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(if live {
                                            self.palette.ink
                                        } else {
                                            self.palette.muted
                                        })
                                        .child(label),
                                )
                                .children(time.map(|time| {
                                    div()
                                        .flex_none()
                                        .font_family(CODE_FONT)
                                        .text_size(self.text_scale.size(TypeRole::Caption))
                                        .text_color(faint)
                                        .child(time)
                                }))
                                .when(live, |el| {
                                    el.child(
                                        div()
                                            .flex_none()
                                            .size(px(5.))
                                            .rounded_full()
                                            .bg(self.palette.accent),
                                    )
                                    .children(
                                        since
                                            .filter(|_| {
                                                self.store
                                                    .settings
                                                    .as_ref()
                                                    .and_then(|s| s.perf.as_ref())
                                                    != Some(&crate::protocol::PerfProfile::Lite)
                                            })
                                            .map(|since| super::working::WorkingClock {
                                                since,
                                                stopwatch: false,
                                                tiles: None,
                                            }),
                                    )
                                })
                                .when(!open && !preview.is_empty(), |el| {
                                    el.child(
                                        div().min_w_0().truncate().text_color(faint).child(preview),
                                    )
                                }),
                        ),
                )
                // The web's `.think-peek`: the tail of the thought, bottom-aligned under a top fade.
                .children(peek.map(|text| {
                    let size = self.text_scale.size(TypeRole::Ui);
                    let bg = self.palette.bg;
                    div().w_full().pl(px(20.)).mt(px(4.)).child(div()
                        .relative()
                        .w_full()
                        .pl(px(12.))
                        .border_l_1()
                        .border_color(self.palette.line)
                        .max_h(size * 4.8)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .text_size(size)
                        .line_height(size * 1.6)
                        .text_color(faint)
                        .child(div().flex_none().w_full().child(text))
                        .child(
                            div().absolute().top_0().left_0().right_0().h(size * 1.4).bg(
                                gpui::linear_gradient(
                                    180.,
                                    gpui::linear_color_stop(bg, 0.),
                                    gpui::linear_color_stop(bg.opacity(0.), 1.),
                                ),
                            ),
                        ))
                }))
                .when(open, |element| {
                    element.child(
                        div()
                            .id("reasoning-body")
                            .role(Role::Group)
                            .aria_label("Reasoning summary")
                            .tab_stop(true)
                            .overflow_y_scroll()
                            .max_h(px(240.))
                            .border_l_1()
                            .border_color(self.palette.line)
                            .ml(px(20.))
                            .pl(px(12.))
                            .my(px(4.))
                            .child(if live {
                                let raw = text.chars().rev().take(8192).collect::<Vec<_>>();
                                let tail = raw.into_iter().rev().collect::<String>();
                                div()
                                    .child(if tail.len() < text.len() {
                                        format!("…{tail}")
                                    } else {
                                        tail
                                    })
                                    .into_any_element()
                            } else {
                                markdown_view(
                                    "reasoning",
                                    text.clone(),
                                    self.palette,
                                    self.text_scale.multiplier(),
                                )
                                .into_any_element()
                            }),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn render_tool(
        &self,
        tool: &Tool,
        tools: &[&Tool],
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let palette = self.palette;
        let children = tools
            .iter()
            .copied()
            .filter(|child| child.parent.as_ref() == Some(&tool.id))
            .collect::<Vec<_>>();
        let result = tool.result.as_deref();
        let (error, brief, status) = match result {
            Some(ServerEvent::ToolResult { error, brief, .. }) if error.is_some() => {
                (error.as_deref(), brief.as_deref(), "failed")
            }
            Some(_) if matches!(tool.verb.as_ref(), "run" | "background") => (None, None, "Done"),
            None if matches!(tool.verb.as_ref(), "run" | "background")
                && !self.store.active.transcript.group_is_live(index) =>
            {
                (None, None, "Stopped")
            }
            _ => (None, None, ""),
        };
        let diff = match tool.detail.as_ref() {
            Some(detail @ ToolDetail::Diff { .. }) => Some(detail),
            _ => None,
        };
        let output = brief.filter(|_| error.is_some() && matches!(tool.verb.as_ref(), "run" | "background"));
        let summary = tool.summary.clone();
        let key = tool.id.clone();
        let open = row.open.contains(&key);
        let label = format!("{} {summary} {status}", tool.name);
        let expandable = !children.is_empty();
        let failed = children
            .iter()
            .filter(|child| {
                matches!(
                    child.result.as_deref(),
                    Some(ServerEvent::ToolResult { error: Some(_), .. })
                )
            })
            .count();
        let header = div()
            .id("tool-summary")
            .flex()
            .font_family(CODE_FONT)
            .text_size(self.text_scale.size(TypeRole::Meta))
            .line_height(self.text_scale.size(TypeRole::Meta) * 1.9)
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .max_w_full()
            .when_some(tool.desc.clone(), |el, desc| {
                el.tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(desc.clone()).build(window, cx)
                })
            })
            .child(
                div()
                    .flex_none()
                    .font_family(CODE_FONT)
                    .text_color(palette.muted)
                    .child(tool.verb.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(CODE_FONT)
                    .text_color(if error.is_some() {
                        palette.red
                    } else {
                        palette.muted
                    })
                    .child(summary),
            )
            .children(diff.and_then(|detail| match detail {
                ToolDetail::Diff { add, rm, .. } => Some(self.change_counts(*add, *rm)),
                _ => None,
            }))
            .when(!children.is_empty(), |el| {
                el.child(div().flex_none().font_family(crate::theme::UI_FONT)
                    .text_size(self.text_scale.size(TypeRole::Caption))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(palette.muted)
                    .child(format!(
                    "{} {}{}",
                    children.len(),
                    if children.len() == 1 { "call" } else { "calls" },
                    if failed > 0 {
                        format!(" · {failed} failed")
                    } else {
                        String::new()
                    }
                )))
            })
            .when(status == "Done", |el| {
                el.child(
                    gpui_component::Icon::new(gpui_kit_assets::IconName::Check)
                        .size(px(12.))
                        .flex_none()
                        .text_color(palette.muted),
                )
            })
            .when(!status.is_empty() && status != "Done", |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_size(self.text_scale.size(TypeRole::Caption))
                        .text_color(if error.is_some() {
                            palette.red
                        } else {
                            palette.muted
                        })
                        .child(status),
                )
            });
        div()
            .id((ElementId::from("tool"), tool.id.clone()))
            .role(Role::Group)
            .aria_label(label.clone())
            .flex()
            .flex_col()
            .items_start()
            .w_full()
            .child(if diff.is_some() {
                let inline = if open {
                    "Hide inline diff"
                } else {
                    "Show inline diff"
                };
                super::trailing_disclosure(key, label.into(), open, row, index, entity, header)
                    .px_0()
                    .h(self.text_scale.size(TypeRole::Meta) * 1.9)
                    .tooltip(inline)
                    .into_any_element()
            } else if expandable {
                super::trailing_disclosure(key, label.into(), open, row, index, entity, header)
                    .px_0()
                    .h(self.text_scale.size(TypeRole::Meta) * 1.9)
                    .tooltip(if open {
                        "Hide the calls"
                    } else {
                        "Show the calls the program made"
                    })
                    .into_any_element()
            } else {
                if matches!(tool.verb.as_ref(), "read" | "edit")
                    && (tool.summary.contains('/') || tool.summary.contains('.'))
                {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .font_family(CODE_FONT)
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .line_height(self.text_scale.size(TypeRole::Meta) * 1.9)
                        .child(tool.verb.clone())
                        .child(
                            self.file_button("tool-file", &tool.summary, entity)
                                .text_size(self.text_scale.size(TypeRole::Meta)),
                        )
                        .into_any_element()
                } else {
                    header.into_any_element()
                }
            })
            .children(brief.or(error).filter(|_| output.is_none()).map(|message| {
                div()
                    .id("tool-error")
                    .when_some(error.filter(|_| brief.is_some()), |el, full| {
                        el.tooltip({
                            let full = full.to_owned();
                            move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(full.clone())
                                    .build(window, cx)
                            }
                        })
                    })
                    .line_clamp(2)
                    .font_family(CODE_FONT)
                    .text_color(palette.red)
                    .line_height(px(18.))
                    .child(self.conversation_find.marked_text(
                        &tool.id,
                        message.to_owned().into(),
                        palette,
                    ))
            }))
            .when_some(output, |el, brief| {
                    el.child(FailedOutput {
                        id: tool.id.clone(),
                        command: tool.summary.clone(),
                        session: self.store.current.clone().unwrap_or_default(),
                        desktop: entity.downgrade(),
                        palette,
                        text_scale: self.text_scale,
                        brief: self.conversation_find.marked_text(&tool.id, brief.to_owned().into(), palette),
                        error: error.unwrap_or_default().to_owned(),
                    })
            })
            .children(tool.note.clone().map(|note| {
                div()
                    .pl(px(10.))
                    .py(px(2.))
                    .border_l_2()
                    .border_color(palette.red.opacity(0.18))
                    .font_family(crate::theme::UI_FONT)
                    .text_size(self.text_scale.size(TypeRole::Ui))
                    .text_color(palette.muted)
                    .child(self.conversation_find.marked_text(&tool.id, note, palette))
            }))
            .when(open, |element| {
                element
                    .children(diff.and_then(Self::panel_diff_detail).map(|detail| {
                        self.render_diff(&detail, &tool.id, result.map(|_| error.is_none()), entity)
                    }))
                    .when(!children.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .pl(px(14.))
                                .border_l_1()
                                .border_color(palette.line)
                                .w_full()
                                .children(children.into_iter().map(|child| {
                                    self.render_tool(child, tools, row, index, entity)
                                })),
                        )
                    })
            })
            .into_any_element()
    }

    fn panel_diff_detail(detail: &ToolDetail) -> Option<DiffDetail> {
        let ToolDetail::Diff {
            path,
            add,
            rm,
            lines,
            more,
            created,
        } = detail
        else {
            return None;
        };
        Some(DiffDetail {
            kind: DiffDetailKind::Diff,
            path: path.clone(),
            add: *add,
            rm: *rm,
            lines: lines.clone(),
            more: *more,
            created: *created,
        })
    }

    pub(crate) fn render_diff(
        &self,
        detail: &DiffDetail,
        id: &str,
        applied: Option<bool>,
        entity: &Entity<Self>,
    ) -> AnyElement {
        self.render_diff_frame(detail, id, applied, false, entity)
    }

    // `fit` sizes the frame to its content, as the web's `.askd` column does for a Write permission.
    pub(crate) fn render_diff_frame(
        &self,
        detail: &DiffDetail,
        id: &str,
        applied: Option<bool>,
        fit: bool,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let DiffDetail {
            path,
            add,
            rm,
            lines,
            more,
            created,
            ..
        } = detail;
        let detail = detail.clone();
        let mut text = format!(
            "Diff of {path} (+{add} −{rm}):\n\n```diff\n--- {}\n+++ {path}\n",
            if *created { "/dev/null" } else { path }
        );
        use std::fmt::Write as _;
        for (kind, line) in lines {
            let prefix = match kind {
                DiffLineValueField1::Add => '+',
                DiffLineValueField1::Remove => '-',
                _ => ' ',
            };
            let _ = writeln!(text, "{prefix}{line}");
        }
        text.push_str("```");
        if *more > 0. {
            let _ = write!(text, "\n… {more} more lines");
        }
        let text: SharedString = text.into();
        let p = self.palette;
        let desktop = entity.downgrade();
        let path_button = self.file_button("diff-file", path, entity);
        div()
            .id("diff")
            .group("diff-frame")
            .role(Role::Group)
            .aria_label(format!("Diff of {path}"))
            .flex()
            .flex_col()
            .when(fit, |el| el.max_w_full())
            .when(!fit, |el| el.w_full().my(px(6.)))
            .rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if fit { 12. } else { 10. }))
                    .px(px(12.))
                    .py(px(if fit { 7. } else { 6. }))
                    .border_b_1()
                    .border_color(p.line)
                    .when(fit, |el| {
                        el.bg(p.appearance.color("--surface2").unwrap_or(p.surface))
                    })
                    .when(fit, |el| el.text_size(self.text_scale.size(TypeRole::Meta)))
                    .child(if fit {
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(CODE_FONT)
                            .text_color(p.ink)
                            .child(path.clone())
                            .into_any_element()
                    } else {
                        path_button.into_any_element()
                    })
                    .child(self.change_counts(*add, *rm))
                    .children(applied.map(|ok| {
                        div()
                            .text_color(if ok { self.green() } else { p.red })
                            .child(if ok { "applied" } else { "failed" })
                    }))
                    .child(div().id("diff-actions").flex().items_center().gap(px(10.)).when(fit, |el| {
                        el.ml_auto().opacity(0.).group_hover("diff-frame", |style| style.opacity(1.))
                    }).child(DraftText {
                        session: self.store.current.clone().unwrap_or_default(),
                        desktop: entity.downgrade(),
                        text: text.clone(),
                        prefix: "",
                        tooltip: "Attach the diff to your message",
                        icon_only: false,
                    })
                    .child(
                        action("read-diff", "Open diff viewer")
                            .icon(gpui_kit_assets::IconName::Maximize)
                            .tooltip("Open diff viewer")
                            .on_click(move |_, window, cx| {
                                let _ = desktop.update(cx, |app, cx| {
                                    app.open_tool_diff(&detail, window, cx);
                                });
                            }),
                    )),
            )
            .child(
                div()
                    .id("diff-body")
                    .overflow_scroll()
                    .max_h(px(360.))
                    .font_family(CODE_FONT)
                    .text_size(self.text_scale.size(TypeRole::Meta))
                    .when(fit, |el| {
                        el.py(px(4.)).line_height(self.text_scale.size(TypeRole::Meta) * 1.8)
                    })
                    .children(lines.iter().map(|(kind, line)| {
                        let (prefix, color, tint) = match kind {
                            DiffLineValueField1::Add => ("+ ", self.green(), "--greenT"),
                            DiffLineValueField1::Remove => (if fit { "- " } else { "− " }, p.red, "--redT"),
                            _ => ("  ", p.muted, ""),
                        };
                        div()
                            .pl(px(12.))
                            .pr(px(if fit { 18. } else { 12. }))
                            .whitespace_nowrap()
                            .text_color(color)
                            .when_some(fit.then(|| p.appearance.color(tint)).flatten(), |el, bg| {
                                el.bg(bg)
                            })
                            .child(self.conversation_find.marked_text(
                                id,
                                format!("{prefix}{line}").into(),
                                p,
                            ))
                    }))
                    .when(*more > 0., |el| {
                        el.child(div().px(px(12.)).child(format!("… {more} more lines")))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_changes(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let last = index + 1 == self.store.active.transcript.rows.len();
        let panel = self
            .store
            .current
            .as_ref()
            .and_then(|session| self.store.panels.get(session));
        div()
            .id("turn-changes")
            .role(Role::Group)
            .aria_label("Turn changes")
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .p(px(2.))
            .text_size(self.text_scale.size(TypeRole::Ui))
            .children(
                row.changes
                    .iter()
                    .filter(|change| !change.files.is_empty() || change.more > 0.)
                    .map(|change| {
                        let count = change.files.len() as f64 + change.more;
                        let files = if count == 1. { "file" } else { "files" };
                        let id = change.id.clone();
                        let desktop = entity.downgrade();
                        let label = format!(
                            "Open changes for {}: {count} {files}, +{}, −{}",
                            change.name, change.add, change.rm
                        );
                        let live = last
                            && panel.is_some_and(|panel| {
                                panel.agents.iter().any(|agent| {
                                    agent.id == change.owner
                                        && matches!(
                                            agent.state,
                                            crate::protocol::AgentState::Running
                                                | crate::protocol::AgentState::Waiting
                                        )
                                })
                            });
                        let tooltip = match change.kind {
                            Some(crate::protocol::ServerEventChangesKind::Revert) => {
                                "Open the reverts; each one can be put back from there"
                            }
                            Some(crate::protocol::ServerEventChangesKind::Shell) => {
                                "Files changed by commands or other programs, not by a file tool"
                            }
                            _ => "Open the full diff",
                        };
                        action((ElementId::from("change-card"), id.clone()), "Open changes")
                            .accessibility_label(if live {
                                format!("{label}. Still working")
                            } else {
                                label
                            })
                            .tooltip(tooltip)
                            .h(px(36.))
                            .pl(px(10.))
                            .pr(px(12.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.surface)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(self.text_scale.size(TypeRole::Ui))
                                    .child(
                                        div()
                                            .text_color(if change.name == "Main" { p.accent } else { p.muted })
                                            .child(crate::theme::ConversationIcon(gpui_kit_assets::IconName::FileDiff, px(16.))),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(change.name.clone()),
                                    )
                                    .child(
                                        div().text_color(p.muted).child(format!("{count} {files}")),
                                    )
                                    .child(self.change_counts(change.add, change.rm))
                                    .when(live, |el| {
                                        el.child(div().size(px(6.)).rounded_full().bg(self.green()))
                                    }),
                            )
                            .on_click(move |_, window, cx| {
                                let _ = desktop.update(cx, |app, cx| {
                                    app.open_changes_diff(&id, None, window, cx);
                                });
                            })
                    }),
            )
            .into_any_element()
    }

    fn file_button(
        &self,
        id: &'static str,
        path: &str,
        entity: &Entity<Self>,
    ) -> gpui_component::button::Button {
        let desktop = entity.downgrade();
        let label = path.to_owned();
        let (path, line) = super::file_location(path);
        action(id, "Open file")
            .accessibility_label(format!("Open {label}"))
            .tooltip(format!("Open {label}"))
            .child(div().min_w_0().truncate().child(label))
            .on_click(move |_, window, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    app.open_file_view(&path, line, window, cx);
                });
            })
    }

    fn change_counts(&self, add: f64, rm: f64) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .gap(px(7.))
            .font_family(CODE_FONT)
            .text_size(self.text_scale.size(TypeRole::Meta))
            .child(div().text_color(self.green()).child(format!("+{add}")))
            .child(div().text_color(self.palette.red).child(format!("−{rm}")))
    }

    fn green(&self) -> gpui::Hsla {
        self.palette
            .appearance
            .color("--green")
            .unwrap_or(self.palette.ink)
    }
}

enum Output {
    Loading,
    Ready(String, bool),
    Missing,
    Failed,
}

#[derive(IntoElement)]
struct FailedOutput {
    id: SharedString,
    command: SharedString,
    session: String,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    text_scale: TextScale,
    brief: gpui::StyledText,
    error: String,
}

impl RenderOnce for FailedOutput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("failed-output", cx, |_, _| {
            (false, None::<Output>, None::<u64>)
        });
        let (open, output, attempt) = state.read(cx);
        let open = *open;
        let connection = self.desktop.upgrade().and_then(|desktop| {
            let app = desktop.read(cx);
            app.store
                .connected()
                .then_some(app.store.connection_generation)
        });
        if open
            && let Some(generation) = connection
            && *attempt != Some(generation)
            && !matches!(output, Some(Output::Ready(..) | Output::Missing))
        {
            let state = state.downgrade();
            let session = self.session.clone();
            let desktop = self.desktop.clone();
            let id = self.id.to_string();
            let palette = self.palette;
            let scale = self.text_scale;
            window.on_next_frame(move |window, cx| {
                let _ = state.update(cx, |(open, output, attempt), cx| {
                    if !*open || *attempt == Some(generation) {
                        return;
                    }
                    *attempt = Some(generation);
                    *output = Some(Output::Loading);
                    cx.notify();
                    let context = BlockContext {
                        session_id: &session,
                        palette,
                        text_scale: scale,
                        desktop,
                        find: None,
                    };
                    let state = cx.weak_entity();
                    local_request(
                        window,
                        cx,
                        &context,
                        ClientMessage::ToolOutputLoad {
                            session_id: session.clone(),
                            id,
                        },
                        move |response, _, cx| {
                            let result = match response {
                                Ok(ServerMessage::ToolOutput {
                                    lines: Some(lines),
                                    more,
                                    ..
                                }) => Output::Ready(lines.join("\n"), more),
                                Ok(ServerMessage::ToolOutput { lines: None, .. }) => {
                                    Output::Missing
                                }
                                _ => Output::Failed,
                            };
                            let _ = state.update(cx, |(_, output, attempt), cx| {
                                if *attempt == Some(generation) {
                                    *output = Some(result);
                                    cx.notify();
                                }
                            });
                        },
                    );
                });
            });
        }
        let body = open.then(|| match output {
            Some(Output::Ready(text, more)) => div()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(if *more {
                            format!("Last {} lines", text.lines().count())
                        } else {
                            "Output".into()
                        })
                        .child(DraftText {
                            session: self.session.clone(),
                            desktop: self.desktop.clone(),
                            text: {
                                let longest = self.command.split(|c| c != '`')
                                    .chain(text.split(|c| c != '`'))
                                    .map(str::len)
                                    .max()
                                    .unwrap_or_default();
                                let fence = "`".repeat((longest + 1).max(3));
                                format!("Failed command:\n{fence}sh\n{}\n{fence}\n\n{fence}text\n{text}\n{fence}", self.command).into()
                            },
                            prefix: "",
                            tooltip: "Attach the failed command and its output to your message",
                            icon_only: false,
                        }),
                )
                .child(
                    div()
                        .id("output-body")
                        .max_h(px(360.))
                        .overflow_scroll()
                        .font_family(CODE_FONT)
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .child(text.clone()),
                ),
            Some(Output::Missing) => div().child("The full output is no longer kept."),
            Some(Output::Failed) if connection.is_some() => div().child("Could not load the output. Reopen to retry."),
            _ if connection.is_none() => div().child("Waiting for the connection…"),
            _ => div().child("Loading output…"),
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .w_full()
                    .min_h(px(36.))
                    .child(div()
                        .id("tool-error")
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .line_height(px(18.))
                        .font_family(CODE_FONT)
                        .text_color(self.palette.red)
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(self.error.clone()).build(window, cx)
                        })
                        .child(self.brief))
                    .child(
                        action("tool-output", "Tool output")
                            .label(if open { "Hide output" } else { "Show output" })
                            .h(px(20.))
                            .flex_none()
                            .text_size(self.text_scale.size(TypeRole::Meta))
                            .on_click(move |_, _, cx| {
                                state.update(cx, |(open, output, attempt), cx| {
                                    *open = !*open;
                                    if *open && matches!(output, Some(Output::Failed)) {
                                        *attempt = None;
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .children(body)
    }
}

#[derive(IntoElement)]
struct ActivityBody {
    content: gpui::Div,
    list: gpui::ListState,
    index: usize,
    open: bool,
    changed: Option<Instant>,
}

impl RenderOnce for ActivityBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let height = window.use_keyed_state("activity-inner-height", cx, |_, _| px(0.));
        let full = *height.read(cx);
        let elapsed = self.changed.map(|at| at.elapsed());
        let animated = !cx.reduce_motion() && elapsed.is_some_and(|time| time < GROUP_MOTION);
        let mut clip = div().flex().flex_col().w_full().overflow_hidden();
        if animated {
            let ratio = elapsed.unwrap_or_default().as_secs_f32() / GROUP_MOTION.as_secs_f32();
            let progress = crate::theme::bezier(crate::theme::OUT, ratio);
            let fraction = if self.open { progress } else { 1. - progress };
            clip = clip.max_h(full * fraction);
            let list = self.list;
            let index = self.index;
            window.on_next_frame(move |window, _| {
                if index < list.item_count() {
                    list.remeasure_items(index..index + 1);
                }
                window.refresh();
            });
            window.request_animation_frame();
        } else if !self.open {
            return clip;
        }
        clip.child(self.content)
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(child) = bounds.first()
                    && child.size.height != *height.read(cx)
                {
                    height.update(cx, |current, _| *current = child.size.height);
                }
            })
    }
}

fn thought_seconds(since: f64, end: f64) -> u64 {
    ((end - since) / 1000.).round().max(1.) as u64
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Read,
    Edit,
    Run,
    Search,
    Other,
}

impl Category {
    fn of(tool: &Tool) -> Self {
        match tool.verb.as_ref() {
            "read" => Self::Read,
            "edit" | "write" => Self::Edit,
            "run" | "background" => Self::Run,
            "search" => Self::Search,
            _ => Self::Other,
        }
    }
}

fn tool_summary(
    roots: &[&Tool],
    tools: &[&Tool],
    tail: Option<&Tool>,
    thought_time: Option<u64>,
    palette: Palette,
    width: gpui::Pixels,
) -> ToolSummary {
    use std::collections::HashSet;
    let mut groups: Vec<(Category, Vec<&Tool>)> = Vec::new();
    for &tool in roots {
        if tail.is_some_and(|tail| tail.id == tool.id || tool.result.is_none()) {
            continue;
        }
        let cat = Category::of(tool);
        if let Some((_, items)) = groups.iter_mut().find(|(kind, _)| *kind == cat) {
            items.push(tool);
        } else {
            groups.push((cat, vec![tool]));
        }
    }
    let mut summary = String::new();
    let mut mono = Vec::new();
    let mut highlights = Vec::new();
    let mut add_part = |part: String, word_prefix: Option<usize>, diff: bool, color| {
        let part = part.replace(['\r', '\n'], " ");
        if !summary.is_empty() {
            summary.push_str(" · ");
        }
        let start = summary.len();
        summary.push_str(&part);
        let style = |color| HighlightStyle {
            color,
            ..Default::default()
        };
        if let Some(prefix) = word_prefix.filter(|prefix| *prefix < part.len()) {
            let end = summary.len();
            mono.push((start + prefix..end, SharedString::from(CODE_FONT)));
            if diff
                && let Some((base, _)) = part.rsplit_once(" −")
                && let Some((path, _)) = base.rsplit_once(" +")
            {
                highlights.extend([
                    (start + prefix..start + path.len(), style(None)),
                    (
                        start + path.len()..start + base.len(),
                        style(palette.appearance.color("--green")),
                    ),
                    (start + base.len()..end, style(Some(palette.red))),
                ]);
            } else {
                highlights.push((start + prefix..end, style(color)));
            }
        } else if color.is_some() {
            highlights.push((start..summary.len(), style(color)));
        }
    };
    for (cat, items) in groups {
        let n = items.len();
        let first = items[0];
        let target = first.summary.as_ref();
        let files = items
            .iter()
            .map(|tool| tool.summary.as_ref())
            .collect::<HashSet<_>>()
            .len();
        let part = match cat {
            Category::Read if files > 1 => format!("Read {files} files"),
            Category::Read => format!("Read {}", middle_cut(target)),
            Category::Edit if files > 1 => format!("Edited {files}"),
            Category::Edit => {
                let lead = if items.iter().all(|tool| tool.verb == "write") {
                    "Wrote"
                } else {
                    "Edited"
                };
                let (add, rm) = items
                    .iter()
                    .filter_map(|tool| match &tool.detail {
                        Some(ToolDetail::Diff { add, rm, .. }) => Some((*add, *rm)),
                        _ => None,
                    })
                    .fold((0., 0.), |(a, r), (add, rm)| (a + add, r + rm));
                format!("{lead} {} +{add} −{rm}", middle_cut(target))
            }
            Category::Run if n > 1 => format!("Ran {n} commands"),
            Category::Run => format!("Ran {target}"),
            Category::Search if n > 1 => format!("Searched {n} times"),
            Category::Search => format!("Searched {target}"),
            Category::Other if n > 1 => format!("Used {n} tools"),
            Category::Other => format!("Used {}", first.verb),
        };
        let prefix = match cat {
            Category::Read | Category::Edit => files == 1,
            _ => n == 1,
        }
        .then(|| part.find(' ').unwrap_or(0) + 1);
        add_part(part, prefix, cat == Category::Edit && files == 1, None);
    }
    let failed = roots
        .iter()
        .filter(|tool| {
            matches!(
                tool.result.as_deref(),
                Some(ServerEvent::ToolResult { error: Some(_), .. })
            )
        })
        .count();
    if failed > 0 {
        add_part(format!("{failed} failed"), None, false, Some(palette.red));
    }
    let pending = roots.iter().filter(|tool| tool.result.is_none()).count();
    if pending > 0 && tail.is_none() {
        add_part(
            format!("{pending} stopped"),
            None,
            false,
            palette.appearance.color("--faint"),
        );
    }
    if let Some(seconds) = thought_time {
        if seconds > 0 {
            add_part(format!("Thought {seconds}s"), Some(8), false, None);
        } else {
            add_part("Thought".into(), None, false, None);
        }
    }
    if let Some(tail) = tail {
        let done = tail.result.is_some();
        let (lead, target) = match (Category::of(tail), done) {
            (Category::Read, true) => ("Read", &tail.summary),
            (Category::Read, false) => ("Reading", &tail.summary),
            (Category::Edit, true) if tail.verb == "write" => ("Wrote", &tail.summary),
            (Category::Edit, true) => ("Edited", &tail.summary),
            (Category::Edit, false) if tail.verb == "write" => ("Writing", &tail.summary),
            (Category::Edit, false) => ("Editing", &tail.summary),
            (Category::Run, true) => ("Ran", &tail.summary),
            (Category::Run, false) => ("Running", &tail.summary),
            (Category::Search, true) => ("Searched", &tail.summary),
            (Category::Search, false) => ("Searching", &tail.summary),
            (Category::Other, true) => ("Used", &tail.verb),
            (Category::Other, false) => ("Using", &tail.verb),
        };
        let mut live = format!("{lead} {target}");
        let mut calls = tools
            .iter()
            .filter(|tool| tool.parent.as_ref() == Some(&tail.id));
        if !done && let Some(last) = calls.next_back() {
            let count = calls.count() + 1;
            let noun = if count == 1 { "call" } else { "calls" };
            live = format!("Running {} · {count} {noun} · {}", tail.verb, last.summary);
        } else if pending > usize::from(!done) {
            live.push_str(&format!(" and {} more", pending - usize::from(!done)));
        }
        let prefix = live.find(' ').map(|at| at + 1);
        add_part(live, prefix, false, Some(palette.ink));
    }
    ToolSummary { text: summary.into(), highlights, mono, width }
}

#[derive(gpui::IntoElement)]
struct ToolSummary {
    text: SharedString,
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
    mono: Vec<(std::ops::Range<usize>, SharedString)>,
    width: gpui::Pixels,
}

impl RenderOnce for ToolSummary {
    fn render(mut self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let mut runs = Vec::with_capacity(self.mono.len() * 2 + 1);
        let mut end = 0;
        for (range, family) in &self.mono {
            if range.start > end {
                runs.push(style.to_run(range.start - end));
            }
            let mut run = style.to_run(range.len());
            run.font.family = family.clone();
            runs.push(run);
            end = range.end;
        }
        if end < self.text.len() {
            runs.push(style.to_run(self.text.len() - end));
        }
        let text_system = window.text_system();
        let line = text_system.shape_line(self.text.clone(), font_size, &runs, None);
        if line.width > self.width {
            let ellipsis = text_system.shape_line("…".into(), font_size, &[style.to_run(3)], None);
            let limit = (self.width - ellipsis.width - px(2.)).max(px(0.));
            if let Some(cut) = line.index_for_x(limit) {
                self.text = format!("{}…", &self.text[..cut]).into();
                self.highlights.retain_mut(|(range, _)| {
                    range.end = range.end.min(cut);
                    range.start < range.end
                });
                self.mono.retain_mut(|(range, _)| {
                    range.end = range.end.min(cut);
                    range.start < range.end
                });
            }
        }
        StyledText::new(self.text)
            .with_highlights(self.highlights)
            .with_font_family_overrides(self.mono)
    }
}

pub(super) fn middle_cut(text: &str) -> std::borrow::Cow<'_, str> {
    const LIMIT: usize = 96;
    if text.chars().take(LIMIT + 1).count() <= LIMIT {
        return text.into();
    }
    let head = text.char_indices().nth(36).map_or(0, |(offset, _)| offset);
    let tail = text
        .char_indices()
        .rev()
        .nth(58)
        .map_or(head, |(offset, _)| offset);
    format!("{}…{}", &text[..head], &text[tail..]).into()
}
