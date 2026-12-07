use crate::i18n::{tr, trf};
use super::{
    DraftText, Row, action, disclosure,
    images::{ConversationImage, ViewerTrigger, attach_thumbnail, open_viewer},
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
    IntoElement, ListState, ObjectFit, ParentElement, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, StyledText, WeakEntity, Window, canvas, div, img,
    prelude::FluentBuilder, px,
};

use std::{cell::Cell, rc::Rc, time::{Duration, Instant}};

const GROUP_MOTION: Duration = Duration::from_millis(240);

impl Desktop {
    pub(crate) fn image_job_start(&self, id: &str) -> Option<(usize, f64)> {
        let active = &self.store.active;
        let index = active.transcript.lookup(super::Kind::Tool, id)?;
        let row = &active.transcript.rows[index];
        let at = row.at.or_else(|| {
            let seq = row.first_seq?;
            let event = active.events.get(
                active
                    .events
                    .binary_search_by_key(&seq, |event| event.seq)
                    .ok()?,
            )?;
            match &event.body {
                ServerEvent::Tool { id: start, .. } if start == id => event.at,
                _ => None,
            }
        })?;
        Some((index, at))
    }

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
        let busy = transcript.group_is_live(index) && tail.is_some_and(|tool| tool.result.is_none());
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
            .text_size(self.text_scale.reading_size(TypeRole::Meta))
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
                                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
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
                                .aria_label(tr("Running"))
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
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .line_height(self.text_scale.reading_size(TypeRole::Meta) * 1.9)
                        .children(folded.iter().filter_map(|item| match item {
                            Activity::Tool(tool) if roots.iter().any(|root| root.id == tool.id) => {
                                Some(self.render_tool_in_group(tool, &tools, row, index, entity, busy))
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
                                .text_size(self.text_scale.reading_size(TypeRole::Ui))
                                .child(note.clone())
                        })
                }))
            })
            .children(
                roots
                    .iter()
                    .filter_map(|tool| self.render_tool_image(tool, entity)),
            )
            .children(roots.iter().filter_map(|tool| self.render_tool_recording(tool)))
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
        let origin = self.web_url();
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
                    .aria_label(trf("Open image: {label}", &[("label", &label)]))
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
        if let Some(image) = ConversationImage::attachment(src, origin.as_deref()) {
            let desktop = entity.downgrade();
            let label = tool.summary.clone();
            return Some(ViewerTrigger(
                id.clone().into(),
                action(id, "Open image")
                    .label(tr("Open image"))
                    .on_click(move |_, window, cx| image.open(label.clone(), desktop.clone(), window, cx)),
            ).into_any_element());
        }
        browser_url(src, origin.as_deref()).map(|url| {
            action(id, "Open image")
                .label(tr("Open image"))
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        })
    }

    fn render_tool_recording(&self, tool: &Tool) -> Option<AnyElement> {
        let ServerEvent::ToolResult { video: Some(video), .. } = tool.result.as_deref()? else {
            return None;
        };
        let origin = self.web_url();
        let url = browser_url(&video.src, origin.as_deref())?;
        let poster = video.poster.as_deref().and_then(local_image_path);
        let p = self.palette;
        let seconds = (video.ms.max(0.) / 1000.) as u64;
        let label = format!("{} · {}:{:02}", video.path, seconds / 60, seconds % 60);
        Some(div()
            .id((ElementId::from("tool-recording"), tool.id.clone()))
            .w(px(video.w.clamp(1., 560.) as f32))
            .max_w_full()
            .child(div().relative().w_full()
                .aspect_ratio((video.w.max(1.) / video.h.max(1.)) as f32)
                .rounded(px(10.)).border_1().border_color(p.line).bg(p.soft).overflow_hidden()
                .children(poster.map(|path| img(path).absolute().inset_0().size_full().object_fit(ObjectFit::Contain)))
                .child(div().absolute().inset_0().flex().items_center().justify_center()
                    .child(action("play-recording", "Play the recording")
                        .size(px(44.)).rounded_full()
                        .icon(gpui_kit_assets::IconName::Play)
                        .bg(gpui::rgba(0x1e1d1bb8)).text_color(gpui::white())
                        .on_click(move |_, _, cx| cx.open_url(&url)))))
            .child(div().mt(px(6.)).truncate().font_family(CODE_FONT)
                .text_size(self.text_scale.reading_size(TypeRole::Caption))
                .text_color(p.faint).child(label))
            .into_any_element())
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
        let label = if live { tr("Thinking") } else { tr("Thought") };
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
        let peek_allowed = !open && self.window_visible && !self.lite_mode();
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
                                .text_size(self.text_scale.reading_size(TypeRole::Ui))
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
                                        .text_size(self.text_scale.reading_size(TypeRole::Caption))
                                        .text_color(faint)
                                        .child(time)
                                }))
                                .when(live, |el| {
                                    el.child(
                                        div().flex_none().size(px(5.)).rounded_full().bg(self.palette.accent),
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
                .child(ThoughtPeek {
                    text: text.clone().into(),
                    live,
                    allowed: peek_allowed,
                    palette: self.palette,
                    font: self.text_scale.reading_size(TypeRole::Ui),
                })
                .when(open, |element| {
                    element.child(
                        div()
                            .id("reasoning-body")
                            .role(Role::Group)
                            .aria_label(tr("Reasoning summary"))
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
        self.render_tool_in_group(tool, tools, row, index, entity, false)
    }

    fn render_tool_in_group(
        &self,
        tool: &Tool,
        tools: &[&Tool],
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
        busy: bool,
    ) -> AnyElement {
        let palette = self.palette;
        let children = tools
            .iter()
            .copied()
            .filter(|child| child.parent.as_ref() == Some(&tool.id))
            .collect::<Vec<_>>();
        let result = tool.result.as_deref();
        let running = busy && result.is_none();
        let (error, brief, status) = match result {
            Some(ServerEvent::ToolResult { error, brief, .. }) if error.is_some() => {
                (error.as_deref(), brief.as_deref(), "failed")
            }
            Some(_) if matches!(tool.verb.as_ref(), "run" | "background") => (None, None, "Done"),
            None if matches!(tool.verb.as_ref(), "run" | "background")
                && !running =>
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
        let label = format!("{} {summary} {}", tool.name, tr(if running { "Running" } else { status }));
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
            .text_size(self.text_scale.reading_size(TypeRole::Meta))
            .line_height(self.text_scale.reading_size(TypeRole::Meta) * 1.9)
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
                    .text_color(if running { palette.accent_text } else { palette.muted })
                    .child(tool.verb.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(CODE_FONT)
                    .text_color(if error.is_some() {
                        palette.red
                    } else if running {
                        palette.ink
                    } else {
                        palette.muted
                    })
                    .child(summary),
            )
            .children(diff.and_then(|detail| match detail {
                ToolDetail::Diff { add, rm, .. } => {
                    Some(self.change_counts(*add, *rm, self.text_scale.reading_size(TypeRole::Meta)))
                }
                _ => None,
            }))
            .when(!children.is_empty(), |el| {
                el.child(div().flex().gap(px(4.)).flex_none().font_family(crate::theme::UI_FONT)
                    .text_size(self.text_scale.reading_size(TypeRole::Caption))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(palette.muted)
                    .child(trf(if children.len() == 1 { "{n} call" } else { "{n} calls" }, &[("n", &children.len())]))
                    .when(failed > 0, |count| count.child(div().text_color(palette.red).child(trf("· {n} failed", &[("n", &failed)])))))
            })
            .when(status == "Done", |el| {
                el.child(
                    gpui_component::Icon::new(gpui_kit_assets::IconName::Check)
                        .size(px(12.))
                        .flex_none()
                        .text_color(palette.appearance.color("--green").unwrap_or(palette.ink)),
                )
            })
            .when(!status.is_empty() && status != "Done", |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_size(self.text_scale.reading_size(TypeRole::Caption))
                        .text_color(if error.is_some() {
                            palette.red
                        } else {
                            palette.muted
                        })
                         .child(tr(status)),
                )
            });
        let control = if diff.is_some() || expandable {
            ToolDisclosure {
                key,
                row: row.id.clone(),
                index,
                desktop: entity.downgrade(),
                list: self.list.clone(),
                open,
                label: label.clone().into(),
                tooltip: match (diff.is_some(), open) {
                    (true, true) => tr("Hide inline diff"),
                    (true, false) => tr("Show inline diff"),
                    (false, true) => tr("Hide the calls"),
                    (false, false) => tr("Show the calls the program made"),
                },
                palette,
                height: self.text_scale.reading_size(TypeRole::Meta) * 1.9,
                header: header.into_any_element(),
            }.into_any_element()
        } else {
                if matches!(tool.verb.as_ref(), "read" | "edit")
                    && (tool.summary.contains('/') || tool.summary.contains('.'))
                {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .font_family(CODE_FONT)
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .line_height(self.text_scale.reading_size(TypeRole::Meta) * 1.9)
                        .child(div().text_color(if running { palette.accent_text } else { palette.muted }).child(tool.verb.clone()))
                        .child(
                            self.file_button(
                                "tool-file",
                                &tool.summary,
                                self.text_scale.reading_size(TypeRole::Meta),
                                entity,
                            ),
                        )
                        .into_any_element()
                } else {
                    header.into_any_element()
                }
            };
        let tool_content = div()
            .flex().flex_col().items_start().w_full()
            .child(div().relative().w_full().min_w_0()
                .when(running, |el| el.rounded(px(4.))
                    .bg(gpui::linear_gradient(90.,
                        gpui::linear_color_stop(palette.accent.opacity(0.10), 0.),
                        gpui::linear_color_stop(palette.accent.opacity(0.), 0.7),
                    ))
                    .child(div().absolute().left(px(-6.)).top(px(5.)).bottom(px(5.))
                        .w(px(2.)).rounded(px(2.)).bg(palette.accent)))
                .child(control))
            .children(error.filter(|_| output.is_none()).map(|message| {
                div()
                    .id("tool-error")
                    .w_full()
                    .pb(px(4.))
                    .text_size(self.text_scale.reading_size(TypeRole::Meta))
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
                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
                    .text_color(palette.muted)
                    .child(self.conversation_find.marked_text(&tool.id, note, palette))
            }))
            .when(open, |element| {
                element
                    .children(diff.and_then(Self::panel_diff_detail).map(|detail| {
                        let body = self.render_diff_frame(
                            &detail,
                            &tool.id,
                            result.map(|_| error.is_none()),
                            false,
                            self.text_scale.reading_size(TypeRole::Meta),
                            entity,
                        ).into_any_element();
                        InlineDiff { body, motion: !self.lite_mode() }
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
                                    self.render_tool_in_group(child, tools, row, index, entity, running)
                                })),
                        )
                    })
            });
        div().id((ElementId::from("tool"), tool.id.clone()))
            .role(Role::Group).aria_label(label).w_full()
            .child(ToolDim { content: tool_content, dimmed: busy && !running, motion: !self.lite_mode() })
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
        self.render_diff_frame(detail, id, applied, false, self.text_scale.size(TypeRole::Meta), entity)
    }

    // `fit` sizes the frame to its content, as the web's `.askd` column does for a Write permission.
    pub(crate) fn render_diff_frame(
        &self,
        detail: &DiffDetail,
        id: &str,
        applied: Option<bool>,
        fit: bool,
        font_size: gpui::Pixels,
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
        let path_button = self.file_button("diff-file", path, font_size, entity);
        div()
            .id("diff")
            .group("diff-frame")
            .role(Role::Group)
            .aria_label(trf("Diff of {path}", &[("path", &path)]))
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
                    .text_size(font_size)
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
                    .child(self.change_counts(*add, *rm, font_size))
                    .children(applied.map(|ok| {
                        div()
                            .text_color(if ok { self.green() } else { p.red })
                            .child(tr(if ok { "applied" } else { "failed" }))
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
                        font_size,
                    })
                    .child(
                        action("read-diff", "Open diff viewer")
                            .icon(gpui_kit_assets::IconName::Maximize)
                            .tooltip(tr("Open diff viewer"))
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
                    .text_size(font_size)
                    .when(fit, |el| {
                        el.py(px(4.)).line_height(font_size * 1.8)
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
                        el.child(div().px(px(12.)).child(trf("… {more} more lines", &[("more", &more)])))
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
            .aria_label(tr("Turn changes"))
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .p(px(2.))
            .text_size(self.text_scale.reading_size(TypeRole::Ui))
            .children(
                row.changes
                    .iter()
                    .filter(|change| !change.files.is_empty() || change.more > 0.)
                    .map(|change| {
                        let count = change.files.len() as f64 + change.more;
                        let files = trf(if count == 1. { "{n} file" } else { "{n} files" }, &[("n", &count)]);
                        let id = change.id.clone();
                        let desktop = entity.downgrade();
                        let label = trf(
                            "Open changes for {name}: {files}, +{add}, −{removed}",
                            &[("name", &change.name), ("files", &files), ("add", &change.add),
                              ("removed", &change.rm)],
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
                                tr("Open the reverts; each one can be put back from there")
                            }
                            Some(crate::protocol::ServerEventChangesKind::Shell) => {
                                tr("Files changed by commands or other programs, not by a file tool")
                            }
                            _ => tr("Open the full diff"),
                        };
                        action((ElementId::from("change-card"), id.clone()), "Open changes")
                            .accessibility_label(if live {
                                trf("{label}. Still working", &[("label", &label)])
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
                                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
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
                                        div().text_color(p.muted).child(files),
                                    )
                                    .child(self.change_counts(
                                        change.add,
                                        change.rm,
                                        self.text_scale.reading_size(TypeRole::Meta),
                                    ))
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
        font_size: gpui::Pixels,
        entity: &Entity<Self>,
    ) -> gpui_component::button::Button {
        let desktop = entity.downgrade();
        let label = path.to_owned();
        let (path, line) = super::file_location(path);
        action(id, "Open file")
            .accessibility_label(trf("Open {label}", &[("label", &label)]))
            .tooltip(trf("Open {label}", &[("label", &label)]))
            .child(div().min_w_0().truncate().text_size(font_size).child(label))
            .on_click(move |_, window, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    app.open_file_view(&path, line, window, cx);
                });
            })
    }

    fn change_counts(&self, add: f64, rm: f64, font_size: gpui::Pixels) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .gap(px(7.))
            .font_family(CODE_FONT)
            .text_size(font_size)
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

#[derive(IntoElement)]
struct ThoughtPeek {
    text: SharedString,
    live: bool,
    allowed: bool,
    palette: Palette,
    font: Pixels,
}

impl RenderOnce for ThoughtPeek {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("thought-peek", cx, |_, _| {
            (false, None::<Instant>, Rc::new(Cell::new(px(0.))))
        });
        let animated = self.allowed && !cx.reduce_motion();
        let (fold, height) = state.update(cx, |(shown, ended, height), _| {
            if !self.allowed {
                *shown = false;
                *ended = None;
            } else if self.live {
                *shown = true;
                *ended = None;
            } else if *shown {
                *shown = false;
                *ended = animated.then(Instant::now);
            }
            let fold = ended.filter(|_| animated).map(|at| at.elapsed().as_secs_f32() / 0.24)
                .filter(|progress| *progress < 1.);
            (fold, height.clone())
        });
        if !self.allowed || (!self.live && fold.is_none()) {
            return div();
        }
        let tail = self.text.chars().rev().filter(|ch| *ch != '`').take(1024).collect::<Vec<_>>();
        let tail = tail.into_iter().rev().collect::<String>();
        let font = self.font;
        let p = self.palette;
        let progress = fold.map_or(0., |time| crate::theme::bezier(crate::theme::OUT, time));
        let cap = if fold.is_some() { height.get() * (1. - 0.8 * progress) } else { font * 4.8 };
        div().w_full().pl(px(20.)).mt(px(4.)).opacity(1. - progress).child(div()
            .relative()
            .w_full()
            .pl(px(12.))
            .border_l_1()
            .border_color(p.line)
            .max_h(cap)
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_end()
            .text_size(font)
            .line_height(font * 1.6)
            .text_color(p.faint)
            .child(div().flex_none().w_full().child(tail.trim_end().to_owned()))
            .child(div().absolute().top_0().left_0().right_0().h(font * 1.4).bg(
                gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(p.bg, 0.),
                    gpui::linear_color_stop(p.bg.opacity(0.), 1.),
                ),
            ))
            .child(canvas(move |bounds, window, _| {
                if fold.is_none() {
                    height.set(bounds.size.height);
                } else if window.is_visible() && bounds.intersects(&window.content_mask().bounds) {
                    window.request_animation_frame();
                }
            }, |_, _, _, _| {}).absolute().inset_0().size_full()))
    }
}

#[derive(IntoElement)]
struct ToolDisclosure {
    key: SharedString,
    row: SharedString,
    index: usize,
    desktop: WeakEntity<Desktop>,
    list: ListState,
    open: bool,
    label: SharedString,
    tooltip: &'static str,
    palette: Palette,
    height: Pixels,
    header: AnyElement,
}

impl RenderOnce for ToolDisclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = window.use_keyed_state("tool-disclosure-anchor", cx, |_, _| {
            Rc::new(Cell::new((px(0.), None::<Pixels>)))
        }).read(cx).clone();
        let clicked = anchor.clone();
        let p = self.palette;
        // Flex keeps the button at its content width; stretched, it centers its content.
        div().relative().flex()
            .child(action("tool-disclosure", self.tooltip)
                .accessibility_label(self.label)
                .toggled(self.open)
                .flex_shrink_1()
                .min_w_0()
                .h(self.height)
                .px(px(6.))
                .ml(px(-6.))
                .rounded(px(6.))
                .when(self.open, |button| button.bg(p.soft))
                .child(self.header)
                .child(super::DisclosureChevron {
                    open: self.open, icon: gpui_component::IconName::ChevronRight,
                    degrees: 90., ms: 200, size: 10.,
                })
                .on_click(move |_, _, cx| {
                    let (top, _) = clicked.get();
                    clicked.set((top, Some(top)));
                    let _ = self.desktop.update(cx, |app, cx| {
                        super::toggle_disclosure(app, self.index, &self.row, &self.key, cx);
                    });
                }))
            .child(canvas(move |bounds, window, cx| {
                let top = bounds.top();
                let (_, held) = anchor.replace((top, None));
                if let Some(held) = held.filter(|held| f32::from(top - *held).abs() >= 1.) {
                    let list = self.list.clone();
                    window.defer(cx, move |window, _| {
                        list.scroll_by(top - held);
                        window.refresh();
                    });
                }
            }, |_, _, _, _| {}).absolute().inset_0().size_full())
    }
}

#[derive(IntoElement)]
struct InlineDiff {
    body: AnyElement,
    motion: bool,
}

impl RenderOnce for InlineDiff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let started = window.use_keyed_state("inline-diff-open", cx, |_, _| Instant::now());
        let elapsed = started.read(cx).elapsed().as_secs_f32();
        let animate = self.motion && !cx.reduce_motion() && elapsed < 0.2;
        let progress = if animate { crate::theme::bezier(crate::theme::OUT, elapsed / 0.2) } else { 1. };
        div().w_full().relative().top(px(-4. * (1. - progress))).opacity(progress)
            .child(self.body)
            .on_children_prepainted(move |bounds, window, _| {
                if animate && window.is_visible() && bounds.first().is_some_and(|bounds| {
                    bounds.intersects(&window.content_mask().bounds)
                }) {
                    window.request_animation_frame();
                }
            })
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
                            trf("Last {n} lines", &[("n", &text.lines().count())])
                        } else {
                            tr("Output").into()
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
                            font_size: self.text_scale.reading_size(TypeRole::Meta),
                        }),
                )
                .child(
                    div()
                        .id("output-body")
                        .max_h(px(360.))
                        .overflow_scroll()
                        .font_family(CODE_FONT)
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .child(text.clone()),
                ),
            Some(Output::Missing) => div().child(tr("The full output is no longer kept.")),
            Some(Output::Failed) if connection.is_some() => div().child(tr("Could not load the output. Reopen to retry.")),
            _ if connection.is_none() => div().child(tr("Waiting for the connection…")),
            _ => div().child(tr("Loading output…")),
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
                            .child(div()
                                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                                .child(if open { tr("Hide output") } else { tr("Show output") }))
                            .h(px(20.))
                            .flex_none()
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
struct ToolDim {
    content: gpui::Div,
    dimmed: bool,
    motion: bool,
}

