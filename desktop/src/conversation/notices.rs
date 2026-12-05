use crate::{
    protocol::{
        ClaimCheckStatus, ClaimVerdictVerdict, ClientMessage, HeadsUp, HeadsUpActionKind, Provider,
        UiElement, UiNode,
    },
    shell::Desktop,
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, Role, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{Disableable as _, button::ButtonVariants as _};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

pub(crate) fn notice_rows(
    id: &'static str,
    rows: Vec<AnyElement>,
    room: gpui::Pixels,
    row_height: gpui::Pixels,
    scroll: gpui::ScrollHandle,
) -> gpui::Stateful<gpui::Div> {
    let fitting = ((room - px(10.)) / row_height).floor().max(1.) as usize;
    let visible = fitting.min(rows.len());
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_none()
        .h(row_height * visible as f32)
        .overflow_hidden()
        .track_scroll(&scroll)
        .on_scroll(move |event, window, cx| {
            let delta = event.delta.pixel_delta(row_height).y;
            if delta != px(0.) {
                let mut offset = scroll.offset();
                let row = (offset.y / row_height).round() + (delta / row_height).signum();
                offset.y = (row_height * row).clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(offset);
                window.refresh();
                cx.stop_propagation();
            }
        })
        .children(rows.into_iter().map(|row| div().flex_none().h(row_height).child(row)))
}

pub(crate) struct PluginAttachment {
    short: String,
    _timer: gpui::Task<()>,
}

thread_local! {
    static DISABLED_CHECKERS: RefCell<Vec<String>> = RefCell::new(
        checker_preferences()
            .and_then(|path| std::fs::File::open(path).ok())
            .and_then(|file| serde_json::from_reader(file).ok())
            .unwrap_or_default(),
    );
}

fn checker_preferences() -> Option<PathBuf> {
    Some(
        crate::composer::DraftPersistence::directory()?
            .parent()?
            .join("desktop-claim-checkers.json"),
    )
}

#[derive(IntoElement)]
pub(super) struct NoticeStack {
    pub(super) session: gpui::SharedString,
    pub(super) title: gpui::SharedString,
    pub(super) title_font: gpui::SharedString,
    pub(super) title_controls: gpui::Pixels,
    pub(super) title_row: Option<gpui::Bounds<gpui::Pixels>>,
    pub(super) below_history: bool,
    pub(super) narrow: bool,
    pub(super) palette: crate::theme::Palette,
    pub(super) size: gpui::Pixels,
    pub(super) summary: String,
    pub(super) can_show_solo: bool,
    pub(super) content: Vec<(String, AnyElement)>,
}

struct NoticePresentation {
    open: bool,
    focus: gpui::FocusHandle,
    panel_bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    seen: HashSet<String>,
    solo: Option<(String, Duration)>,
    solo_focus: gpui::FocusHandle,
    solo_hovered: bool,
    merging: Option<(String, Instant)>,
    count: usize,
    count_change: Option<(usize, Instant)>,
    started: Option<Instant>,
    redraw: Option<gpui::Task<()>>,
}

impl RenderOnce for NoticeStack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const SOLO_DURATION: Duration = Duration::from_secs(10);
        let p = self.palette;
        let origin = window.use_keyed_state(
            (gpui::ElementId::from("notices-origin"), self.session.clone()),
            cx,
            |_, _| gpui::Bounds::<gpui::Pixels>::default(),
        );
        let container = *origin.read(cx);
        let container_left = container.left();
        let viewport = window.viewport_size();
        let desktop = window.root::<gpui_component::Root>().flatten()
            .and_then(|root| root.read(cx).view().clone().downcast::<Desktop>().ok());
        let stack_top = px(if self.below_history { 38. } else { 10. });
        let stack_top = desktop
            .as_ref()
            .and_then(|desktop| desktop.read(cx).connection_notice_bottom(viewport.width))
            .map_or(stack_top, |bottom| stack_top.max(bottom + px(6.) - container.top()));
        let placement = div().absolute().top(stack_top);
        let max_left = (viewport.width - px(24.)).max(px(0.));
        let width = px(420.).min(max_left);
        let (placement, chip_offset, chip_center) = if self.narrow {
            (
                placement.left(viewport.width - px(12.) - width - container_left).w(width),
                px(0.),
                viewport.width - px(12.),
            )
        } else {
            let mut font = gpui::font(self.title_font);
            font.weight = FontWeight::BOLD;
            let run = gpui::TextRun {
                len: self.title.len(),
                font,
                color: p.ink,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let title_width = window
                .text_system()
                .shape_line(self.title, px(12.), &[run], None)
                .width;
            // The row box can stretch to the column, so only its left edge is taken.
            let row_left = self.title_row.map_or(container_left, |row| row.left());
            let center = row_left + px(12.) + (title_width + self.title_controls) / 2.;
            let right = px(12.) + max_left;
            let left = window.pixel_snap((center - width / 2.).clamp(px(12.), right - width));
            let chip_center = window.pixel_snap(center.clamp(px(12.), right));
            (
                placement.left(left - container_left).w(width),
                chip_center - left - width / 2.,
                chip_center,
            )
        };
        let composer_height = desktop.as_ref().map_or(px(54.), |desktop| {
            desktop.read(cx).composer_triggers.composer_height()
        });
        let motion = window.is_visible() && !cx.reduce_motion()
            && !desktop.is_some_and(|desktop| desktop.read(cx).lite_mode());
        let state = window.use_keyed_state(
            (gpui::ElementId::from("notices-open"), self.session.clone()),
            cx,
            |_, cx| NoticePresentation {
                open: false,
                focus: cx.focus_handle(),
                panel_bounds: Rc::default(),
                seen: HashSet::new(),
                solo: None,
                solo_focus: cx.focus_handle(),
                solo_hovered: false,
                merging: None,
                count: 0,
                count_change: None,
                started: None,
                redraw: None,
            },
        );
        let visible = window.is_visible();
        let (open, focus, panel_bounds, solo, solo_focus, merging, count, count_change) = state.update(cx, |presentation, cx| {
            let now = Instant::now();
            if let Some(started) = presentation.started.take()
                && let Some((_, remaining)) = presentation.solo.as_mut()
            {
                *remaining = remaining.saturating_sub(now - started);
                if *remaining == Duration::ZERO {
                    presentation.merging = presentation.solo.take().map(|(id, _)| (id, now));
                }
            }
            if !motion || presentation
                .merging
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(500))
            {
                presentation.merging = None;
            }
            if presentation
                .solo
                .as_ref()
                .is_some_and(|(id, _)| !self.content.iter().any(|(current, _)| current == id))
            {
                presentation.solo = None;
            }
            if self.can_show_solo
                && !presentation.open
                && let Some((id, _)) = self
                    .content
                    .iter()
                    .rev()
                    .find(|(id, _)| !presentation.seen.contains(id))
            {
                if motion && let Some((previous, _)) = presentation.solo.take() {
                    presentation.merging = Some((previous, now));
                }
                presentation.solo = Some((id.clone(), SOLO_DURATION));
            }
            presentation.seen = self.content.iter().map(|(id, _)| id.clone()).collect();
            if presentation.solo.is_none() {
                presentation.solo_hovered = false;
            }
            if visible && !presentation.solo_hovered
                && !presentation.solo_focus.contains_focused(window, cx)
                && let Some((_, remaining)) = &presentation.solo
            {
                presentation.started = Some(now);
                if presentation.redraw.is_none() {
                    let delay = if motion {
                        (*remaining).min(Duration::from_millis(16))
                    } else {
                        *remaining
                    };
                    let timer = cx.background_executor().timer(delay);
                    presentation.redraw = Some(cx.spawn_in(window, async move |state, cx| {
                        timer.await;
                        let _ = cx.update(|window, cx| {
                            let _ = state.update(cx, |presentation, _| presentation.redraw = None);
                            window.refresh();
                        });
                    }));
                }
            } else {
                presentation.redraw = None;
            }
            let count = self.content.iter().filter(|(id, _)| {
                presentation.solo.as_ref().is_none_or(|(solo, _)| solo != id)
                    && presentation.merging.as_ref().is_none_or(|(merging, _)| merging != id)
            }).count();
            if count != presentation.count {
                presentation.count_change = (presentation.count > 0 && count > 0)
                    .then_some((presentation.count, now));
                presentation.count = count;
            }
            if !motion || presentation.count_change.is_some_and(|(_, start)| {
                now.duration_since(start) >= Duration::from_millis(280)
            }) {
                presentation.count_change = None;
            }
            (
                presentation.open,
                presentation.focus.clone(),
                presentation.panel_bounds.clone(),
                presentation.solo.clone(),
                presentation.solo_focus.clone(),
                presentation.merging.clone(),
                count,
                presentation.count_change,
            )
        });
        let mut stacked = Vec::new();
        let mut solo_content = None;
        let mut merging_content = None;
        for (id, item) in self.content {
            if let Some((_, remaining)) = solo.as_ref().filter(|(solo, _)| solo == &id) {
                let hover_state = state.clone();
                solo_content = Some(
                    div()
                        .id("new-notice")
                        .role(Role::Status)
                        .track_focus(&solo_focus)
                        .on_hover(move |hovered, window, cx| {
                            hover_state.update(cx, |presentation, _| {
                                presentation.solo_hovered = *hovered;
                            });
                            window.refresh();
                        })
                        .max_w_full()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.surface)
                        .p(px(8.))
                        .child(item)
                        .child(
                            div().mt(px(4.)).h(px(2.)).child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(
                                        remaining.as_secs_f32() / SOLO_DURATION.as_secs_f32(),
                                    ))
                                    .bg(p.appearance.color("--decor").unwrap_or(p.muted)),
                            ),
                        ),
                );
            } else if !open && merging.as_ref().is_some_and(|(merging, _)| merging == &id) {
                let at = merging
                    .as_ref()
                    .map(|(_, at)| *at)
                    .unwrap_or_else(Instant::now);
                let elapsed = at.elapsed().as_secs_f32() / 0.5;
                let progress = crate::theme::bezier([0.77, 0., 0.175, 1.], elapsed.min(1.));
                if motion {
                    window.request_animation_frame();
                }
                if !motion {
                    continue;
                }
                merging_content = Some(
                    div()
                        .id("notice-merging")
                        .absolute()
                        .max_w_full()
                        .top(px(36. * (1. - progress)))
                        .opacity(1. - progress)
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.surface)
                        .p(px(8.))
                        .child(item),
                );
            } else {
                stacked.push(item);
            }
        }
        let frame = div()
            .id((gpui::ElementId::from("heads-ups"), self.session.clone()))
            .relative()
            .max_w(width)
            .w_full()
            .text_size(self.size)
            .text_color(p.muted)
            .role(Role::Status)
            .aria_label(self.summary.clone())
            .flex()
            .flex_col()
            .when(self.narrow, |frame| frame.items_end())
            .when(!self.narrow, |frame| frame.items_center())
            .gap(px(6.));
        // Measure the transcript origin independently of the pill and panel widths.
        let overlay = div().absolute().inset_0().child(
            gpui::canvas(
                move |bounds, window, cx| {
                    if *origin.read(cx) != bounds {
                        origin.update(cx, |value, _| *value = bounds);
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        if count == 0 && merging.is_none() {
            return gpui::deferred(overlay.child(placement.child(frame.children(solo_content))))
                .into_any_element();
        }
        let close = state.clone();
        let escape = state.clone();
        let outside_panel_bounds = panel_bounds.clone();
        let count_label = |count: usize| format!("{count} {}", if count == 1 { "notice" } else { "notices" });
        let label = count_label(count.max(1));
        let readout = if let Some((previous, started)) = count_change {
            window.request_animation_frame();
            let millis = started.elapsed().as_secs_f32() * 1000.;
            let incoming = crate::theme::bezier(crate::theme::OUT, (millis / 280.).min(1.));
            let outgoing = 1. - crate::dock::css_ease((millis / 160.).min(1.));
            div().relative().whitespace_nowrap()
                .child(div().opacity(incoming).relative().top(px(3. * (1. - incoming))).child(label.clone()))
                .children((outgoing > 0.).then(|| {
                    div().absolute().top_0().right_0().opacity(outgoing).child(count_label(previous))
                }))
        } else {
            div().child(label.clone())
        };
        let toggle = super::action("toggle-notices", "Show notices")
            .relative()
            .left(chip_offset)
            .accessibility_label(format!(
                "{} {label}: {}",
                if open { "Hide" } else { "Show" },
                self.summary
            ))
            .tooltip(if open { "Hide notices" } else { "Show notices" })
            .toggled(open)
            .justify_start()
            .h(px(30.))
            .rounded(px(9.))
            .pl(px(10.))
            .pr(px(11.))
            .bg(p.surface)
            .text_size(self.size)
            .text_color(p.muted)
            .border_1()
            .border_color(p.line)
            .when(count == 0, |toggle| toggle.invisible())
            .child(
                div()
                    .size(px(6.))
                    .flex_none()
                    .rounded_full()
                    .bg(p.appearance.color("--decor").unwrap_or(p.muted)),
            )
            .child(readout)
            .when(open, |toggle| {
                toggle.on_mouse_down_out(move |event, window, cx| {
                    if outside_panel_bounds
                        .get()
                        .is_some_and(|area| area.contains(&event.position))
                    {
                        return;
                    }
                    close.update(cx, |presentation, cx| {
                        presentation.open = false;
                        cx.notify();
                    });
                    window.refresh();
                })
            })
            .on_click(move |_, window, cx| {
                state.update(cx, |presentation, cx| {
                    presentation.open = !presentation.open;
                    if presentation.open {
                        presentation.solo = None;
                        presentation.focus.focus(window, cx);
                    }
                    cx.notify();
                });
                window.refresh();
            });
        let toggle = if !motion {
            toggle.into_any_element()
        } else {
            let size = self.size;
            toggle
                .with_animation(
                    "notice-chip-in",
                    Animation::new(Duration::from_millis(200))
                        .with_easing(|t| crate::theme::bezier(crate::theme::OUT, t)),
                    move |el, progress| {
                        let scale = 0.9 + 0.1 * progress;
                        el.opacity(progress)
                            .h(px(30. * scale))
                            .pl(px(10. * scale))
                            .pr(px(11. * scale))
                            .text_size(size * scale)
                    },
                )
                .into_any_element()
        };
        let frame = frame
            .track_focus(&focus)
            .tab_stop(true)
            .aria_expanded(open)
            .when(open, |frame| {
                frame.capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        escape.update(cx, |presentation, cx| {
                            presentation.open = false;
                            cx.notify();
                        });
                        window.refresh();
                    }
                })
            })
            .child(toggle)
            .children(solo_content)
            .children(merging_content)
            .children(open.then(|| {
                let panel_width = px(620.).min((viewport.width - px(32.)).max(px(0.)));
                let panel_left = (chip_center - panel_width / 2.)
                    .clamp(px(12.), (viewport.width - px(12.) - panel_width).max(px(12.)));
                let frame_left = chip_center - chip_offset - if self.narrow { width } else { width / 2. };
                let panel_top = stack_top + px(38.);
                let height = (viewport.height - composer_height - px(190.))
                    .min(viewport.height - composer_height - container.top() - panel_top - px(12.))
                    .max(px(0.));
                let scroll = window.use_keyed_state("notice-rows-scroll", cx, |_, _| {
                    gpui::ScrollHandle::new()
                }).read(cx).clone();
                let panel = div()
                    .id("notice-panel")
                    .absolute()
                    .left(panel_left - frame_left)
                    .top(px(38.))
                    .flex()
                    .flex_col()
                    .w(panel_width)
                    .block_mouse_except_scroll()
                    .rounded(px(12.))
                    .bg(p.surface)
                    .p(px(4.))
                    .border_1()
                    .border_color(p.line)
                    .child(notice_rows("notice-rows", stacked, height, px(36.), scroll))
                    .child(
                        gpui::canvas(
                            move |bounds, _, _| panel_bounds.set(Some(bounds)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    );
                if motion {
                    panel.with_animation(
                        "notice-panel-in",
                        Animation::new(Duration::from_millis(180))
                            .with_easing(crate::dock::css_out),
                        move |panel, progress| {
                            let remaining = 1. - progress;
                            let inset = panel_width * (0.01 * remaining);
                            panel.opacity(progress)
                                .left(panel_left - frame_left + inset)
                                .top(px(38. - 4. * remaining))
                                .w(panel_width - inset * 2.)
                        },
                    ).into_any_element()
                } else {
                    panel.into_any_element()
                }
            }));
        // Above the large sidebar, like the web's `.hin` z-index.
        gpui::deferred(overlay.child(placement.child(frame))).into_any_element()
    }
}

impl Desktop {
    pub(crate) fn render_plugin_notice(
        &mut self,
        in_panel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let Some((session, tree)) = self
            .store
            .current
            .as_ref()
            .and_then(|id| self.store.plugin_bands.get(id).map(|tree| (id, tree)))
        else {
            self.plugin_notice_open = false;
            return None;
        };
        let open = self.plugin_notice_open;
        let mut summary = String::new();
        plugin_summary(tree, &mut summary);
        let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
        let summary = summary.trim_start_matches('✦').trim();
        let tagged = summary
            .split_once('·')
            .filter(|(tag, _)| tag.trim().chars().count() <= 24);
        let (title, details) = tagged.map_or(("Heads up", summary), |(tag, body)| {
            (tag.trim(), body.trim())
        });
        let label = if open || details.is_empty() {
            title.to_owned()
        } else {
            format!("{title} · {details}")
        };
        let toggle_name = format!("{} {}", if open { "Hide" } else { "Open" }, label);
        let session = session.clone();
        let attach_session = session.clone();
        let attaching = self.plugin_attachment.is_some();
        let p = self.palette;
        let meta = self.text_scale.size(crate::theme::TypeRole::Meta);
        let detail_room = (self.heads_up_room(window) - px(48.)).max(px(0.));
        let attach = self.plugin_notice_button(
            "attach-plugin-notice",
            if attaching { "Attaching…" } else { "Attach to chat" },
            false,
            false,
            cx,
        )
        .disabled(attaching || !self.can_write())
        .on_click(cx.listener(move |app, _, window, cx| {
            if app.is_selected(&attach_session) {
                app.start_plugin_attachment(window, cx);
            }
        }));
        Some(
            div()
                .id("plugin-heads-up")
                .role(gpui::Role::Status)
                .aria_label(label.clone())
                .flex()
                .flex_col()
                .items_start()
                .when(!in_panel, |el| el.self_start().max_w(px(if open { 620. } else { 420. })))
                .when(open || in_panel, |el| el.w_full())
                .rounded(px(10.))
                .when(!in_panel, |el| el.bg(p.surface).shadow(vec![gpui::BoxShadow {
                    color: p.line,
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    offset: gpui::point(px(0.), px(0.)),
                    inset: false,
                }]))
                .when(open && !in_panel, |el| el.p(px(8.)).gap(px(8.)))
                .text_size(self.text_scale.size(crate::theme::TypeRole::Ui))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .min_w_0()
                        .w_full()
                        .when(!open || in_panel, |el| el.min_h(px(36.)).pl(px(12.)).pr(px(5.)))
                        .child(
                            div()
                                .flex_none()
                                .size(px(7.))
                                .rounded_full()
                                .bg(p.appearance.color("--coral-soft").unwrap_or(p.accent)),
                        )
                        .child(
                            div()
                                .when(open || details.is_empty(), |el| el.flex_1())
                                .when(!open && !details.is_empty(), |el| el.flex_none())
                                .min_w_0()
                                .truncate()
                                .text_size(meta)
                                .text_color(p.muted)
                                .child(title.to_owned()),
                        )
                        .when(!open && !details.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.ink)
                                    .child(details.to_owned()),
                            )
                        })
                        .child(
                            div().id("plugin-notice-disclosure").aria_expanded(open).child(
                                self.heads_up_button(
                                    "plugin-notice-toggle",
                                    if open { "Hide" } else { "Open" },
                                    false,
                                    cx,
                                )
                                .text_size(meta)
                                .line_height(meta * 1.5)
                                .font_weight(FontWeight::NORMAL)
                                .accessibility_label(toggle_name)
                                .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if app.is_selected(&session) {
                                        app.plugin_notice_open = !app.plugin_notice_open;
                                        cx.notify();
                                    }
                                },
                                )),
                            ),
                        ),
                )
                .children(
                    open.then(|| self.render_plugin_band(
                        in_panel,
                        tagged.map(|_| title),
                        attach.into_any_element(),
                        window,
                        cx,
                    ))
                    .flatten()
                    .map(|band| {
                        div().id("plugin-notice-scroll").w_full()
                            .when(!in_panel, |body| body.max_h(detail_room).overflow_y_scroll())
                            .child(band)
                    }),
                ),
        )
    }

    fn start_plugin_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        let Some(tree) = self.store.plugin_bands.get(&session) else {
            return;
        };
        let short = plugin_text(tree);
        let Some((button, path)) = plugin_learn_more(tree, &mut Vec::new()) else {
            self.attach_plugin_text(short, window, cx);
            return;
        };
        let Some(press) = &button.press else {
            self.attach_plugin_text(short, window, cx);
            return;
        };
        let request = ClientMessage::UiPress {
            session_id: session,
            key: button
                .props
                .as_ref()
                .and_then(|props| props.get("key"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            plugin: press.plugin.clone(),
            path,
            href: None,
        };
        if self.request(request) {
            let timer = cx.background_executor().timer(Duration::from_secs(60));
            let task = cx.spawn_in(window, async move |weak, cx| {
                timer.await;
                let _ = cx.update(|window, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        if let Some(pending) = app.plugin_attachment.take() {
                            app.attach_plugin_text(pending.short, window, cx);
                        }
                    });
                });
            });
            self.plugin_attachment = Some(PluginAttachment {
                short,
                _timer: task,
            });
            cx.notify();
        }
    }

    pub(crate) fn observe_plugin_attachment(
        &mut self,
        tree: Option<&UiNode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_attachment.is_none()
            || tree.is_some_and(|tree| plugin_learn_more(tree, &mut Vec::new()).is_some())
        {
            return;
        }
        let Some(pending) = self.plugin_attachment.take() else {
            return;
        };
        let more = tree.map(plugin_text).unwrap_or_default();
        let text = if more.is_empty() || more == pending.short {
            pending.short
        } else if more.starts_with(&pending.short) {
            more
        } else {
            format!("{}\n\n{more}", pending.short)
        };
        self.attach_plugin_text(text, window, cx);
    }

    fn attach_plugin_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write() || self.store.current.is_none() {
            self.store.notice = Some("No composer open".into());
        } else if !text.is_empty() {
            self.attach_text(text, window, cx);
        }
        cx.notify();
    }

    pub(super) fn render_notice_controls(
        &self,
        notice: &HeadsUp,
        session: &str,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut controls = Vec::new();
        if let Some(ask) = &notice.ask {
            for (allow, label) in [(false, "Deny"), (true, "Allow")] {
                let ask = ask.clone();
                let notice = notice.id.clone();
                let session = session.to_owned();
                controls.push(
                    self.heads_up_button(
                        (
                            gpui::ElementId::from(label),
                            gpui::SharedString::from(notice.clone()),
                        ),
                        label,
                        allow,
                        cx,
                    )
                    .disabled(
                        !self.can_write()
                            || self.permission_reply_pending(&ask.session_id, &ask.id),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.can_write()
                            && app.is_selected(&session)
                            && app.send_permission_answer(
                                ClientMessage::PermissionAnswer {
                                    session_id: ask.session_id.clone(),
                                    id: ask.id.clone(),
                                    allow,
                                    reply: None,
                                },
                                cx,
                            )
                            && let Some(notices) = app.store.notifications.get_mut(&session)
                        {
                            notices.heads_ups.retain(|item| item.id != notice);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
        }
        if let Some(action) = notice.action.clone() {
            let label = match action.kind {
                HeadsUpActionKind::Review => "Review",
                HeadsUpActionKind::Switch => "Switch",
                HeadsUpActionKind::ForceStop => "Force stop",
                HeadsUpActionKind::Agent => "Open agents",
                HeadsUpActionKind::Link => "Open",
                HeadsUpActionKind::LinkCopy => "Copy",
                _ => return controls,
            };
            let session = session.to_owned();
            controls.push(
                super::action(
                    (
                        gpui::ElementId::from(label),
                        gpui::SharedString::from(notice.id.clone()),
                    ),
                    label,
                )
                .label(label)
                .disabled(action.kind == HeadsUpActionKind::ForceStop && self.stress.is_some())
                .on_click(cx.listener(move |app, _, window, cx| {
                    if !app.is_selected(&session) {
                        return;
                    }
                    match action.kind {
                        HeadsUpActionKind::Review => {
                            if !app.jump_to_conversation_item(&action.target, window, cx) {
                                app.store.notice = Some("The message could not be opened.".into());
                            }
                        }
                        HeadsUpActionKind::Switch => {
                            app.open_session(action.target.clone(), window, cx)
                        }
                        HeadsUpActionKind::ForceStop if app.stress.is_none() => {
                            app.request(ClientMessage::ForceStop {
                                session_id: session.clone(),
                            });
                        }
                        HeadsUpActionKind::Agent => {
                            app.panel = crate::panels::PanelId::Agents;
                        }
                        HeadsUpActionKind::Link => app.show_link_popover(window, cx),
                        // The card names the secret only; the value comes from the link state this client holds.
                        HeadsUpActionKind::LinkCopy => {
                            if let Some(item) = app.current_link_secret(&session, &action.target) {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(item.text.clone()));
                                app.store.notice = Some("Copied".into());
                            } else {
                                app.store.notice = Some("Secret expired".into());
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        controls
    }

    pub(crate) fn render_claim_details(
        &self,
        notice: &HeadsUp,
        session: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let desktop = cx.weak_entity();
        let mut body = div()
            .id("claim-verdicts")
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(10.))
            .pb(px(6.));
        if let Some(closing) = &notice.closing {
            for (index, claim) in closing.items.iter().enumerate() {
                let verdicts = closing.checks.iter().flat_map(|check| {
                    check
                        .verdicts
                        .iter()
                        .filter(move |verdict| verdict.claim as usize == index + 1)
                        .map(|verdict| {
                            let label = if verdict.verdict
                                == crate::protocol::ClaimClosingVerdictVerdict::Resolved
                            {
                                "Resolved"
                            } else {
                                "Still open"
                            };
                            format!("{}: {label}. {}", checker_label(&check.agent), verdict.note)
                        })
                });
                body = body.child(
                    div()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!("{}. {claim}", index + 1)),
                        )
                        .children(verdicts.map(|verdict| div().child(verdict))),
                );
            }
        }
        let checks = notice.checks.as_deref().unwrap_or_default();
        if let Some(claims) = &notice.claims {
            for (index, claim) in claims.iter().enumerate() {
                let verdicts = checks
                    .iter()
                    .flat_map(|check| {
                        check
                            .verdicts
                            .iter()
                            .filter(move |verdict| verdict.claim as usize == index + 1)
                            .map(|verdict| (&check.agent, verdict))
                    })
                    .collect::<Vec<_>>();
                let disagree = verdicts.first().is_some_and(|(_, first)| {
                    verdicts
                        .iter()
                        .skip(1)
                        .any(|(_, verdict)| verdict.verdict != first.verdict)
                });
                body = body.child(
                    div()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!("{}. {claim}", index + 1)),
                        )
                        .children(
                            notice
                                .claim_why
                                .as_ref()
                                .and_then(|why| why.get(index))
                                .cloned()
                                .map(|why| div().child(why)),
                        )
                        .children(disagree.then(|| div().child("Checkers disagree")))
                        .children(verdicts.into_iter().map(|(agent, verdict)| {
                            div().child(format!(
                                "{}: {}. {}",
                                checker_label(agent),
                                verdict_label(&verdict.verdict),
                                verdict.note
                            ))
                        })),
                );
            }
            let mut agents = notice
                .claim_checkers
                .as_ref()
                .map(|checkers| {
                    checkers
                        .iter()
                        .map(|check| {
                            let provider = match &check.provider {
                                Provider::Claude => "claude",
                                Provider::Codex => "codex",
                                Provider::Opencode => "opencode",
                                Provider::Unknown(provider) => provider.as_str(),
                            };
                            format!("{provider}:{}", check.model)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| vec!["haiku".into()]);
            if notice.claim_checkers.is_none() && notice.codex_ready == Some(true) {
                agents.push("codex".into());
            }
            let running = checks
                .iter()
                .any(|check| check.status == ClaimCheckStatus::Running);
            let button = if running {
                "Checking…"
            } else if checks.is_empty() {
                "Confirm"
            } else {
                "Check again"
            };
            let picked = DISABLED_CHECKERS.with_borrow(|off| {
                agents
                    .iter()
                    .filter(|agent| !off.contains(agent))
                    .cloned()
                    .collect::<Vec<_>>()
            });
            let corrections = claims
                .iter()
                .enumerate()
                .filter_map(|(index, claim)| {
                    let verdicts = checks
                        .iter()
                        .flat_map(|check| {
                            check
                                .verdicts
                                .iter()
                                .filter(move |verdict| verdict.claim as usize == index + 1)
                                .map(move |verdict| (&check.agent, verdict))
                        })
                        .collect::<Vec<_>>();
                    if verdicts
                        .iter()
                        .any(|(_, verdict)| verdict.verdict == ClaimVerdictVerdict::Confirmed)
                        || !verdicts.iter().any(|(_, verdict)| {
                            matches!(
                                verdict.verdict,
                                ClaimVerdictVerdict::Wrong | ClaimVerdictVerdict::Partial,
                            )
                        })
                    {
                        return None;
                    }
                    let mut text = format!("- {claim}");
                    for (agent, verdict) in verdicts {
                        use std::fmt::Write as _;
                        let _ = write!(
                            text,
                            "\n  {}: {}. {}",
                            checker_label(agent),
                            verdict_label(&verdict.verdict),
                            verdict.note
                        );
                    }
                    Some(text)
                })
                .collect::<Vec<_>>();
            let app = desktop.clone();
            let session = session.to_owned();
            let id = notice.id.clone();
            let buttons = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.))
                .children(agents.into_iter().map(|agent| {
                    let label = checker_label(&agent);
                    let selected = picked.contains(&agent);
                    super::action(gpui::SharedString::from(agent.clone()), "Claims checker")
                        .label(label)
                        .toggled(selected)
                        .disabled(running)
                        .on_click(move |_, window, _| {
                            DISABLED_CHECKERS.with_borrow_mut(|off| {
                                if let Some(index) = off.iter().position(|check| check == &agent) {
                                    off.remove(index);
                                } else {
                                    off.push(agent.clone());
                                    if off.len() > 32 {
                                        off.remove(0);
                                    }
                                }
                                if let Some(path) = checker_preferences()
                                    && let Some(folder) = path.parent()
                                    && std::fs::create_dir_all(folder).is_ok()
                                {
                                    let _ = crate::composer::DraftPersistence::replace(&path, off);
                                }
                            });
                            window.refresh();
                        })
                }));
            let send = (!running && notice.r#final != Some(true) && !corrections.is_empty()).then(|| {
                let desktop = desktop.clone();
                let session = session.clone();
                let id = id.clone();
                let text = format!(
                    "Checkers read local evidence and found these claims from an earlier reply wrong or only partly supported. Review the verdicts and correct the parts that need it, with evidence (path:line, command output):\n{}",
                    corrections.join("\n"),
                );
                super::action("send-corrections", "Send to Claude")
                    .primary()
                    .label("Send to Claude")
                    .on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            if !app.can_write() || !app.is_selected(&session)
                                || !app.send_recovered_prompt(session.clone(), text.clone(),
                                    vec![], vec![], vec![], window, cx)
                            {
                                return false;
                            }
                            app.request(ClientMessage::Dismiss { session_id: session.clone(), id: id.clone() });
                            if let Some(notices) = app.store.notifications.get_mut(&session) {
                                notices.heads_ups.retain(|notice| notice.id != id);
                            }
                            cx.notify();
                            true
                        });
                    })
            });
            body = body.child(
                buttons
                    .child(
                        super::action("verify-claims", button)
                            .label(button)
                            .disabled(running || picked.is_empty())
                            .on_click(move |_, _, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    if app.is_selected(&session) && app.can_write() {
                                        app.request(ClientMessage::ClaimsVerify {
                                            session_id: session.clone(),
                                            agents: picked.clone(),
                                            claim_id: Some(id.clone()),
                                        });
                                        cx.notify();
                                    }
                                });
                            }),
                    )
                    .children(send),
            );
        }
        body = body.children(checks.iter().filter_map(|check| {
            let error = check.error.as_ref()?;
            Some(div().child(format!(
                "{} could not check: {error}",
                checker_label(&check.agent)
            )))
        }));
        body.into_any_element()
    }
}

