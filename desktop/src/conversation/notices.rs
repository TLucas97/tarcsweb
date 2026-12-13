use crate::i18n::{tr, trf};
use crate::{
    protocol::{
        ClaimCheckStatus, ClaimVerdictVerdict, ClientMessage, HeadsUp, HeadsUpActionKind, Provider,
        UiElement, UiNode,
    },
    shell::Desktop,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, Role, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{Disableable as _, button::{ButtonCustomVariant, ButtonVariants as _}};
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
    surface_size: Rc<Cell<Option<gpui::Size<gpui::Pixels>>>>,
    transition: Option<(gpui::Size<gpui::Pixels>, Instant)>,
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

impl NoticePresentation {
    fn set_open(&mut self, open: bool) {
        self.open = open;
        self.transition = self.surface_size.get().map(|size| (size, Instant::now()));
        if open {
            self.solo = None;
            self.merging = None;
        }
    }
}

// Kept per session outside the element tree: the stack unmounts while it has nothing to show, and keyed state would
// drop the measured column and the seen ids with it.
#[derive(Default)]
struct NoticeStates(std::collections::HashMap<gpui::SharedString, (gpui::Entity<gpui::Bounds<gpui::Pixels>>, gpui::Entity<NoticePresentation>)>);

impl gpui::Global for NoticeStates {}

fn session_state(
    session: &gpui::SharedString,
    cx: &mut App,
) -> (gpui::Entity<gpui::Bounds<gpui::Pixels>>, gpui::Entity<NoticePresentation>) {
    if let Some(state) = cx.try_global::<NoticeStates>().and_then(|states| states.0.get(session)) {
        return state.clone();
    }
    let origin = cx.new(|_| gpui::Bounds::default());
    let presentation = cx.new(|cx| NoticePresentation {
        open: false,
        focus: cx.focus_handle(),
        surface_size: Rc::default(),
        transition: None,
        seen: HashSet::new(),
        solo: None,
        solo_focus: cx.focus_handle(),
        solo_hovered: false,
        merging: None,
        count: 0,
        count_change: None,
        started: None,
        redraw: None,
    });
    let states = &mut cx.default_global::<NoticeStates>().0;
    // One entry per session seen this run; a long run drops them all rather than grow.
    if states.len() >= 64 {
        states.clear();
    }
    states.insert(session.clone(), (origin.clone(), presentation.clone()));
    (origin, presentation)
}

// The notice and the transcript share a column, even when the notice is narrower.
fn measure_origin(origin: gpui::Entity<gpui::Bounds<gpui::Pixels>>) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, cx| {
            let bounds = gpui::Bounds::new(bounds.origin, gpui::size(bounds.size.width, px(0.)));
            if *origin.read(cx) != bounds {
                origin.update(cx, |value, _| *value = bounds);
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for NoticeStack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const SOLO_DURATION: Duration = Duration::from_secs(10);
        let p = self.palette;
        let (origin, state) = session_state(&self.session, cx);
        let container = *origin.read(cx);
        if container.size.width <= px(0.) {
            return div().relative().h(px(48.)).w_full().flex_none().child(measure_origin(origin)).into_any_element();
        }
        let container_left = container.left();
        let viewport = window.viewport_size();
        let desktop = window.root::<gpui_component::Root>().flatten()
            .and_then(|root| root.read(cx).view().clone().downcast::<Desktop>().ok());
        let stack_top = px(if self.below_history { 38. } else { 10. });
        let stack_top = desktop
            .as_ref()
            .and_then(|desktop| desktop.read(cx).connection_notice_bottom(viewport.width))
            .map_or(stack_top, |bottom| stack_top.max(bottom + px(6.) - container.top()));
        let right = (viewport.width - px(12.)).max(px(12.));
        let (left, width) = if self.narrow {
            let width = px(620.).min(right - px(12.));
            (right - width, width)
        } else {
            let center = container_left + px(16.) + (container.size.width - px(80.)) / 2.;
            let center = window.pixel_snap(center.clamp(px(12.), right));
            let width = px(620.).min((center - px(12.)).min(right - center) * 2.);
            (center - width / 2., width)
        };
        let composer_height = desktop.as_ref().map_or(px(54.), |desktop| {
            desktop.read(cx).composer_triggers.layout_height()
        });
        let motion = window.is_visible() && !cx.reduce_motion()
            && !desktop.is_some_and(|desktop| desktop.read(cx).lite_mode());
        let visible = window.is_visible();
        let (open, focus, surface_size, transition, solo, solo_focus, merging, count, count_change) = state.update(cx, |presentation, cx| {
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
            // A notice hidden for a while (its permission row on screen) is not new when it comes back.
            if presentation.seen.len() > 256 {
                presentation.seen.clear();
            }
            presentation.seen.extend(self.content.iter().map(|(id, _)| id.clone()));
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
            if !motion || presentation.transition.is_some_and(|(_, start)| {
                now.duration_since(start) >= Duration::from_millis(180)
            }) {
                presentation.transition = None;
            }
            (
                presentation.open,
                presentation.focus.clone(),
                presentation.surface_size.clone(),
                presentation.transition,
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
                        .max_w(px(420.).min(width))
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
                        .max_w(px(420.).min(width))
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
            .left(left - container_left)
            .w(width)
            .text_size(self.size)
            .text_color(p.muted)
            .role(Role::Status)
            .aria_label(self.summary.clone())
            .flex()
            .flex_col()
            .when(self.narrow, |frame| frame.items_end())
            .when(!self.narrow, |frame| frame.items_center())
            .gap(px(6.));
        let content = if open {
            let room = (viewport.height - composer_height - container.top() - stack_top - px(190.))
                .max(px(44.));
            let scroll = window.use_keyed_state("notice-rows-scroll", cx, |_, _| {
                gpui::ScrollHandle::new()
            }).read(cx).clone();
            let rows = stacked.into_iter().map(|row| {
                // The dismiss control already insets its glyph inside the button.
                div().size_full().pl(px(14.)).pr(px(6.)).flex().items_center()
                    .child(div().w_full().min_w_0().child(row))
                    .into_any_element()
            }).collect();
            let close = move |window: &mut Window, cx: &mut App| {
                state.update(cx, |presentation, cx| {
                    presentation.set_open(false);
                    cx.notify();
                });
                window.refresh();
            };
            let outside = close.clone();
            let escape = close.clone();
            Some(div()
                .id("notice-panel")
                .role(Role::Group)
                .aria_expanded(true)
                .track_focus(&focus)
                .tab_stop(true)
                .w(width)
                .cursor_pointer()
                .block_mouse_except_scroll()
                .on_mouse_down_out(move |_, window, cx| outside(window, cx))
                .on_click(move |_, window, cx| close(window, cx))
                .capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        escape(window, cx);
                    }
                })
                .child(notice_rows("notice-rows", rows, room, px(44.), scroll))
                .into_any_element())
        } else if count > 0 {
            let count_label = |n: usize| trf(if n == 1 { "{n} notice" } else { "{n} notices" }, &[("n", &n)]);
            let label = count_label(count);
            let readout = if let Some((previous, started)) = count_change {
                window.request_animation_frame();
                let millis = started.elapsed().as_secs_f32() * 1000.;
                let incoming = crate::theme::bezier(crate::theme::OUT, (millis / 280.).min(1.));
                let outgoing = 1. - crate::dock::css_ease((millis / 160.).min(1.));
                div().relative().whitespace_nowrap()
                    .child(div().opacity(incoming).child(label.clone()))
                    .children((outgoing > 0.).then(|| {
                        div().absolute().top_0().right_0().opacity(outgoing).child(count_label(previous))
                    }))
            } else {
                div().child(label.clone())
            };
            Some(super::action("toggle-notices", "Show notices")
                .custom(ButtonCustomVariant::new(cx).foreground(p.muted))
                .accessibility_label(format!("{} {label}: {}", tr("Show"), self.summary))
                .tooltip(tr("Show notices"))
                .justify_start()
                .h(px(30.))
                .px(px(10.))
                .rounded(px(9.))
                .text_size(self.size)
                .text_color(p.muted)
                .child(div().size(px(6.)).flex_none().rounded_full()
                    .bg(p.appearance.color("--decor").unwrap_or(p.muted)))
                .child(readout)
                .on_click(move |_, window, cx| {
                    state.update(cx, |presentation, cx| {
                        presentation.set_open(true);
                        presentation.focus.focus(window, cx);
                        cx.notify();
                    });
                    window.refresh();
                })
                .into_any_element())
        } else {
            None
        };
        let surface = content.map(|content| {
            let narrow = self.narrow;
            let progress = transition.map_or(1., |(_, start)| {
                window.request_animation_frame();
                crate::dock::css_out((start.elapsed().as_secs_f32() / 0.18).min(1.))
            });
            let from = transition.map(|(size, _)| size);
            let backdrop = gpui::canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    // Scale the painted surface around its anchor while the row keeps its final layout.
                    let size = from.map_or(bounds.size, |from| gpui::size(
                        from.width + (bounds.size.width - from.width) * progress,
                        from.height + (bounds.size.height - from.height) * progress,
                    ));
                    surface_size.set(Some(size));
                    let x = if narrow { bounds.right() - size.width } else { bounds.center().x - size.width / 2. };
                    let area = gpui::Bounds::new(gpui::point(x, bounds.top()), size);
                    window.paint_quad(gpui::quad(area, px(9.), p.surface, px(1.), p.line, gpui::BorderStyle::Solid));
                },
            ).absolute().inset_0();
            let opacity = if let Some(from) = from.filter(|_| open) {
                // Reveal the row once the painted edges clear its horizontal inset.
                let inset = if narrow { 8. } else { 16. };
                let remaining = f32::from(width - from.width).max(inset) * (1. - progress);
                (1. - remaining / inset).max(0.)
            } else {
                progress
            };
            div().min_h(from.map_or(px(0.), |size| size.height))
                .child(div().relative().child(backdrop).child(div().opacity(opacity).child(content)))
        });
        let frame = frame.children(surface).children(solo_content).children(merging_content);
        div().relative().flex_none().w_full().pt(stack_top).pb(px(8.))
            .child(measure_origin(origin))
            .child(gpui::deferred(frame))
            .into_any_element()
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
        let (title, details) = tagged.map_or((tr("Heads up"), summary), |(tag, body)| {
            (tag.trim(), body.trim())
        });
        let label = if open || details.is_empty() {
            title.to_owned()
        } else {
            format!("{title} · {details}")
        };
        let toggle_name = format!("{} {}", tr(if open { "Hide" } else { "Open" }), label);
        let session = session.clone();
        let attach_session = session.clone();
        let attaching = self.plugin_attachment.is_some();
        let p = self.palette;
        let meta = self.text_scale.size(crate::theme::TypeRole::Meta);
        let detail_room = (self.heads_up_room(window) - px(48.)).max(px(0.));
        let attach = self.plugin_notice_button(
            "attach-plugin-notice",
            if attaching { tr("Attaching…") } else { tr("Attach to chat") },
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
                                    tr(if open { "Hide" } else { "Open" }),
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
            self.store.notice = Some(tr("No composer open").into());
        } else if !text.is_empty() {
            self.attach_text(text, window, cx);
            self.dismiss_plugin_notice();
        }
        cx.notify();
    }

    /// Once attached, the notice has done its job: press its own Dismiss, as the user would.
    fn dismiss_plugin_notice(&mut self) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        let Some(request) = self.store.plugin_bands.get(&session).and_then(|tree| {
            let (button, path) = plugin_button(tree, &mut Vec::new(), &["dismiss", &tr("Dismiss").to_lowercase()])?;
            let press = button.press.as_ref()?;
            Some(ClientMessage::UiPress {
                session_id: session.clone(),
                key: button.props.as_ref().and_then(|props| props.get("key"))
                    .and_then(serde_json::Value::as_str).map(str::to_owned),
                plugin: press.plugin.clone(),
                path,
                href: None,
            })
        }) else {
            return;
        };
        if self.request(request) {
            self.plugin_notice_open = false;
        }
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
                HeadsUpActionKind::Review => tr("Review"),
                HeadsUpActionKind::Switch => tr("Switch"),
                HeadsUpActionKind::ForceStop => tr("Force stop"),
                HeadsUpActionKind::Agent => tr("Open agents"),
                HeadsUpActionKind::Link => tr("Open"),
                HeadsUpActionKind::LinkCopy => tr("Copy"),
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
                                app.store.notice = Some(tr("The message could not be opened.").into());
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
                        // Older servers' per-secret card; the value comes from link-reveal.
                        HeadsUpActionKind::LinkCopy => {
                            app.reveal_link_secret(&session, &action.target, crate::dock::LinkReveal::Notice, cx)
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
                                tr("Resolved")
                            } else {
                                tr("Still open")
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
                        .children(disagree.then(|| div().child(tr("Checkers disagree"))))
                        .children(verdicts.into_iter().map(|(agent, verdict)| {
                            div().child(format!(
                                "{}: {}. {}",
                                checker_label(agent),
                                tr(verdict_label(&verdict.verdict)),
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
                tr("Checking…")
            } else if checks.is_empty() {
                tr("Confirm")
            } else {
                tr("Check again")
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
                    super::action(gpui::SharedString::from(agent.clone()), tr("Claims checker"))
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
                    .label(tr("Send to Claude"))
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
            Some(div().child(trf(
                "{checker} could not check: {error}",
                &[("checker", &checker_label(&check.agent)), ("error", error)],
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

fn plugin_learn_more<'a>(node: &'a UiNode, path: &mut Vec<f64>) -> Option<(&'a UiElement, Vec<f64>)> {
    // Plugins label it in English whatever the app's language (web: /learn more/i).
    plugin_button(node, path, &["learn more", tr("learn more")])
}

/// The notice's first button whose label or role contains one of `words` (lowercase), with its path in the tree.
fn plugin_button<'a>(node: &'a UiNode, path: &mut Vec<f64>, words: &[&str]) -> Option<(&'a UiElement, Vec<f64>)> {
    let UiNode::Element(element) = node else {
        return None;
    };
    if element.r#type == "Button" {
        let prop = |key| element.props.as_ref().and_then(|props| props.get(key)).and_then(serde_json::Value::as_str);
        let mut label = prop("label").unwrap_or_default().to_owned();
        for child in element.children.iter().flatten() {
            plugin_summary(child, &mut label);
        }
        let label = label.to_lowercase();
        let role = prop("role").unwrap_or_default();
        return words.iter().any(|word| label.contains(word) || role == *word).then(|| (element, path.clone()));
    }
    for (index, child) in element.children.iter().flatten().enumerate() {
        path.push(index as f64);
        let found = plugin_button(child, path, words);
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
