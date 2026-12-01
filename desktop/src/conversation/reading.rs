use crate::shell::{CloseConversationFind, Desktop, ToggleReading};
use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, Pixels, Point, Role,
    SharedString, StatefulInteractiveElement, Styled, Task, Window, div, point, px,
};
use gpui_component::{WindowExt as _, text::TextView};
use std::{cell::Cell, rc::Rc, time::Duration};

pub(crate) struct ConversationReading {
    row: Option<SharedString>,
    word: usize,
    wpm: u64,
    finished: bool,
    full_screen: bool,
    lens: bool,
    lens_down: Rc<Cell<Option<Point<Pixels>>>>,
    lens_click: Rc<Cell<Option<Point<Pixels>>>>,
    focus: Option<FocusHandle>,
    playback: Option<Task<()>>,
}

impl Default for ConversationReading {
    fn default() -> Self {
        Self {
            row: None,
            word: 0,
            wpm: 240,
            finished: false,
            full_screen: false,
            lens: false,
            lens_down: Rc::default(),
            lens_click: Rc::default(),
            focus: None,
            playback: None,
        }
    }
}

impl Desktop {
    pub(crate) fn stop_conversation_reading(&mut self) {
        self.conversation_reading.row = None;
        self.conversation_reading.playback = None;
        self.conversation_reading.focus = None;
        self.conversation_reading.full_screen = false;
        self.conversation_reading.lens = false;
        self.conversation_reading.lens_down.set(None);
        self.conversation_reading.lens_click.set(None);
    }