fn plugin_summary(node: &UiNode, summary: &mut String) {
    match node {
        UiNode::Text(text) if text.trim() != "✦" => {
            summary.push(' ');
            summary.push_str(text.trim());
        }
        UiNode::Element(element) => match element.r#type.as_str() {
            "Markdown" => {
                if let Some(text) = element
                    .props
                    .as_ref()
                    .and_then(|props| props.get("text"))
                    .and_then(serde_json::Value::as_str)
                {
                    summary.push(' ');
                    summary.push_str(text);
                }
            }
            "Button" | "Svg" | "Code" => {}
            _ => {
                for child in element.children.iter().flatten() {
                    plugin_summary(child, summary);
                }
            }
        },
        _ => {}
    }
}

fn plugin_text(node: &UiNode) -> String {
    fn collect(node: &UiNode) -> String {
        match node {
            UiNode::Text(text) if text.trim() != "✦" => text.clone(),
            UiNode::Element(element) => {
                let prop = |name: &str| element.props.as_ref()?.get(name)?.as_str();
                match element.r#type.as_str() {
                    "Markdown" => prop("text").unwrap_or_default().trim().to_owned(),
                    "Code" => prop("source")
                        .map(|source| format!("```\n{source}\n```"))
                        .unwrap_or_default(),
                    "Button" | "Svg" => String::new(),
                    _ => {
                        let parts = element
                            .children
                            .iter()
                            .flatten()
                            .map(collect)
                            .collect::<Vec<_>>();
                        if prop("flexDirection") == Some("column") {
                            parts
                                .iter()
                                .map(|part| part.trim())
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                                .join("\n\n")
                        } else {
                            parts.concat()
                        }
                    }
                }
            }
            _ => String::new(),
        }
    }
    let source = collect(node);
    source
        .trim()
        .split_once('·')
        .filter(|(tag, _)| !tag.trim().contains('\n') && tag.trim().chars().count() <= 24)
        .map_or(source.trim(), |(_, rest)| rest.trim())
        .to_owned()
}