impl RenderOnce for ToolDim {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = if self.dimmed { 0.60 } else { 1. };
        let state = window.use_keyed_state("tool-opacity", cx, |_, _| {
            (target, target, Instant::now())
        });
        let motion = self.motion && !cx.reduce_motion();
        let (opacity, animating) = state.update(cx, |(from, to, since), _| {
            if !motion {
                *from = target;
                *to = target;
                return (target, false);
            }
            let fraction = (since.elapsed().as_secs_f32() / 0.4).min(1.);
            let opacity = *from + (*to - *from) * crate::theme::bezier(crate::theme::OUT, fraction);
            if target != *to {
                *from = opacity;
                *to = target;
                *since = Instant::now();
                return (opacity, true);
            }
            (opacity, *from != *to && fraction < 1.)
        });
        div().opacity(opacity).w_full().child(self.content)
            .on_children_prepainted(move |bounds, window, _| {
                if animating && window.is_visible() && bounds.first().is_some_and(|bounds| {
                    bounds.intersects(&window.content_mask().bounds)
                }) {
                    window.request_animation_frame();
                }
            })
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
            Category::Read if files > 1 => trf("Read {n} files", &[("n", &files)]),
            Category::Read => trf("Read {target}", &[("target", &middle_cut(target))]),
            Category::Edit if files > 1 => trf("Edited {files}", &[("files", &files)]),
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
                format!("{} {} +{add} −{rm}", tr(lead), middle_cut(target))
            }
            Category::Run if n > 1 => trf("Ran {n} commands", &[("n", &n)]),
            Category::Run => trf("Ran {target}", &[("target", &target)]),
            Category::Search if n > 1 => trf("Searched {n} times", &[("n", &n)]),
            Category::Search => trf("Searched {target}", &[("target", &target)]),
            Category::Other if n > 1 => trf("Used {n} tools", &[("n", &n)]),
            Category::Other => trf("Used {tool}", &[("tool", &first.verb)]),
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
        add_part(trf("{n} failed", &[("n", &failed)]), None, false, Some(palette.red));
    }
    let pending = roots.iter().filter(|tool| tool.result.is_none()).count();
    if pending > 0 && tail.is_none() {
        add_part(
            trf("{n} stopped", &[("n", &pending)]),
            None,
            false,
            palette.appearance.color("--faint"),
        );
    }
    if let Some(seconds) = thought_time {
        if seconds > 0 {
            add_part(trf("Thought {seconds}s", &[("seconds", &seconds)]), Some(8), false, None);
        } else {
            add_part(tr("Thought").into(), None, false, None);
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
        let mut live = format!("{} {target}", tr(lead));
        let mut calls = tools
            .iter()
            .filter(|tool| tool.parent.as_ref() == Some(&tail.id));
        if !done && let Some(last) = calls.next_back() {
            let count = calls.count() + 1;
            let noun = if count == 1 { "call" } else { "calls" };
            live = trf("Running {tool} · {count} {noun} · {summary}", &[("tool", &tail.verb), ("count", &count), ("noun", &tr(noun)), ("summary", &last.summary)]);
        } else if pending > usize::from(!done) {
            live.push_str(&trf(" and {n} more", &[("n", &(pending - usize::from(!done)))]));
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