    pub(super) fn reading_chip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.conversation_reading.lens {
            return None;
        }
        let p = self.palette;
        Some(
            div()
                .id("reading-lens")
                .role(Role::Status)
                .flex()
                .h(px(32.))
                .items_center()
                .gap(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.line)
                .bg(p.surface)
                .pl(px(12.))
                .pr(px(3.))
                .text_size(self.text_scale.size(crate::theme::TypeRole::Ui))
                .text_color(p.muted)
                .child(div().size(px(7.)).rounded_full().bg(p.accent))
                .child("Reading lens")
                .child(
                    super::action("dismiss-reading-lens", "Turn off reading lens")
                        .icon(crate::dock::path_icon(12, "M3 3l6 6m0-6L3 9"))
                        .size(px(26.))
                        .rounded(px(7.))
                        .tooltip("Turn off (Esc or middle-click)")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.close_reading_lens(cx);
                        })),
                )
                .relative()
                .child(self.protect_lens_click())
                .into_any_element(),
        )
    }

    pub(super) fn reading_lens_active(&self) -> bool {
        self.conversation_reading.lens
    }

    pub(super) fn toggle_reading_lens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversation_reading.lens {
            self.close_reading_lens(cx);
        } else {
            self.conversation_reading.lens = true;
            self.conversation_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn close_reading_lens(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.conversation_reading.lens) {
            self.conversation_reading.lens_click.set(None);
            cx.notify();
        }
    }

    pub(super) fn protect_lens_click(&self) -> impl IntoElement + use<> {
        let click = self.conversation_reading.lens_click.clone();
        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
            let bounds = bounds.intersect(&window.content_mask().bounds);
            let click = click.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                    && bounds.contains(&event.position)
                {
                    click.set(Some(event.position));
                }
            });
        }).absolute().inset_0()
    }

    pub(super) fn dismiss_lens_on_outside_click(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let down = self.conversation_reading.lens_down.clone();
        let click = self.conversation_reading.lens_click.clone();
        let desktop = cx.weak_entity();
        gpui::canvas(|_, _, _| (), move |_, _, window, _| {
            let start = down.clone();
            let protected = click.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    protected.set(None);
                    start.set((!window.has_active_dialog(cx)).then_some(event.position));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                if let Some(start) = down.take()
                    && (start.x - event.position.x).abs() < px(4.)
                    && (start.y - event.position.y).abs() < px(4.)
                {
                    let position = event.position;
                    let click = click.clone();
                    let desktop = desktop.clone();
                    window.defer(cx, move |window, cx| {
                        if click.get() != Some(position) && !window.has_active_dialog(cx) {
                            let _ = desktop.update(cx, |app, cx| app.close_reading_lens(cx));
                        }
                    });
                }
            });
        }).absolute().inset_0()
    }

    pub(super) fn reader_mark(&self, id: &str) -> Option<super::find::TextMark> {
        let reading = &self.conversation_reading;
        (!reading.full_screen && reading.row.as_deref() == Some(id))
            .then_some(super::find::TextMark::Read { word: reading.word })
    }

    pub(super) fn finish_reading(&mut self, id: &str, word: usize, cx: &mut Context<Self>) {
        let reading = &mut self.conversation_reading;
        if reading.row.as_deref() == Some(id) && reading.word == word {
            reading.playback = None;
            reading.finished = true;
            cx.notify();
        }
    }

    fn play_reading(&mut self, window: &Window, cx: &mut Context<Self>) {
        let reading = &mut self.conversation_reading;
        if reading.playback.take().is_some() {
            cx.notify();
            return;
        }
        if reading.finished {
            reading.word = 0;
            reading.finished = false;
        }
        self.list.pause_following_tail();
        let interval = Duration::from_millis(60_000 / reading.wpm);
        reading.playback = Some(cx.spawn_in(window, async move |app, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let more = app
                    .update_in(cx, |app, window, cx| {
                        if !app.conversation_reading.full_screen
                            && app
                                .conversation_reading
                                .row
                                .as_ref()
                                .and_then(|id| app.store.active.transcript.reveal_index(id))
                                .is_none_or(|row| {
                                    app.list.item_is_above_viewport(row) == Some(true)
                                        || app.list.item_is_below_viewport(row) == Some(true)
                                })
                        {
                            app.stop_conversation_reading();
                            cx.notify();
                            return false;
                        }
                        if window.is_window_active()
                            && (app.conversation_reading.full_screen
                                || !window.has_active_dialog(cx))
                        {
                            app.conversation_reading.word += 1;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn reading_toolbar(
        &self,
        id: SharedString,
        source: SharedString,
        entity: &Entity<Self>,
    ) -> AnyElement {
        self.reading_controls(id, source, entity, false)
    }

    fn reading_controls(
        &self,
        id: SharedString,
        source: SharedString,
        entity: &Entity<Self>,
        full_screen: bool,
    ) -> AnyElement {
        if self.conversation_reading.row.as_ref() != Some(&id)
            || self.conversation_reading.full_screen != full_screen
        {
            let app = entity.downgrade();
            return super::reply_action_style(
                super::action("guided-read", "Guided reading here"),
                self.palette,
            )
                .gap(px(5.))
                .child(div().text_size(px(10.)).child("▸"))
                .child("Read")
                .w(px(56.))
                .h(px(22.))
                .px_0()
                .tooltip("Guided reading here")
                .on_click(move |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.close_conversation_find(window, cx);
                        app.stop_conversation_reading();
                        app.conversation_reading.row = Some(id.clone());
                        app.conversation_reading.word = 0;
                        app.conversation_reading.finished = false;
                        let focus = cx.focus_handle();
                        focus.focus(window, cx);
                        app.conversation_reading.focus = Some(focus);
                        app.play_reading(window, cx);
                    });
                })
                .into_any_element();
        }
        let speed = self.conversation_reading.wpm;
        let play = if self.conversation_reading.finished {
            "Read again"
        } else if self.conversation_reading.playback.is_some() {
            "Pause"
        } else {
            "Play"
        };
        let app = entity.downgrade();
        let close = app.clone();
        let play_app = app.clone();
        let keys = app.clone();
        let continue_reading = app.clone();
        let buttons = div()
            .id("reading-toolbar")
            .role(Role::Toolbar)
            .aria_label("Guided reading")
            .key_context("ConversationReader")
            .track_focus(
                self.conversation_reading
                    .focus
                    .as_ref()
                    .expect("active reading has focus"),
            )
            .on_action(move |_: &ToggleReading, window, cx: &mut App| {
                let _ = keys.update(cx, |app, cx| app.play_reading(window, cx));
            })
            .on_action(move |_: &CloseConversationFind, window, cx: &mut App| {
                let _ = close.update(cx, |app, cx| {
                    app.stop_conversation_reading();
                    if full_screen {
                        window.close_dialog(cx);
                    } else {
                        app.conversation_focus.focus(window, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                });
            })
            .flex()
            .items_center()
            .gap(px(3.))
            .child(
                super::action("reading-play", play)
                    .label(play)
                    .tooltip(format!("{play} (Space)"))
                    .on_click(move |_, window, cx| {
                        let _ = play_app.update(cx, |app, cx| app.play_reading(window, cx));
                    }),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(self.palette.muted)
                    .child(format!("{speed} wpm")),
            );
        let buttons = [(false, "Slower", "−"), (true, "Faster", "+")]
            .into_iter()
            .fold(buttons, |element, (faster, title, label)| {
                let app = app.clone();
                element.child(
                    super::action(title, title)
                        .label(label)
                        .tooltip(title)
                        .on_click(move |_, window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                let reading = &mut app.conversation_reading;
                                reading.wpm = if faster {
                                    (reading.wpm + 20).min(1000)
                                } else {
                                    reading.wpm.saturating_sub(20).max(60)
                                };
                                if reading.playback.take().is_some() {
                                    app.play_reading(window, cx);
                                }
                                cx.notify();
                            });
                        }),
                )
            });
        buttons
            .children((!full_screen).then(|| {
                super::action("reading-full", "Continue full screen")
                    .label("Full screen")
                    .on_click(move |_, window, cx| {
                        let _ = continue_reading.update(cx, |app, cx| {
                            app.expand_reading(source.clone(), window, cx);
                        });
                    })
            }))
            .child(
                super::action("reading-stop", "Stop reading")
                    .label("Stop reading")
                    .tooltip("Stop reading (Esc)")
                    .on_click(move |_, window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            app.stop_conversation_reading();
                            if full_screen {
                                window.close_dialog(cx);
                            } else {
                                app.conversation_focus.focus(window, cx);
                            }
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    fn expand_reading(
        &mut self,
        source: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.conversation_reading.row.clone() else {
            return;
        };
        self.conversation_reading.full_screen = true;
        let focus = cx.focus_handle();
        self.conversation_reading.focus = Some(focus.clone());
        let desktop = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let Some(entity) = desktop.upgrade() else {
                return dialog;
            };
            let app = entity.read(cx);
            let word = app.conversation_reading.word;
            let palette = app.palette;
            let scale = app.text_scale.multiplier();
            let toolbar = app.reading_controls(row.clone(), source.clone(), &entity, true);
            let close = desktop.clone();
            let reader = super::find::MessageText {
                tint_source: Vec::new(),
                stretch_opened: None,
                source: source.clone(),
                mark: Some(super::find::TextMark::Read { word }),
                raw_find_share: None,
                desktop: desktop.clone(),
                row: row.clone(),
                hang: px(0.),
                view: move |view: TextView, _: &App, _: &gpui_component::text::RenderedText| {
                    super::markdown::style_markdown(view, false, palette, scale).scrollable(true)
                },
            };
            dialog
                .title("Assistant reply")
                .width(px(1000.))
                .on_close(move |_, window, cx| {
                    let _ = close.update(cx, |app, cx| {
                        app.stop_conversation_reading();
                        app.conversation_focus.focus(window, cx);
                        cx.notify();
                    });
                })
                .child(
                    div().flex().flex_col().gap(px(8.)).child(toolbar).child(
                        div()
                            .h((window.viewport_size().height - px(190.)).max(px(120.)))
                            .child(reader),
                    ),
                )
        });
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        cx.notify();
    }

    pub(super) fn reveal_reading_line(&self, id: &str, bounds: Bounds<Pixels>) {
        if self.conversation_reading.full_screen
            || self.conversation_reading.row.as_deref() != Some(id)
        {
            return;
        }
        let viewport = self.list.viewport_bounds();
        let relative = bounds.center().y - viewport.top();
        if relative >= viewport.size.height * 0.38 && relative <= viewport.size.height * 0.62 {
            return;
        }
        let delta = relative - viewport.size.height * 0.5;
        let old = self.list.scroll_px_offset_for_scrollbar().y;
        let end = self.list.max_offset_for_scrollbar().y;
        self.list
            .set_offset_from_scrollbar(point(px(0.), (old - delta).clamp(-end, px(0.))));
    }

    // As the web's Find: a current match under the 72 px top fade or near the bottom moves to 35% of the view.
    pub(super) fn reveal_find_line(&mut self, id: &str, bounds: Bounds<Pixels>) -> bool {
        if self.conversation_find.block_reveal.is_some() || !matches!(
            self.conversation_find.text_mark(id),
            Some(super::find::TextMark::Find { selected: Some(_), .. })
        ) || !self.conversation_find.park(bounds)
        {
            return false;
        }
        self.park_find_bounds(bounds)
    }

    pub(super) fn park_find_bounds(&mut self, bounds: Bounds<Pixels>) -> bool {
        let viewport = self.list.viewport_bounds();
        if bounds.top() >= viewport.top() + px(90.) && bounds.bottom() <= viewport.bottom() - px(40.) {
            return false;
        }
        let delta = bounds.top() - viewport.top() - viewport.size.height * 0.35;
        let old = self.list.scroll_px_offset_for_scrollbar().y;
        let end = self.list.max_offset_for_scrollbar().y;
        self.list
            .set_offset_from_scrollbar(point(px(0.), (old - delta).clamp(-end, px(0.))));
        true
    }
}

// The web's `.say` shrinks to its widest block and floats Read at that edge. None keeps the column edge.
pub(super) fn reply_content_width(source: &str, scale: f32, window: &mut Window) -> Option<Pixels> {
    let body = window.text_style().font();
    let mono = gpui::font(crate::theme::CODE_FONT);
    let size = 18. * scale;
    let measure = |text: &str, font: &gpui::Font, bold: bool, size: f32| {
        if text.is_empty() {
            return 0.;
        }
        let mut font = font.clone();
        if bold {
            font.weight = gpui::FontWeight::BOLD;
        }
        let run = gpui::TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None).width;
        f32::from(width)
    };
    let mut inline = |text: &str, size: f32, heading: bool| {
        let (mut width, mut plain, mut bold) = (0., String::new(), heading);
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => plain.extend(chars.next()),
                '`' => {
                    width += measure(&std::mem::take(&mut plain), &body, bold, size);
                    let code: String = chars.by_ref().take_while(|ch| *ch != '`').collect();
                    width += measure(&code, &mono, false, size * 0.875) + size * 0.6;
                }
                '*' | '_' if chars.peek() == Some(&ch) => {
                    chars.next();
                    width += measure(&std::mem::take(&mut plain), &body, bold, size);
                    bold = !bold || heading;
                }
                '*' => {}
                '[' => {
                    let label: String = chars.by_ref().take_while(|ch| *ch != ']').collect();
                    plain.push_str(&label);
                    if chars.peek() == Some(&'(') {
                        chars.by_ref().take_while(|ch| *ch != ')').for_each(drop);
                    }
                }
                ch => plain.push(ch),
            }
        }
        width + measure(&plain, &body, bold, size)
    };
    let (mut widest, mut paragraph, mut indent) = (0f32, String::new(), 0f32);
    let mut fence: Option<(char, usize, usize)> = None;
    let code_width = |chars: usize| {
        let font = (13. * scale).max(12.);
        (chars as f32 * 0.6 * font + 66.).max(520.)
    };
    let flush = |paragraph: &mut String, indent: f32, widest: &mut f32, inline: &mut dyn FnMut(&str, f32, bool) -> f32| {
        if !paragraph.is_empty() {
            *widest = widest.max(indent + inline(paragraph, size, false));
            paragraph.clear();
        }
    };
    for line in source.lines() {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|ch| matches!(ch, '`' | '~'));
        let run = marker.map_or(0, |marker| trimmed.chars().take_while(|ch| *ch == marker).count());
        if let Some((open, length, longest)) = &mut fence {
            if marker == Some(*open) && run >= *length && trimmed[run..].trim().is_empty() {
                widest = widest.max(code_width(*longest));
                fence = None;
            } else {
                *longest = (*longest).max(line.chars().count());
            }
            continue;
        }
        if run >= 3 {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            fence = marker.map(|marker| (marker, run, 1));
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            continue;
        }
        // A Markdown image on its own line renders at most 320 px wide.
        if trimmed.starts_with("![") && trimmed.ends_with(')') && trimmed.matches("![").count() == 1 {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            widest = widest.max(320.);
            continue;
        }
        if trimmed.starts_with(['<', '!', '$'])
            || trimmed.contains("{{")
            || trimmed.contains("![")
            || line.starts_with('\t')
        {
            return None;
        }
        if trimmed.starts_with('|') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            widest = widest.max(520.);
            continue;
        }
        let level = trimmed.bytes().take_while(|byte| *byte == b'#').count();
        if (1..=6).contains(&level) && trimmed[level..].starts_with(' ') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            let heading = [24., 21., 18., 16., 16., 16.][level - 1] * scale;
            widest = widest.max(inline(trimmed[level..].trim(), heading, true));
            continue;
        }
        if trimmed.len() >= 3 && trimmed.chars().all(|ch| matches!(ch, '-' | '*' | '_' | ' ')) {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            continue;
        }
        let depth = (line.len() - trimmed.len()) as f32 / 2.;
        let item = trimmed
            .strip_prefix(['-', '*', '+'])
            .or_else(|| {
                let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
                (digits > 0).then(|| trimmed[digits..].strip_prefix(['.', ')'])).flatten()
            })
            .filter(|rest| rest.starts_with(' '));
        if let Some(rest) = item {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            indent = (depth + 1.) * 28. * scale;
            paragraph.push_str(rest.trim());
        } else if let Some(rest) = trimmed.strip_prefix('>') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
            indent = 20. * scale;
            paragraph.push_str(rest.trim());
        } else {
            if paragraph.is_empty() {
                indent = if depth > 0. { (depth + 1.) * 28. * scale } else { 0. };
            } else {
                paragraph.push(' ');
            }
            paragraph.push_str(trimmed);
        }
        if line.ends_with("  ") || line.ends_with('\\') {
            flush(&mut paragraph, indent, &mut widest, &mut inline);
        }
    }
    if let Some((_, _, longest)) = fence {
        widest = widest.max(code_width(longest));
    }
    flush(&mut paragraph, indent, &mut widest, &mut inline);
    (widest > 0.).then(|| px(widest.ceil() + 2.))
}