fn plugin_learn_more<'a>(
    node: &'a UiNode,
    path: &mut Vec<f64>,
) -> Option<(&'a UiElement, Vec<f64>)> {
    let UiNode::Element(element) = node else {
        return None;
    };
    if element.r#type == "Button" {
        let mut label = element
            .props
            .as_ref()
            .and_then(|props| props.get("label"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        for child in element.children.iter().flatten() {
            plugin_summary(child, &mut label);
        }
        return label
            .to_lowercase()
            .contains("learn more")
            .then(|| (element, path.clone()));
    }
    for (index, child) in element.children.iter().flatten().enumerate() {
        path.push(index as f64);
        let found = plugin_learn_more(child, path);
        path.pop();
        if found.is_some() {
            return found;
        }
    }
    None
}

fn verdict_label(verdict: &ClaimVerdictVerdict) -> &'static str {
    match verdict {
        ClaimVerdictVerdict::Confirmed => "Confirmed",
        ClaimVerdictVerdict::Partial => "Partly right",
        ClaimVerdictVerdict::Wrong => "Wrong",
        ClaimVerdictVerdict::External => "Can't check here",
        _ => "Unclear",
    }
}

fn checker_label(agent: &str) -> String {
    match agent.split_once(':') {
        Some(("claude", model)) => format!("Claude · {model}"),
        Some(("codex", model)) => format!("Codex · {model}"),
        Some(("opencode", model)) => format!("OpenCode · {model}"),
        _ if agent == "haiku" => "Haiku".into(),
        _ => "Codex".into(),
    }
}
