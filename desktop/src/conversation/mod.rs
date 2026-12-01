mod activity;
mod advisor;
mod find;
mod handoff;
mod images;
pub(crate) mod local_time;
mod markdown;
mod memory;
mod notes;
mod notices;
mod reading;
mod recovery;
mod rows;
mod scroll;
mod stretch;
mod working;

pub(crate) use find::ConversationFind;
pub(crate) use images::open_viewer as open_conversation_image;
pub(crate) use markdown::{local_image_path, markdown_view, tool_image_thumbnail};
pub(crate) use notices::PluginAttachment;
pub(crate) use reading::ConversationReading;
pub(crate) use rows::{Kind, Row, Transcript};
pub(crate) use scroll::ConversationScroll;

use crate::{
    blocks::{BlockContext, render_permission_card, render_tool_card},
    protocol::{
        ClientMessage, ClientMessageUnqueueThen, FileKind, Provider, SessionOriginActor,
        SessionOriginRole, Status, TextLink,
    },
    shell::{Desktop, JumpToLatest, NextPage, PreviousPage},
    theme::{CODE_FONT, ConversationIcon, TypeRole},
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClipboardItem, Context, ElementId, Entity,
    FontWeight, HighlightStyle, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, StyledText, Window,
    accesskit::Live, div, image_cache, img, list, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use markdown::browser_url;
use rows::{Activity, Tool};
use std::{cell::RefCell, rc::Rc};

type PermissionVisibility = Rc<RefCell<Vec<(i64, crate::shell::VisiblePermission)>>>;

impl Desktop {
    pub(crate) fn capture_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(trigger) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_TRIGGER") else {
            action(self, window, cx);
            return;
        };
        let trigger = std::path::PathBuf::from(trigger);
        cx.spawn_in(window, async move |app, cx| {
            use std::time::Duration;

            if std::fs::File::create(trigger.with_extension("ready")).is_err() {
                return;
            }
            for _ in 0..3000 {
                cx.background_executor()
                    .timer(Duration::from_millis(4))
                    .await;
                if trigger.exists() {
                    let _ = app.update_in(cx, action);
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn capture_conversation_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(id) = std::env::var("TARCSWEB_GPUI_CAPTURE_ROW") else {
            return;
        };
        let transcript = &mut self.store.active.transcript;
        if let Some(item_ix) = transcript.reveal_index(&id) {
            self.conversation_scroll.capture_history = false;
            let jump = std::env::var_os("TARCSWEB_GPUI_CAPTURE_JUMP").is_some();
            self.list.remeasure_items(item_ix..item_ix + 1);
            if !jump {
                let row_id = id.clone();
                let include_user = row_id.starts_with("g:")
                    && std::env::var_os("TARCSWEB_GPUI_CAPTURE_GROUP").is_none()
                    && std::env::var_os("TARCSWEB_GPUI_CAPTURE_FLASH").is_none();
                let weak = cx.weak_entity();
                window.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        let transcript = &app.store.active.transcript;
                        let Some(item_ix) = transcript.reveal_index(&row_id) else {
                            return;
                        };
                        let anchor = item_ix.checked_sub(1).filter(|&previous| {
                            include_user && transcript.rows[previous].kind == Kind::User
                        }).unwrap_or(item_ix);
                        let inset = px(72.);
                        app.conversation_scroll.room =
                            (app.list.viewport_bounds().size.height - inset).max(px(0.));
                        app.list.set_follow_mode(gpui::FollowMode::Normal);
                        app.list.scroll_to(gpui::ListOffset {
                            item_ix: anchor,
                            offset_in_item: -inset,
                        });
                        cx.notify();
                    });
                });
            }
            let group = std::env::var_os("TARCSWEB_GPUI_CAPTURE_GROUP").is_some();
            let stretch = std::env::var("TARCSWEB_GPUI_CAPTURE_STRETCH")
                .ok()
                .and_then(|value| value.parse::<usize>().ok());
            let hover = std::env::var_os("TARCSWEB_GPUI_CAPTURE_HOVER").is_some();
            let gutter = std::env::var_os("TARCSWEB_GPUI_CAPTURE_GUTTER").is_some();
            let flash = std::env::var_os("TARCSWEB_GPUI_CAPTURE_FLASH").is_some();
            let prepend = std::env::var_os("TARCSWEB_GPUI_CAPTURE_PREPEND").is_some();
            if group || stretch.is_some() || hover || gutter || jump || flash || prepend {
                self.capture_action(window, cx, move |app, window, cx| {
                    if flash {
                        app.jump_to_conversation_item(&id, window, cx);
                    }
                    if jump && let Some(item_ix) = app.store.active.transcript.reveal_index(&id) {
                        app.list.pause_following_tail();
                        app.list.scroll_to(gpui::ListOffset {
                            item_ix,
                            offset_in_item: px(0.),
                        });
                        app.conversation_scrolled(window, cx);
                    }
                    app.capture_row_action(&id, group, stretch, hover, gutter, window, cx);
                    if prepend {
                        app.load_history_page(None, window, cx);
                    }
                });
            }
        } else if self.store.active.older.is_some()
            // The server answers an unknown id with the same cursor; stop instead of asking again.
            && std::mem::replace(&mut self.conversation_scroll.capture_before, self.store.active.older)
                != self.store.active.older
        {
            self.conversation_scroll.capture_history = true;
            let id = id.strip_prefix("g:").unwrap_or(&id);
            self.load_history_page(Some(id.to_owned()), window, cx);
        } else {
            self.conversation_scroll.capture_history = false;
            eprintln!("Capture row is unavailable: {id}");
        }
    }

    fn capture_row_action(
        &mut self,
        id: &str,
        group: bool,
        stretch: Option<usize>,
        hover: bool,
        gutter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let transcript = &mut self.store.active.transcript;
        let Some(item_ix) = transcript.reveal_index(id) else {
            return;
        };
        let row = &mut transcript.rows[item_ix];
        if row.kind == Kind::Tool && group {
            row.open.insert("activity".into());
            row.activity_changed_at = Some(std::time::Instant::now());
        }
        if row.kind == Kind::Assistant {
            if let Some(index) = stretch
                && let Some(key) = stretch::capture_key(&row.text, index)
            {
                row.stretch_opened = key.parse().ok().map(|key| (key, std::time::Instant::now()));
                row.open.insert(key);
            }
            if hover {
                self.conversation_scroll.capture_hover = Some(row.id.clone());
                self.conversation_scroll.capture_pointer_pending = true;
            }
        }
        self.list.remeasure_items(item_ix..item_ix + 1);
        cx.notify();
        if gutter {
            let list = self.list.clone();
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| {
                    let before = list.logical_scroll_top();
                    let bounds = list.viewport_bounds();
                    window.dispatch_event(
                        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                            position: gpui::point(
                                window.viewport_size().width - px(5.),
                                bounds.center().y,
                            ),
                            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(144.))),
                            ..Default::default()
                        }),
                        cx,
                    );
                    let after = list.logical_scroll_top();
                    eprintln!("Capture gutter wheel moved transcript: {}", before != after);
                });
            });
        }
    }

    pub(crate) fn render_conversation(
        &self,
        width: gpui::Pixels,
        window_center_offset: gpui::Pixels,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let row_entity = cx.entity();
        let palette = self.palette;
        if self.can_write() && !self.conversation_scroll.queued_visual_reports.is_empty() {
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |app, _| app.flush_visual_reports());
            });
        }
        memory::reclaim(cx);
        let image_cache_entity = images::Images::entity(cx);
        let permission_visibility = (!self.store.active.pending_asks.is_empty()
            || self.conversation_scroll.permission_viewport_reported)
            .then(PermissionVisibility::default);
        let transcript = &self.store.active.transcript;
        let show_latest = self.conversation_scroll.updates > 0 || self.latest_gap() > px(1.);
        let show_footer = !self.latest_is_far();
        let bottom_inset = px(56.);
        let card_width = width;
        let announcement = transcript.announcement.clone();
        let session = self.store.selected();
        let message = if matches!(self.store.connection, crate::state::ConnectionState::Disconnected) {
            session.map_or_else(
                || "Can't reach the local server. Retrying…".to_owned(),
                |session| format!("{} · Can't reach the local server. Retrying…", session.name),
            )
        } else if !self.store.connected() {
            "Connecting to the local server…".to_owned()
        } else if self.opening.is_some() {
            session.map_or_else(
                || "Loading the conversation…".to_owned(),
                |session| format!("{} · Loading the conversation…", session.name),
            )
        } else if let Some(session) = session {
            let branch = session
                .branch
                .as_ref()
                .map_or(String::new(), |branch| format!(" on {branch}"));
            format!(
                "New session in {}{branch}. Ask anything to start.",
                session.cwd
            )
        } else {
            "Open a session to view its conversation.".to_owned()
        };

        div()
            .id("conversation")
            .relative()
            .role(Role::Log)
            .aria_label("Conversation")
            .track_focus(&self.conversation_focus)
            .tab_stop(true)
            .key_context("Conversation")
            .when(self.reading_lens_active(), |el| {
                el.key_context("Conversation ConversationReader")
                    .on_action(cx.listener(
                        |app, _: &crate::shell::CloseConversationFind, _, cx| {
                            app.close_reading_lens(cx);
                            cx.stop_propagation();
                        },
                    ))
                    .child(self.dismiss_lens_on_outside_click(cx))
            })
            .on_aux_click(
                cx.listener(|app, event: &gpui::ClickEvent, window, cx| {
                    if event.is_middle_click() && !window.has_active_dialog(cx) {
                        app.toggle_reading_lens(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_scroll(cx.listener(Self::scroll_conversation_gutter))
            .capture_action(cx.listener(|app, _: &gpui_component::input::SelectAll, window, cx| {
                app.refresh_transcript_selection(None, window, cx);
                cx.propagate();
            }))
            .on_action(cx.listener(|app, _: &PreviousPage, window, cx| {
                app.page(false);
                app.conversation_scrolled(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|app, _: &NextPage, window, cx| {
                app.page(true);
                app.conversation_scrolled(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|app, _: &JumpToLatest, window, cx| {
                app.jump_to_latest();
                app.conversation_scrolled(window, cx);
                cx.notify();
            }))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when_some(
                session.and_then(|session| session.parent.as_ref()),
                |element, parent| {
                    let id = parent.id.clone();
                    element.child(
                        action("lineage", "Open the parent conversation")
                            .icon(crate::dock::chrome_icon(gpui_kit_assets::IconName::GitBranch))
                            .label(format!("Branched from {}", parent.name))
                            .tooltip("Open the conversation this one was branched from")
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.select(id.clone(), window, cx);
                                cx.notify();
                            })),
                    )
                },
            )
            .when(
                self.opening.is_none()
                    && (self.list.logical_scroll_top().item_ix == 0
                        || (self.store.active.older.is_none()
                            && self.list.max_offset_for_scrollbar().y == px(0.)))
                    && !transcript.rows.is_empty(),
                |element| {
                    let loading = self.store.active.history_loading;
                    let failed = self.conversation_scroll.history_error.is_some();
                    let control = div()
                        .id("history-top")
                        .flex()
                        .flex_none()
                        .h(px(28.))
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .text_sm()
                        .text_color(self.palette.muted);
                    element.child(if loading {
                        control
                            .role(Role::Status)
                            .child("Loading earlier messages…")
                    } else if self.store.active.older.is_none() {
                        control.child("Start of conversation")
                    } else {
                        control
                            .when(failed, |el| el.child("Couldn't load earlier messages"))
                            .child(
                                action("older", if failed { "Retry" } else { "Older messages" })
                                    .label(if failed { "Retry" } else { "Older messages" })
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.load_history_page(None, window, cx);
                                    })),
                            )
                    })
                },
            )
            .when(transcript.rows.is_empty(), |element| {
                element.child(
                    div()
                        .id("conversation-empty")
                        .flex_1()
                        .content_center()
                        .px(px(16.))
                        .role(Role::Status)
                        .text_color(self.palette.muted)
                        .child(message)
                        .when(self.opening.is_some(), |empty| {
                            empty.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(14.))
                                    .pt(px(16.))
                                    .max_w(px(520.))
                                    .children(
                                        [
                                            (0.55, 32., true),
                                            (0.82, 12., false),
                                            (0.42, 10., false),
                                            (0.68, 12., false),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(width, height, user)| {
                                                div()
                                                    .w(gpui::relative(width))
                                                    .h(px(height))
                                                    .rounded_full()
                                                    .bg(self.palette.line.opacity(0.7))
                                                    .when(user, |row| row.ml_auto())
                                            },
                                        ),
                                    ),
                            )
                        }),
                )
            })
            .when(!transcript.rows.is_empty(), |element| {
                let row_visibility = permission_visibility.clone();
                let viewport_top = self.list.viewport_bounds().top();
                element.child(
                    div()
                        .relative()
                        .id("conversation-list")
                        .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, _, _| {
                            if event.pressed_button == Some(gpui::MouseButton::Left) {
                                app.conversation_scroll.manual_scroll();
                                app.list.pause_following_tail();
                            }
                        }))
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            list(self.list.clone(), move |index, _, cx| {
                                image_cache(image_cache_entity.clone())
                                    .w_full()
                                    .child(row_entity.read(cx).render_row(
                                        index,
                                        &row_entity,
                                        row_visibility.as_ref(),
                                        card_width,
                                        viewport_top,
                                    ))
                                    .into_any_element()
                            })
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .pb(self.conversation_scroll.room.max(bottom_inset)),
                        )
                        .child(
                            gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                                for (size, y, angle) in [
                                    (px(72.), bounds.top(), 180.),
                                    (bottom_inset + px(8.), bounds.bottom() - bottom_inset - px(8.), 0.),
                                ] {
                                    let fade = gpui::linear_gradient(
                                        angle,
                                        gpui::linear_color_stop(palette.bg, 0.),
                                        gpui::linear_color_stop(palette.bg.opacity(0.), 1.),
                                    );
                                    window.paint_quad(gpui::fill(
                                        gpui::Bounds {
                                            origin: gpui::point(bounds.left(), y),
                                            size: gpui::size(bounds.size.width, size),
                                        },
                                        fade,
                                    ));
                                }
                            })
                            .absolute()
                            .inset_0(),
                        )
                        .when(show_latest, |el| {
                            let pill = div()
                                .id("latest-pill")
                                .absolute()
                                // The web's `.tolatest` rests 66 px above the composer plus any heads-up; measured against it.
                                .bottom(px(50.))
                                .left_0()
                                .w_full()
                                .flex()
                                .justify_center()
                                .child(
                                    Button::new("latest").cursor_pointer()
                                        .custom(
                                            gpui_component::button::ButtonCustomVariant::new(cx)
                                                .color(palette.fill)
                                                .foreground(palette.on_fill)
                                                .hover(
                                                    palette
                                                        .appearance
                                                        .color("--fill-hover")
                                                        .unwrap_or(palette.fill),
                                                ),
                                        )
                                        .bg(palette.fill)
                                        .text_color(palette.on_fill)
                                        .icon(IconName::ArrowDown)
                                        .rounded_full()
                                        .h(px(36.))
                                        .pl(px(14.))
                                        .pr(px(16.))
                                        .text_size(self.text_scale.size(TypeRole::Ui))
                                        .label(if self.conversation_scroll.updates == 1 {
                                            "1 new update".into()
                                        } else if self.conversation_scroll.updates > 1 {
                                            format!(
                                                "{} new updates",
                                                self.conversation_scroll.updates
                                            )
                                        } else if transcript.status == Status::Working {
                                            "Jump to live".into()
                                        } else {
                                            "Jump to latest".into()
                                        })
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            if let Some(id) =
                                                app.conversation_scroll.first_update.take()
                                            {
                                                app.conversation_scroll.updates = 0;
                                                app.jump_to_conversation_item(&id, window, cx);
                                            } else {
                                                app.jump_to_latest();
                                                app.conversation_scrolled(window, cx);
                                            }
                                            cx.notify();
                                        })),
                                );
                            el.child(if cx.reduce_motion() {
                                pill.into_any_element()
                            } else {
                                pill.with_animation(
                                    "latest-pill-in",
                                    Animation::new(std::time::Duration::from_millis(180))
                                        .with_easing(|t| {
                                            crate::theme::bezier(crate::theme::OUT, t)
                                        }),
                                    |pill, t| pill.bottom(px(44. + 6. * t)).opacity(t),
                                )
                                .into_any_element()
                            })
                        })
                        .when_some(
                            self.conversation_scroll
                                .return_to
                                .as_ref()
                                .filter(|_| !show_latest),
                            |el, id| {
                                let id = id.clone();
                                el.child(
                                    div().absolute().bottom(px(8.)).left(px(16.)).child(
                                        Button::new("return-to-message").cursor_pointer()
                                            .rounded_full()
                                            .label("Back to where you were")
                                            .on_click(cx.listener(move |app, _, window, cx| {
                                                if app.jump_to_conversation_item(&id, window, cx) {
                                                    app.conversation_scroll
                                                        .clear_return_position(app.store.current.as_deref());
                                                }
                                            })),
                                    ),
                                )
                            },
                        ),
                )
            })
            .when(show_footer, |el| {
                el.children(self.render_group_notes(cx))
                    .children(narrow.then(|| self.render_working(true, cx)).flatten())
                    .children(self.render_handoff(cx))
            })
            .children(self.render_conversation_notices(narrow, cx))
            .children(self.reading_chip(cx).map(|chip| {
                gpui::deferred(div()
                    .absolute()
                    .top(px(if self.conversation_find_open() { 49. } else { 9. }))
                    .left(window_center_offset)
                    .w(width + px(80.))
                    .flex()
                    .justify_center()
                    .child(chip))
            }))
            .children(
                permission_visibility.and_then(|visible| self.permission_viewport(visible, cx)),
            )
            .child(
                div()
                    .id("reply-announcement")
                    .role(Role::Status)
                    .h(px(0.))
                    .a11y_synthetic_children(move |tree| {
                        let node = tree.parent_node();
                        node.set_live(Live::Polite);
                        node.set_live_atomic();
                        if let Some(text) = announcement {
                            node.set_label(text.to_string());
                        }
                    }),
            )
    }

    pub(crate) fn scroll_conversation_gutter(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = self.list.viewport_bounds();
        if event.modifiers.control
            || event.position.y < viewport.top()
            || event.position.y > viewport.bottom()
            || viewport.contains(&event.position)
            || window.has_active_dialog(cx)
        {
            return;
        }
        let delta = -event.delta.pixel_delta(px(16.)).y;
        if delta == px(0.) {
            return;
        }
        self.conversation_scroll.manual_scroll();
        self.scroll_list_by(delta);
        if delta < px(0.) && self.list.logical_scroll_top().item_ix < 3 {
            self.load_history_page(None, window, cx);
        }
        self.conversation_scrolled(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    /// `ListState::scroll_by` panics ("cannot seek backward") when a jump or send pin left a
    /// negative anchor offset larger than a forward `dy`; move within the anchor item instead.
    pub(super) fn scroll_list_by(&self, dy: gpui::Pixels) {
        let top = self.list.logical_scroll_top();
        if dy > px(0.) && top.offset_in_item + dy < px(0.) {
            let offset_in_item = top.offset_in_item + dy;
            self.list.scroll_to(gpui::ListOffset { offset_in_item, ..top });
        } else {
            self.list.scroll_by(dy);
        }
    }

    fn answer_permission(&mut self, id: &SharedString, allow: bool, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone() else {
            return;
        };
        self.request_inline_permission(
            id,
            ClientMessage::PermissionAnswer {
                session_id,
                id: id.to_string(),
                allow,
                reply: None,
            },
            cx,
        );
    }

    pub(crate) fn inline_permission_pending(&self, id: &str) -> bool {
        if let Some((session, source, _)) = self.relayed_card_target(id) {
            return self.permission_reply_pending(session, source);
        }
        self.store
            .current
            .as_ref()
            .is_some_and(|session| self.permission_reply_pending(session, id))
    }

    pub(crate) fn request_inline_permission(
        &mut self,
        id: &str,
        message: ClientMessage,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .store
            .active
            .transcript
            .lookup(Kind::Permission, id)
            .and_then(|index| self.store.active.transcript.rows[index].permission.as_ref())
            .is_some_and(|permission| permission.outcome.is_some())
        {
            return false;
        }
        self.send_permission_answer(message, cx)
    }

    fn permission_viewport(
        &self,
        visible: PermissionVisibility,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let session = self.store.current.clone()?;
        let desktop = cx.weak_entity();
        Some(
            gpui::canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let mut visible = std::mem::take(&mut *visible.borrow_mut());
                    visible.sort_unstable_by_key(|(sequence, _)| *sequence);
                    let visible: Vec<_> = visible.into_iter().map(|(_, ask)| ask).collect();
                    window.on_next_frame(move |_, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            if app.is_selected(&session) {
                                app.conversation_scroll.permission_viewport_reported =
                                    !visible.is_empty();
                                app.report_visible_permission_asks(&session, visible, cx);
                            }
                        });
                    });
                },
            )
            .h(px(0.)),
        )
    }

    fn render_row(
        &self,
        index: usize,
        entity: &Entity<Self>,
        permission_visibility: Option<&PermissionVisibility>,
        card_width: gpui::Pixels,
        viewport_top: gpui::Pixels,
    ) -> AnyElement {
        let row = &self.store.active.transcript.rows[index];
        if row.removed_from_queue() || (row.kind == Kind::Tool && row.activities.is_empty()) {
            return div().into_any_element();
        }
        let palette = self.palette;
        let hidden_group = row.kind == Kind::Tool
            && !row.activities.is_empty()
            && row.activities.iter().all(|activity| match activity {
                Activity::Tool(tool) => !self.store.active.transcript.shows_tool(tool)
                    && tool.detail.as_ref().is_none_or(|detail| matches!(detail, crate::protocol::ToolDetail::Diff { .. })),
                Activity::Thought { text, .. } => text.trim().is_empty(),
            });
        let content = match row.kind {
            Kind::User => self.render_user(row, index, card_width, entity),
            Kind::Assistant => self.render_reply(row, index, entity, viewport_top),
            Kind::Tool => match row.activities.as_slice() {
                [Activity::Tool(tool)]
                    if tool.detail.as_ref().is_some_and(|detail| {
                        !matches!(detail, crate::protocol::ToolDetail::Diff { .. })
                    }) =>
                {
                    div()
                        .w(card_width)
                        .min_w_0()
                        .child(self.render_rich_tool(tool, row, index, entity))
                        .into_any_element()
                }
                _ => self.render_activity(row, index, card_width, entity),
            },
            Kind::Change => self.render_changes(row, index, entity),
            Kind::Notice if row.advisor.is_some() => self.render_advisor(row, index, entity),
            Kind::Notice if row.relay.is_some() => markdown_view(
                "relayed-reply",
                markdown::plain_relay_source(&row.text),
                palette,
                self.text_scale.multiplier(),
            )
            .into_any_element(),
            Kind::Notice if row.summary.as_ref() == "provider-switch" => div()
                .id("provider-switch")
                .role(Role::Status)
                .aria_label(format!("Switched from {}", row.text.replace(" → ", " to ")))
                .flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .text_size(self.text_scale.size(TypeRole::Caption))
                .text_color(palette.muted)
                .child(div().flex_1().h(px(1.)).bg(palette.line))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(row.text.clone()),
                )
                .children(self.row_time(row))
                .child(div().flex_1().h(px(1.)).bg(palette.line))
                .into_any_element(),
            Kind::Notice => div()
                .id("transcript-notice")
                .role(Role::Status)
                .aria_label(row.text.clone())
                .flex()
                .items_center()
                .gap(px(9.))
                .when(row.wake || row.summary == "quiet", |el| el.w_full())
                .max_w(px(1000.))
                .border_1()
                .border_color(palette.line)
                .rounded(px(9.))
                .bg(palette.surface)
                .px(px(12.))
                .py(px(7.))
                .text_size(self.text_scale.size(TypeRole::Ui))
                .text_color(palette.muted)
                .child(
                    div()
                        .flex_none()
                        .size(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(if row.summary == "quiet" {
                            gpui::transparent_black()
                        } else {
                            palette.accent.opacity(0.18)
                        })
                        .child(div().size(px(8.)).rounded_full().bg(
                            if row.summary == "quiet" {
                                palette.muted
                            } else {
                                palette.accent
                            },
                        )),
                )
                .child(if row.wake {
                    let highlights = row.wake_subject.clone().map(|range| {
                        (range, HighlightStyle {
                            color: Some(palette.ink),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..Default::default()
                        })
                    });
                    let text = StyledText::new(SharedString::from(row.text.clone()))
                        .with_highlights(highlights);
                    div().min_w_0().truncate().child(text).into_any_element()
                } else {
                    markdown_view(
                        "update",
                        row.text.clone(),
                        palette,
                        self.text_scale.multiplier(),
                    )
                    .into_any_element()
                })
                .children(self.quiet_action(row, index, entity))
                .children(self.row_time(row))
                .into_any_element(),
            Kind::Permission => {
                let context = BlockContext {
                    session_id: self.store.current.as_deref().unwrap_or_default(),
                    palette,
                    text_scale: self.text_scale,
                    desktop: entity.downgrade(),
                    find: None,
                };
                let card = row.permission.as_ref().and_then(|permission| {
                    let card = render_permission_card(
                        permission.request.as_deref()?,
                        permission.resolved.as_deref(),
                        &context,
                    )?;
                    // A Write or Edit shows its diff under the card, pending or answered, as the web's `.askd`.
                    let diff = match permission.request.as_deref() {
                        Some(crate::protocol::ServerEvent::Permission {
                            detail: Some(detail),
                            plan: None,
                            questions: None,
                            ..
                        }) => Some(detail),
                        _ => None,
                    };
                    Some(match diff {
                        Some(detail) => div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(8.))
                            .max_w_full()
                            .child(card)
                            .child(self.render_diff_frame(detail, &row.id, None, true, entity))
                            .into_any_element(),
                        None => card,
                    })
                });
                let id = row.id.clone();
                let entity = entity.downgrade();
                card.unwrap_or_else(|| {
                    crate::blocks::render_permission(
                        row,
                        palette,
                        self.text_scale,
                        self.can_write() && !self.inline_permission_pending(&id),
                        move |allow, cx| {
                            let _ = entity.update(cx, |app, cx| {
                                app.answer_permission(&id, allow, cx);
                                cx.notify();
                            });
                        },
                    )
                })
            }
            Kind::Error => div()
                .id((ElementId::from("error"), row.id.clone()))
                .role(Role::Alert)
                .aria_label("Conversation error")
                .text_color(palette.red)
                .child(row.text.clone())
                .when(index + 1 == self.store.active.transcript.rows.len(), |el| {
                    el.child(copy_button(
                        "copy-error",
                        "Copy error",
                        row.text.clone().into(),
                    ))
                    .children(self.error_recovery(row, index, entity))
                })
                .into_any_element(),
        };
        let content = if let Some(relay) = &row.relay {
            let name = relay.from.name.clone();
            let source = relay.from.session_id.clone();
            let desktop = entity.downgrade();
            let session = self.store.current.clone();
            div()
                .id("relayed-card")
                .role(Role::Group)
                .aria_label(format!("From {name}"))
                .border_l_2()
                .border_color(palette.line)
                .pl(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(palette.muted)
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .child(format!("From {name}"))
                        .when(relay.gone, |el| el.child("No longer waiting"))
                        .child(
                            action("open-relay-source", "Open source conversation")
                                .label("Open source")
                                .on_click(move |_, window, cx| {
                                    let _ = desktop.update(cx, |app, cx| {
                                        if app.store.current == session {
                                            app.open_session(source.clone(), window, cx);
                                        }
                                    });
                                }),
                        ),
                )
                .when(!relay.gone || row.kind == Kind::Notice, |el| {
                    el.child(content)
                })
                .into_any_element()
        } else {
            content
        };
        div()
            .id((ElementId::from("transcript-row"), row.id.clone()))
            .flex()
            .flex_col()
            .relative()
            .items_start()
            .w_full()
            .pl(px(16.))
            .pr(px(64.))
            .py(px(8.))
            .when(
                row.kind == Kind::Tool
                    && row.activities.iter().any(|activity| matches!(activity, Activity::Tool(_))),
                |row| row.pb(px(2.)),
            )
            .when(
                row.kind == Kind::Assistant
                    && index > 0
                    && self.store.active.transcript.rows[index - 1].kind == Kind::Tool,
                |row| row.pt(px(13.)),
            )
            .when(row.kind == Kind::Change && index > 0
                && self.store.active.transcript.rows[index - 1].kind == Kind::Assistant,
                |row| row.pt(px(9.)))
            // The web's `.reply:not(:last-child)` keeps 12 px below a reply.
            .when(
                row.kind == Kind::Assistant
                    && index + 1 < self.store.active.transcript.rows.len()
                    && self.store.active.transcript.live != Some(index),
                |row| row.pb(px(20.)),
            )
            .when(hidden_group, |row| row.py_0())
            .when(
                self.conversation_scroll
                    .flash
                    .as_ref()
                    .is_some_and(|(id, at)| {
                        id == &row.id && at.elapsed() < std::time::Duration::from_millis(1200)
                    }),
                |row| {
                    row.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(8.))
                            .bg(palette.accent.opacity(0.16))
                            .shadow(vec![
                                gpui::BoxShadow::new(px(0.), px(0.), palette.accent.opacity(0.16))
                                    .spread_radius(px(8.)),
                            ])
                            .with_animation(
                                ("row-highlight", self.conversation_scroll.flash_generation),
                                Animation::new(std::time::Duration::from_millis(1200))
                                    .with_easing(|t| crate::theme::bezier([0., 0., 0.58, 1.], t)),
                                |el, progress| el.opacity(1. - progress),
                            ),
                    )
                },
            )
            .child(
                div()
                    .max_w(px(1016.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .when(
                        self.conversation_scroll.divider.as_ref() == Some(&row.id),
                        |el| {
                            let at = row.at.and_then(local_time::clock);
                            el.child(
                                div()
                                    .id("new-messages")
                                    .role(Role::Status)
                                    .w_full()
                                    .border_t_1()
                                    .border_color(palette.accent)
                                    .pt(px(4.))
                                    .mb(px(8.))
                                    .text_sm()
                                    .text_color(palette.accent_text)
                                    .child(
                                        at.map_or_else(|| "New".into(), |at| format!("New · {at}")),
                                    ),
                            )
                        },
                    )
                    .when((row.kind == Kind::User || row.wake) && index > 0, |el| {
                        el.child(div().w_full().h(px(1.)).mt(px(16.)).mb(px(8.)).bg(palette.line))
                    })
                    .child(content)
                    // The web draws the interrupted-turn note in the column, right under the newest row.
                    .when(index + 1 == self.store.active.transcript.rows.len(), |el| {
                        el.children(self.render_cut_turn(entity))
                    }),
            )
            .children(
                permission_visibility
                    .and_then(|visible| self.permission_row_marker(row, visible.clone())),
            )
            .children(self.stress.as_ref().map(|probe| probe.row_marker(index)))
            .into_any_element()
    }

    fn permission_row_marker(
        &self,
        row: &Row,
        visible: PermissionVisibility,
    ) -> Option<impl IntoElement> {
        let permission = row
            .permission
            .as_ref()
            .filter(|ask| ask.outcome.is_none())?;
        let event = self.store.active.pending_asks.get(row.id.as_str())?;
        let session = self.store.current.clone()?;
        let id = row.id.to_string();
        let seq = event.seq;
        let blocked = self.inline_permission_pending(&id) || !permission.simple;
        Some(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let viewport = window.content_mask().bounds;
                    if bounds.top() < viewport.bottom() && bounds.bottom() > viewport.top() {
                        let keyboard_blocked =
                            blocked || crate::blocks::permission_feedback_open(&session, &id, cx);
                        visible.borrow_mut().push((
                            seq,
                            crate::shell::VisiblePermission {
                                id,
                                keyboard_blocked,
                            },
                        ));
                    }
                },
            )
            .absolute()
            .top(px(8.))
            .bottom(px(8.))
            .left_0()
            .right_0(),
        )
    }

    fn render_reply(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
        viewport_top: gpui::Pixels,
    ) -> AnyElement {
        let palette = self.palette;
        let scale = self.text_scale.multiplier();
        let live = self.store.active.transcript.live == Some(index);
        let current = self.store.current.as_deref().unwrap_or_default();
        let text = markdown::visible_source(current, row, live);
        let shown = text.shown.clone();
        let item = row.id.to_string();
        let capture_hover = self.conversation_scroll.capture_hover.as_ref() == Some(&row.id);
        div()
            .id("assistant")
            .group("assistant-reply")
            .role(Role::Article)
            .aria_label("Assistant reply")
            .when(self.reader_mark(&row.id).is_some(), |el| {
                let desktop = entity.downgrade();
                el.on_mouse_down_out(move |event, window, cx| {
                    if event.button == gpui::MouseButton::Left && !window.has_active_dialog(cx) {
                        let _ = desktop.update(cx, |app, cx| {
                            app.stop_conversation_reading();
                            cx.notify();
                        });
                    }
                })
            })
            .a11y_synthetic_children(move |tree| {
                if live {
                    tree.parent_node().set_live(Live::Polite);
                }
            })
            .flex()
            .flex_col()
            .gap(px(6.))
            .max_w(px(1000.))
            .w_full()
            .relative()
            .text_size(px(18. * scale))
            .when(
                self.reader_mark(&row.id).is_some(),
                |el| {
                    el.text_color(palette.muted)
                        .hover(|el| el.text_color(palette.ink))
                },
            )
            .line_height(px(28.8 * scale))
            .children(row.tldr.as_ref().map(|(text, words)| {
                div()
                    .id("summary")
                    .role(Role::Complementary)
                    .aria_label("Summary")
                    .rounded(px(10.))
                    .border_1()
                    .border_color(palette.line)
                    .bg(palette.surface)
                    .p(px(12.))
                    .text_size(self.text_scale.size(TypeRole::Ui))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.muted)
                            .child(format!("TL;DR · {words} words")),
                    )
                    .child(text.clone())
            }))
            // The web's Read and ⤢ gutter stack sits in flow, so short reply text takes at least 49 px.
            .child(
                div()
                    .relative()
                    .when(!live, |el| el.min_h(px(49.)))
                    // The id gives the hover state that gpui notifies on, now that pointer moves do not redraw everything.
                    .child(div()
                        .id("reply-body")
                        .relative()
                        .when(self.reading_lens_active(), |body| body
                            .text_color(palette.appearance.color("--dot").unwrap_or(palette.muted))
                            .hover(|body| body.text_color(palette.ink))
                            .child(self.protect_lens_click()))
                        .child(self.markdown(row, index, entity, text, live))),
            )
            .when(
                capture_hover && self.conversation_scroll.capture_pointer_pending,
                |reply| {
                    let weak = entity.downgrade();
                    let id = row.id.clone();
                    reply.child(
                        gpui::canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                window.defer(cx, move |window, cx| {
                                    let ready = weak
                                        .update(cx, |app, _| {
                                            if app.conversation_scroll.capture_pointer_pending
                                                && app.conversation_scroll.capture_hover.as_ref()
                                                    == Some(&id)
                                            {
                                                app.conversation_scroll.capture_pointer_pending =
                                                    false;
                                                true
                                            } else {
                                                false
                                            }
                                        })
                                        .unwrap_or(false);
                                    if ready {
                                        window.dispatch_event(
                                            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                                position: gpui::point(
                                                    bounds.left()
                                                        + px(180.).min(bounds.size.width / 2.),
                                                    bounds.top()
                                                        + px(140.).min(bounds.size.height / 2.),
                                                ),
                                                ..Default::default()
                                            }),
                                            cx,
                                        );
                                        window.refresh();
                                    }
                                });
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                },
            )
            .map(|reply| {
                if live {
                    return reply.into_any_element();
                }
                let raw = shown;
                ReplyActions {
                    reply,
                    measure: (raw.clone(), scale),
                    reading: self.reader_mark(&row.id).is_some(),
                    capture_hover,
                    viewport_top,
                    floating: self.reader_mark(&row.id).is_none()
                        && index + 1 < self.store.active.transcript.rows.len(),
                    gutter: div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(4.))
                        .child(self.reading_toolbar(row.id.clone(), raw.clone(), entity))
                        .when(self.reader_mark(&row.id).is_none(), |el| {
                            el.child(
                                reply_action_style(
                                    reader_button(
                                        "read-reply",
                                        "Read full screen",
                                        "Assistant reply",
                                        raw.clone(),
                                        palette,
                                        scale,
                                    ),
                                    palette,
                                )
                                .label("")
                                .child(div().text_size(px(16.)).child("⤢"))
                                .size(px(22.))
                                .px_0(),
                            )
                        })
                        .into_any_element(),
                    content: div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(4.))
                        .ml(px(-5.))
                        .text_size(px(12.))
                        .text_color(palette.muted)
                        .child(CopyButton {
                            palette: Some(palette),
                            ..copy_button("copy-reply", "Copy message", raw.clone())
                        })
                        .child(draft_reply(current, raw.clone(), entity))
                        .children(self.listen_in_web(current))
                        .children(self.conversation_branch(row, current, entity))
                        .when(
                            self.store
                                .selected()
                                .is_some_and(|session| session.provider == Provider::Claude),
                            |el| {
                                el.child(
                                    reply_action_style(
                                        request_button(
                                            "check",
                                            "Check",
                                            current,
                                            entity,
                                            move |session_id| ClientMessage::ClaimsCheck {
                                                session_id,
                                                reply_id: item.clone(),
                                            },
                                        ),
                                        palette,
                                    )
                                    .icon(IconName::Check)
                                    .tooltip("Check factual claims in this reply"),
                                )
                            },
                        )
                        .into_any_element(),
                }
                .into_any_element()
            })
            .into_any_element()
    }

    fn render_user(
        &self,
        row: &Row,
        index: usize,
        column_width: gpui::Pixels,
        entity: &Entity<Self>,
    ) -> AnyElement {
        if let Some(note) = self.render_transcript_note(row) {
            return note;
        }
        let p = self.palette;
        let scale = self.text_scale.multiplier();
        let current = self.store.current.as_deref().unwrap_or_default();
        let details = row.user.as_deref();
        let origin = details.and_then(|user| user.origin.as_ref());
        let via = origin.is_some_and(|origin| origin.actor == SessionOriginActor::Agent);
        let links = details.map_or(&[][..], |user| user.links.as_slice());
        let item = row.id.to_string();
        let status = details.and_then(|user| user.state);
        let queued = status == Some("Queued");
        let stopped = status == Some("Stopped before a reply");
        let (prompt, skills) = markdown::split_sent_skills(&row.text);
        div()
            .id("user")
            .group("user-message")
            .role(Role::Article)
            .aria_label(if via {
                "Message from another agent"
            } else {
                "You"
            })
            .w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.))
            .when(via, |element| element.items_start())
            .children(details.and_then(|user| user.state).map(|status| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(queued, |el| el.flex_wrap())
                    .text_color(p.muted)
                    .text_size(self.text_scale.size(TypeRole::Caption))
                    .when(
                        status == "Queued" || status == "Stopped before a reply",
                        |el| {
                            el.child(
                                div()
                                    .size(px(6.))
                                    .rounded(px(if stopped { 1. } else { 3. }))
                                    .bg(p.muted.opacity(0.55)),
                            )
                        },
                    )
                    .child(if status == "Queued" {
                        "Queued · read at the next step"
                    } else if status == "Not sent" && !details.is_some_and(|user| user.retryable) {
                        "Not sent. Send it again."
                    } else {
                        status
                    })
                    .when(queued, |el| {
                        let queued_action = |id, label, tooltip, then: ClientMessageUnqueueThen| {
                            let item = item.clone();
                            request_button(id, label, current, entity, move |session_id| {
                                ClientMessage::Unqueue {
                                    session_id,
                                    id: item.clone(),
                                    then: then.clone(),
                                }
                            })
                            .tooltip(tooltip)
                            .disabled(!self.can_write())
                        };
                        el.child(
                            div().flex().flex_none().items_center().gap(px(2.))
                                .child(queued_action(
                                    "send-now", "Send now", "Stop the current step and send this now",
                                    ClientMessageUnqueueThen::Now,
                                ))
                                .children(details.filter(|user| user.files.is_empty()).map(|_| {
                                    self.edit_queued(&item, row.text.clone().into(), entity)
                                }))
                                .child(queued_action(
                                    "remove-queued", "Remove", "Remove this queued message",
                                    ClientMessageUnqueueThen::Remove,
                                )),
                        )
                    })
                    .when(status == "Stopped before a reply", |el| {
                        el.children(self.stopped_prompt_actions(row, entity))
                    })
                    .when(details.is_some_and(|user| user.retryable), |el| {
                        let item = item.clone();
                        let session = current.to_owned();
                        let entity = entity.downgrade();
                        el.child(action("retry", "Retry").label("Retry").on_click(
                            move |_, _, cx| {
                                let _ = entity.update(cx, |app, cx| {
                                    if !app.is_selected(&session) || app.stress.is_some() {
                                        return;
                                    }
                                    if app.store.connected() {
                                        app.request(ClientMessage::RetryUnsent {
                                            session_id: session.clone(),
                                            id: item.clone(),
                                        });
                                    } else {
                                        app.store.notice =
                                            Some("Not connected to the server".into());
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                    })
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(4.))
                    .max_w(column_width.min(px(794.)))
                    .when(queued, |el| el.flex_wrap().justify_end())
                    .when(!row.text.trim().is_empty(), |el| {
                        el.child(
                            div()
                                .id("user-copy-action")
                                .opacity(0.)
                                .group_hover("user-message", |style| style.opacity(1.))
                                .in_focus(|style| style.opacity(1.))
                                .child(copy_button(
                                    "copy-prompt",
                                    "Copy message",
                                    row.text.clone().into(),
                                )),
                        )
                    })
                    .when(
                        details.is_some_and(|user| {
                            !matches!(
                                user.state,
                                Some("Queued" | "Not sent" | "Removed from queue")
                            )
                        }) && is_prompt_id(&item)
                            && self
                                .store
                                .selected()
                                .is_some_and(|session| session.caps.branch),
                        |el| {
                            el.child(
                                div()
                                    .id("user-branch-action")
                                    .opacity(0.)
                                    .group_hover("user-message", |style| style.opacity(1.))
                                    .in_focus(|style| style.opacity(1.))
                                    .children(self.conversation_branch(row, current, entity)),
                            )
                        },
                    )
                    .child(
                        div()
                            .max_w(px(760.))
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when(via, |el| el.border_l_2().border_color(p.line))
                            .when(!via, |el| {
                                el.when(!queued && !stopped, |el| el.bg(p.soft))
                                    .when(queued || stopped, |el| el.text_color(p.muted))
                                    .when(stopped, |el| el.line_through())
                                    .border_1()
                                    .border_color(p.line)
                                    .rounded(px(12.))
                                    .when(queued, |el| {
                                        el.relative().child(
                                            div().absolute().inset_0().m(px(-1.))
                                                .rounded(px(12.)).border_1().border_dashed()
                                                .border_color(p.line2),
                                        )
                                    })
                            })
                            .px(px(14.))
                            .py(px(8.))
                            .text_size(px(16. * scale))
                            .line_height(px(24. * scale))
                            .children(origin.map(|origin| {
                                let name = self
                                    .store
                                    .roster
                                    .iter()
                                    .find(|s| s.id == origin.session_id)
                                    .map(|s| s.name.as_str());
                                let closed = name.unwrap_or("a closed session");
                                let label = match origin.role {
                                    SessionOriginRole::Call => "From voice call".to_owned(),
                                    SessionOriginRole::Commander => "From commander".to_owned(),
                                    SessionOriginRole::Approval => {
                                        "Asks for auto-approve".to_owned()
                                    }
                                    SessionOriginRole::Delegated => {
                                        format!("Task ended in {closed}")
                                    }
                                    SessionOriginRole::Consult => {
                                        format!("About an ask in {closed}")
                                    }
                                    SessionOriginRole::Main => name.map_or_else(
                                        || "From the main session".to_owned(),
                                        |name| format!("From main session {name}"),
                                    ),
                                    SessionOriginRole::Child => name.map_or_else(
                                        || "From a sub-session".to_owned(),
                                        |name| format!("From sub-session {name}"),
                                    ),
                                    _ => name.map_or_else(
                                        || "From another session".to_owned(),
                                        |name| format!("From session {name}"),
                                    ),
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_color(p.muted)
                                    .text_size(self.text_scale.size(TypeRole::Caption))
                                    .child(label)
                                    .children(self.row_time(row))
                            }))
                            .when(details.is_some_and(|user| user.phone), |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_color(p.muted)
                                        .text_size(self.text_scale.size(TypeRole::Caption))
                                        .child(
                                            crate::dock::chrome_icon(
                                                gpui_kit_assets::IconName::Phone,
                                            )
                                            .small(),
                                        )
                                        .child("From your phone"),
                                )
                            })
                            .children(details.filter(|user| {
                                !user.files.is_empty() || !user.pastes.is_empty()
                            }).map(|user| {
                                let web_url = self.web_url();
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(6.))
                                    .when(!user.files.is_empty(), |el| el.child(
                                        div().flex().flex_wrap().gap(px(6.))
                                        .children(user.files.iter().enumerate().map(|(i, file)| {
                                        let src = file.thumb.as_ref().or(file.src.as_ref());
                                        let url = file.src.as_ref().and_then(|src| {
                                            browser_url(src, web_url.as_deref())
                                        });
                                        if file.kind == FileKind::Image
                                            && let Some(src) = src
                                        {
                                            let width = file
                                                .src
                                                .as_deref()
                                                .and_then(|src| markdown::thumbnail_size(src, 120.))
                                                .map_or(180., |(w, h)| {
                                                    (120. * w / h).clamp(64., 280.)
                                                });
                                            let resolve = |src| {
                                                images::ConversationImage::attachment(src, web_url.as_deref())
                                            };
                                            let full = file.src.as_deref().and_then(resolve);
                                            let preview = file.thumb.as_deref().and_then(resolve)
                                                .or_else(|| full.clone());
                                            let image = if let Some(preview) = &preview {
                                                Some(
                                                    img(preview.thumbnail())
                                                        .size_full()
                                                        .rounded(px(9.))
                                                        .object_fit(gpui::ObjectFit::Cover)
                                                        .with_fallback(|| div().child("Image unavailable").into_any_element())
                                                        .into_any_element(),
                                                )
                                            } else if src.starts_with("data:image/") {
                                                Some(
                                                    div()
                                                        .w(px(width))
                                                        .max_h(px(120.))
                                                        .overflow_hidden()
                                                        .child(markdown_view(
                                                            "embedded-attachment",
                                                            format!("![](<{src}>)"),
                                                            p,
                                                            scale,
                                                        ))
                                                        .into_any_element(),
                                                )
                                            } else {
                                                None
                                            };
                                            if let Some(image) = image {
                                                let full = full.or(preview);
                                                let label: SharedString = file.name.clone().into();
                                                let desktop = entity.downgrade();
                                                let attachment = if links.is_empty() {
                                                    file.name.clone()
                                                } else {
                                                    format!("Attachment {}: {}", i + 1, file.name)
                                                };
                                                let attach = file
                                                    .src
                                                    .as_deref()
                                                    .and_then(markdown::local_image_path)
                                                    .or_else(|| markdown::local_image_path(src))
                                                    .map(|path| images::attach_thumbnail(path, desktop.clone()));
                                                let trigger = action(("image", i), "Image attachment")
                                                    .w(px(width))
                                                    .h(px(120.))
                                                    .p_0()
                                                    .accessibility_label(attachment.clone())
                                                    .tooltip(attachment)
                                                    .child(
                                                        div()
                                                            .relative()
                                                            .group("attachable-image")
                                                            .size_full()
                                                            .rounded(px(8.))
                                                            .overflow_hidden()
                                                            .child(image)
                                                            .when(!links.is_empty(), |el| {
                                                                el.child(
                                                                    div()
                                                                        .absolute()
                                                                        .left(px(4.))
                                                                        .top(px(4.))
                                                                        .min_w(px(17.))
                                                                        .h(px(17.))
                                                                        .px(px(3.))
                                                                        .rounded(px(5.))
                                                                        .bg(p.amber)
                                                                        .text_color(p.bg)
                                                                        .text_size(px(11.))
                                                                        .line_height(px(17.))
                                                                        .child((i + 1).to_string()),
                                                                )
                                                            })
                                                            .children(attach),
                                                    )
                                                    .on_click(move |_, window, cx| {
                                                        if let Some(image) = &full {
                                                            image.open(
                                                                label.clone(),
                                                                desktop.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        } else if let Some(url) = &url {
                                                            cx.open_url(url);
                                                        }
                                                    });
                                                return images::ViewerTrigger(
                                                    (SharedString::from(format!("sent-image-{index}")), i).into(),
                                                    trigger,
                                                )
                                                .into_any_element();
                                            }
                                        }
                                        let name = if links.is_empty() {
                                            file.name.clone()
                                        } else {
                                            format!("{} {}", i + 1, file.name)
                                        };
                                        action(("file", i), "File attachment")
                                            .accessibility_label(name.clone())
                                            .label(format!(
                                                "{} · {}",
                                                activity::middle_cut(&name),
                                                match file.kind {
                                                    FileKind::Image => "Image",
                                                    FileKind::Pdf => "PDF",
                                                    _ => "Text",
                                                }
                                            ))
                                            .disabled(url.is_none())
                                            .on_click(move |_, _, cx| {
                                                if let Some(url) = &url {
                                                    cx.open_url(url);
                                                }
                                            })
                                            .into_any_element()
                                    }))))
                                    .children(user.pastes.iter().enumerate().map(|(i, text)| {
                                        let title = if links.is_empty() {
                                            "Pasted text".to_owned()
                                        } else {
                                            format!(
                                                "Attachment {}: Pasted text",
                                                user.files.len() + i + 1
                                            )
                                        };
                                        let label = format!(
                                            "Pasted text · {} lines · {} chars",
                                            text.split('\n').count(),
                                            text.encode_utf16().count()
                                        );
                                        let source = text.clone();
                                        let trigger = action(("read-paste", i), "Open the pasted text")
                                            .rounded_full()
                                            .bg(p.amber_bg)
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .when(!links.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .px(px(4.))
                                                                .rounded(px(4.))
                                                                .bg(p.amber)
                                                                .text_color(p.bg)
                                                                .text_size(px(11.))
                                                                .child(
                                                                    (user.files.len() + i + 1)
                                                                        .to_string(),
                                                                ),
                                                        )
                                                    })
                                                    .child(label),
                                            )
                                            .accessibility_label(title)
                                            .tooltip("Open the pasted text")
                                            .on_click(move |_, window, cx| {
                                                let source = source.clone();
                                                window.open_dialog(cx, move |dialog, window, _| {
                                                    dialog
                                                        .title("Pasted text")
                                                        .width(px(900.).min(window.viewport_size().width - px(48.)))
                                                        .child(
                                                            div()
                                                                .id("pasted-text-reader")
                                                                .overflow_y_scroll()
                                                                .role(Role::Document)
                                                                .max_h(
                                                                    (window.viewport_size().height
                                                                        - px(180.))
                                                                    .max(px(120.)),
                                                                )
                                                                .font_family(CODE_FONT)
                                                                .text_size(px(14.))
                                                                .line_height(px(22.))
                                                                .child(source.clone()),
                                                        )
                                                });
                                            });
                                        images::ViewerTrigger(
                                            ("sent-pasted-text", i).into(),
                                            trigger,
                                        )
                                    }))
                            }))
                            .when(!skills.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("sent-skills")
                                        .role(Role::List)
                                        .aria_label("Skills in this message")
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(4.))
                                        .children(skills.into_iter().enumerate().map(
                                            |(index, (name, path))| {
                                                let path = path.to_owned();
                                                div()
                                                    .id(("sent-skill", index))
                                                    .role(Role::ListItem)
                                                    .aria_label(format!("Skill {name}"))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .px(px(7.))
                                                    .text_size(
                                                        self.text_scale.size(TypeRole::Caption),
                                                    )
                                                    .child(
                                                        gpui_component::Icon::new(
                                                            IconName::BookOpen,
                                                        )
                                                        .small(),
                                                    )
                                                    .child(name.to_owned())
                                                    .tooltip(move |window, cx| {
                                                        gpui_component::tooltip::Tooltip::new(
                                                            path.clone(),
                                                        )
                                                        .build(window, cx)
                                                    })
                                            },
                                        )),
                                )
                            })
                            .when(!prompt.is_empty(), |el| {
                                let content = if links.is_empty() {
                                    self.markdown(
                                        row,
                                        index,
                                        entity,
                                        markdown::visible_source(current, row, false),
                                        false,
                                    )
                                } else {
                                    let (text, highlights) = linked_prompt(prompt, links, p);
                                    self.conversation_find.marked_text_with(
                                        &row.id,
                                        text.into(),
                                        p,
                                        highlights,
                                        &mut 0,
                                    ).into_any_element()
                                };
                                if stopped {
                                    el.child(div().opacity(0.58).child(content))
                                } else {
                                    el.child(content)
                                }
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_rich_tool(
        &self,
        tool: &Tool,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> AnyElement {
        if tool.replaced {
            return div().into_any_element();
        }
        let context = BlockContext {
            session_id: self.store.current.as_deref().unwrap_or_default(),
            palette: self.palette,
            text_scale: self.text_scale,
            desktop: entity.downgrade(),
            find: None,
        };
        if let Some(detail) = &tool.detail
            && let Some(card) = render_tool_card(
                &tool.id,
                detail,
                tool.result.as_deref(),
                tool.partial,
                &context,
            )
        {
            if let Some(find::TextMark::Find { query, reveal: Some(reveal), .. }) =
                self.conversation_find.text_mark(&tool.id)
            {
                return find::BlockFind {
                    desktop: entity.downgrade(),
                    row: tool.id.clone(),
                    query,
                    reveal,
                    palette: self.palette,
                }.decorate(card, true);
            }
            return card;
        }
        self.render_tool(tool, &[], row, index, entity)
    }

    pub(crate) fn relayed_card_target(&self, id: &str) -> Option<(&str, &str, bool)> {
        let transcript = &self.store.active.transcript;
        let index = [Kind::Permission, Kind::Tool]
            .into_iter()
            .find_map(|kind| transcript.lookup(kind, id))?;
        let relay = transcript.rows[index].relay.as_ref()?;
        let can_reply = !relay.gone
            && self
                .store
                .roster
                .iter()
                .any(|item| item.id == relay.from.session_id);
        Some((&relay.from.session_id, &relay.original, can_reply))
    }

    fn row_time(&self, row: &Row) -> Option<impl IntoElement> {
        let at = row.at?;
        let text = local_time::clock(at)?;
        Some(
            div()
                .ml_auto()
                .flex_none()
                .font_family(CODE_FONT)
                .text_size(self.text_scale.size(TypeRole::Caption))
                .text_color(self.palette.muted)
                .child(text),
        )
    }

    fn conversation_branch(
        &self,
        row: &Row,
        session: &str,
        entity: &Entity<Self>,
    ) -> Option<AnyElement> {
        let selected = self.store.selected()?;
        if !selected.caps.branch {
            return None;
        }
        let user = row.kind == Kind::User;
        let label = if user { "" } else { "Branch" };
        let tooltip = if user {
            "Branch from here: a new tab with this turn and everything before it"
        } else {
            "Branch from here: a new tab with the conversation up to this reply"
        };
        let button = action("branch-row", "Branch from here")
            .child(ConversationIcon(gpui_kit_assets::IconName::GitBranch, px(12.)))
            .when(!user, |button| button.child(label))
            .tooltip(tooltip)
            .disabled(!self.can_write());
        let button = if user {
            button.w(px(24.))
        } else {
            reply_action_style(button, self.palette)
        };
        let item = row.id.to_string();
        let session_id = session.to_owned();
        let desktop = entity.downgrade();
        let branch = move |worktree, cx: &mut App| {
            let _ = desktop.update(cx, |app, cx| {
                if app.is_selected(&session_id) && app.can_write() {
                    app.request(ClientMessage::Branch {
                        session_id: session_id.clone(),
                        item: item.clone(),
                        worktree,
                    });
                    cx.notify();
                }
            });
        };
        if selected.branch.is_none() {
            return Some(
                button
                    .on_click(move |_, _, cx| branch(None, cx))
                    .into_any_element(),
            );
        }
        Some(
            button
                .dropdown_menu(move |menu, _, _| {
                    let here = branch.clone();
                    let worktree = branch.clone();
                    menu.item(
                        PopupMenuItem::new("Branch here").on_click(move |_, _, cx| here(None, cx)),
                    )
                    .item(
                        PopupMenuItem::new("Branch in a new worktree").on_click(move |_, _, cx| {
                            worktree(Some(crate::protocol::LiteralBool::<true>), cx)
                        }),
                    )
                })
                .into_any_element(),
        )
    }

    /// Takes a queued message back: the server drops it, then its text fills the composer.
    fn edit_queued(&self, item: &str, text: SharedString, entity: &Entity<Self>) -> Button {
        let item = item.to_owned();
        let session = self.store.current.clone().unwrap_or_default();
        let entity = entity.downgrade();
        action("edit-queued", "Edit")
            .label("Edit")
            .tooltip("Take it back into the message box")
            .disabled(!self.can_write())
            .on_click(move |_, window, cx| {
                let (item, session, text) = (item.clone(), session.clone(), text.clone());
                let _ = entity.update(cx, |app, cx| {
                    if !app.is_selected(&session)
                        || !app.can_write()
                        || !app.request(ClientMessage::Unqueue {
                            session_id: session.clone(),
                            id: item.clone(),
                            then: ClientMessageUnqueueThen::Remove,
                        })
                    {
                        return;
                    }
                    // Filled only once the server confirms, so a message it already delivered is never doubled.
                    cx.spawn_in(window, async move |app, cx| {
                        for _ in 0..100 {
                            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                            let done = app.update_in(cx, |app, window, cx| {
                                if !app.is_selected(&session) {
                                    return true;
                                }
                                let transcript = &app.store.active.transcript;
                                let removed = transcript
                                    .reveal_index(&item)
                                    .is_none_or(|index| transcript.rows[index].removed_from_queue());
                                if removed {
                                    app.composer.update(cx, |editor, cx| {
                                        editor.set_value(text.clone(), window, cx);
                                        editor.focus(window, cx);
                                    });
                                    app.sync_composer_edit_text(cx);
                                }
                                removed
                            });
                            if done.unwrap_or(true) {
                                break;
                            }
                        }
                    })
                    .detach();
                });
            })
    }

    fn listen_in_web(&self, session: &str) -> Option<Button> {
        if !self.store.voice_on
            || self
                .store
                .settings
                .as_ref()
                .and_then(|settings| settings.perf.as_ref())
                == Some(&crate::protocol::PerfProfile::Lite)
        {
            return None;
        }
        let url = format!("{}/?resume={session}", self.web_url()?);
        Some(
            reply_action_style(action("listen-in-web", "Listen in web"), self.palette)
                .child(ConversationIcon(gpui_kit_assets::IconName::Volume2, px(12.)))
                .child("Listen")
                .tooltip("Open this conversation in the browser to listen")
                .on_click(move |_, _, cx| cx.open_url(&url)),
        )
    }

    fn render_cut_turn(&self, entity: &Entity<Self>) -> Option<impl IntoElement + use<>> {
        if self.store.active.transcript.status == crate::protocol::Status::Working {
            return None;
        }
        let session = self.store.current.as_deref()?;
        let cut = self.store.notifications.get(session)?.cut_turn.as_ref()?;
        Some(
            div()
                .id("cut-turn")
                .role(Role::Status)
                .aria_label("Interrupted turn")
                .mt(px(12.))
                .max_w(px(1000.))
                .text_color(self.palette.muted)
                .text_size(self.text_scale.size(TypeRole::Caption))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(div().child(cut.note.clone()))
                .child(
                    request_button(
                        "resume-turn",
                        if cut.pending { "Resuming…" } else { "Resume" },
                        session,
                        entity,
                        |session_id| ClientMessage::ResumeTurn {
                            session_id,
                            style: None,
                        },
                    )
                    .bg(self.palette.soft)
                    .h(px(22.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(self.text_scale.size(TypeRole::Meta))
                    .disabled(cut.pending || !self.can_write()),
                )
                .when(cut.pending, |el| {
                    el.child(
                        request_button(
                            "stop-resuming",
                            "Stop",
                            session,
                            entity,
                            |session_id| ClientMessage::Interrupt { session_id },
                        )
                        .bg(self.palette.soft)
                        .disabled(!self.can_write()),
                    )
                }),
        )
    }

    fn render_conversation_notices(
        &self,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.panel_ui.expanded {
            return None;
        }
        let session = self.store.current.as_deref()?;
        let title = self.store.selected()?;
        let notices: Vec<_> = self
            .store
            .notifications
            .get(session)?
            .heads_ups
            .iter()
            .filter(|notice| self.conversation_owns_heads_up(notice))
            .filter(|notice| {
                let id = notice
                    .action
                    .as_ref()
                    .filter(|action| {
                        notice.id.starts_with("perm:")
                            && action.kind == crate::protocol::HeadsUpActionKind::Review
                    })
                    .map(|action| action.target.as_str())
                    .or_else(|| {
                        notice
                            .ask
                            .as_ref()
                            .filter(|ask| ask.session_id == session)
                            .map(|ask| ask.id.as_str())
                    });
                !id.and_then(|id| self.store.active.transcript.lookup(Kind::Permission, id))
                    .is_some_and(|index| {
                        self.store.active.transcript.rows[index]
                            .permission
                            .as_ref()
                            .is_some_and(|permission| permission.simple)
                            && self.list.bounds_for_item(index).is_some_and(|bounds| {
                                let viewport = self.list.viewport_bounds();
                                bounds.top() < viewport.bottom() && bounds.bottom() > viewport.top()
                            })
                    })
            })
            .collect();
        if notices.is_empty() {
            return None;
        }
        let p = self.palette;
        let lead = notices
            .iter()
            .find(|notice| notice.need)
            .copied()
            .unwrap_or(notices[0]);
        Some(notices::NoticeStack {
            session: session.into(),
            title: title.name.clone().into(),
            title_font: self.panel_ui.preferences.app_font(),
            title_controls: px(48.
                + if title.remote.is_some() { 91. } else { 0. }
                + title
                    .branch
                    .as_ref()
                    .map_or(0., |branch| 26. + branch.chars().count() as f32 * 7.)),
            title_row: self.title_row_bounds.get(),
            below_history: self.opening.is_none()
                && self.store.active.older.is_some()
                && self.list.logical_scroll_top().item_ix == 0
                && !self.store.active.transcript.rows.is_empty(),
            narrow,
            palette: p,
            size: px(13.),
            summary: lead.text.clone(),
            can_show_solo: self
                .conversation_scroll
                .notice_session_opened
                .is_some_and(|opened| opened.elapsed() >= std::time::Duration::from_millis(1500)),
            content: notices
                .into_iter()
                .map(|notice| {
                    let id = notice.id.clone();
                    let session = session.to_owned();
                    (
                        id.clone(),
                        div()
                            .id((ElementId::from("notice"), SharedString::from(id.clone())))
                            .role(Role::Group)
                            .aria_label(notice.text.clone())
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .size(px(6.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(if notice.need { p.accent } else { p.muted }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when(notice.need, |el| {
                                        el.text_color(p.ink).font_weight(FontWeight::MEDIUM)
                                    })
                                    .child(notice.text.clone()),
                            )
                            .when(!notice.detail.is_empty(), |el| {
                                el.child(reader_button(
                                    "notice-detail",
                                    "Details",
                                    "Notice",
                                    notice.detail.clone().into(),
                                    p,
                                    self.text_scale.multiplier(),
                                ))
                            })
                            .children(self.render_notice_controls(notice, &session, cx))
                            .when(notice.dismissable, |el| {
                                el.child(
                                    action(
                                        (
                                            ElementId::from("dismiss-notice"),
                                            SharedString::from(id.clone()),
                                        ),
                                        "Dismiss",
                                    )
                                    .icon(IconName::Close)
                                    .tooltip("Dismiss")
                                    .disabled(!self.can_write())
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            if app.is_selected(&session)
                                                && app.can_write()
                                                && app.request(ClientMessage::Dismiss {
                                                    session_id: session.clone(),
                                                    id: id.clone(),
                                                })
                                                && let Some(notices) =
                                                    app.store.notifications.get_mut(&session)
                                            {
                                                notices.heads_ups.retain(|notice| notice.id != id);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .into_any_element(),
                    )
                })
                .collect(),
        })
    }
}

#[derive(IntoElement)]
struct ReplyActions {
    reply: gpui::Stateful<gpui::Div>,
    content: AnyElement,
    gutter: AnyElement,
    measure: (SharedString, f32),
    viewport_top: gpui::Pixels,
    reading: bool,
    floating: bool,
    capture_hover: bool,
}

impl RenderOnce for ReplyActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state("reply-toolbar-focus", cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let fade = window.use_keyed_state("reply-toolbar-hover", cx, |_, _| {
            crate::theme::HoverFade::default()
        });
        // One bit per hover region; a shared bool lost the race when the pointer crossed from reply to toolbar.
        let regions = window.use_keyed_state("reply-toolbar-regions", cx, |_, _| 0u8);
        let forced = self.reading
            || self.capture_hover
            || focus.contains_focused(window, cx)
            || window.last_input_was_touch();
        let opacity = fade.update(cx, |state, cx| {
            state.opacity(forced || state.hovered, window, cx)
        });
        let gutter_offset = window.use_keyed_state("reply-gutter-offset", cx, |_, _| px(1.));
        let top = *gutter_offset.read(cx);
        let viewport_top = self.viewport_top;
        // The web floats Read beside the reply's first line (`.say>.ird`, 1 px margin), then keeps it sticky.
        let natural_top = if opacity > 0. || forced { px(1.) } else { top };
        let watch = move |bit: u8| {
            let regions = regions.clone();
            let fade = fade.clone();
            move |hovered: &bool, window: &mut Window, cx: &mut App| {
                let mask = regions.update(cx, |mask, _| {
                    if *hovered { *mask |= bit } else { *mask &= !bit }
                    *mask
                });
                fade.update(cx, |state, _| state.hovered = mask != 0);
                window.refresh();
            }
        };
        let content_width = (opacity > 0. || forced)
            .then(|| reading::reply_content_width(&self.measure.0, self.measure.1, window))
            .flatten();
        let gutter = div()
            .when(opacity > 0. || forced, |gutter| {
                gutter.on_children_prepainted(move |children, window, cx| {
                    if let Some(content) = children.first() {
                        let next = (viewport_top + top - content.top() + px(72.)).max(natural_top);
                        if (next - top).abs() >= px(1.) {
                            gutter_offset.update(cx, |offset, _| *offset = next);
                            window.request_animation_frame();
                        }
                    }
                })
            })
            .id("reply-gutter")
            .absolute()
            .top(top)
            .right(px(-64.))
            .w(px(56.))
            .opacity(opacity)
            .on_hover(watch(1))
            .child(self.gutter);
        self.reply
            .track_focus(&focus)
            .on_hover(watch(2))
            .child(
                div()
                    .id("reply-toolbar")
                    .role(Role::Toolbar)
                    .aria_label("Reply actions")
                    .when(self.floating, |el| {
                        el.absolute().top(gpui::relative(1.)).left_0().right_0()
                    })
                    .opacity(opacity)
                    .on_hover(watch(4))
                    .child(self.content),
            )
            .child(match content_width {
                // A box as wide as the reply's widest block; the gutter hangs off its right edge.
                Some(width) => div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(width)
                    .max_w_full()
                    .child(gutter)
                    .into_any_element(),
                None => gutter.into_any_element(),
            })
    }
}

fn reader_button(
    id: &'static str,
    label: &'static str,
    title: &'static str,
    source: SharedString,
    palette: crate::theme::Palette,
    scale: f32,
) -> Button {
    action(id, label)
        .label(label)
        .tooltip(label)
        .on_click(move |_, window, cx| {
            open_reader(title, source.clone(), palette, scale, window, cx);
        })
}

fn trailing_disclosure(
    key: SharedString,
    label: SharedString,
    open: bool,
    row: &Row,
    index: usize,
    entity: &Entity<Desktop>,
    head: impl IntoElement,
) -> Button {
    disclosure_button(key, label, open, row, index, entity)
        .child(head)
        .child(DisclosureChevron {
            open,
            icon: IconName::ChevronRight,
            degrees: 90.,
            ms: 200,
            size: 10.,
        })
}

pub(crate) fn open_reader(
    title: &'static str,
    source: SharedString,
    palette: crate::theme::Palette,
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, window, _| {
        dialog.title(title).width(px(1000.)).child(
            div()
                .id("reader-scroll")
                .role(Role::Document)
                .aria_label(title)
                .overflow_y_scroll()
                .max_h((window.viewport_size().height - px(180.)).max(px(120.)))
                .pr(px(8.))
                .child(markdown_view("reader-text", source.clone(), palette, scale)),
        )
    });
}

pub(crate) fn file_location(raw: &str) -> (String, Option<usize>) {
    let raw = raw.trim().strip_prefix("file://").unwrap_or(raw.trim());
    if let Some((path, line)) = raw.rsplit_once("#L")
        && let Ok(line) = line.split('-').next().unwrap_or_default().parse()
    {
        return (path.to_owned(), Some(line));
    }
    let Some((stem, number)) = raw.rsplit_once(':') else {
        return (raw.into(), None);
    };
    let Ok(number) = number.parse::<usize>() else {
        return (raw.into(), None);
    };
    match stem
        .rsplit_once(':')
        .and_then(|(path, line)| Some((path, line.parse::<usize>().ok()?)))
    {
        Some((path, line)) => (path.into(), Some(line)),
        None => (stem.into(), Some(number)),
    }
}

fn linked_prompt(
    text: &str,
    links: &[TextLink],
    palette: crate::theme::Palette,
) -> (String, Vec<(std::ops::Range<usize>, HighlightStyle)>) {
    let mut offsets = vec![None; text.encode_utf16().count() + 1];
    let mut unit = 0;
    for (offset, ch) in text.char_indices() {
        offsets[unit] = Some(offset);
        unit += ch.len_utf16();
    }
    offsets[unit] = Some(text.len());
    let mut links = links.iter().collect::<Vec<_>>();
    links.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut displayed = String::with_capacity(text.len());
    let mut highlights = Vec::with_capacity(links.len());
    let mut last = 0;
    for link in links {
        let offset = |index: f64| {
            (index >= 0. && index.fract() == 0.).then_some(())?;
            offsets.get(index as usize).copied().flatten()
        };
        let (Some(start), Some(end)) = (offset(link.start), offset(link.end)) else {
            continue;
        };
        if start < last || end <= start {
            continue;
        }
        displayed.push_str(&text[last..start]);
        let begin = displayed.len();
        displayed.push_str(&text[start..end]);
        highlights.push((
            begin..displayed.len(),
            HighlightStyle {
                background_color: Some(palette.amber_bg),
                ..Default::default()
            },
        ));
        displayed.push('\u{2009}');
        let badge = displayed.len();
        use std::fmt::Write as _;
        let _ = write!(displayed, "\u{2009}{}\u{2009}", link.at + 1.);
        highlights.push((
            badge..displayed.len(),
            HighlightStyle {
                background_color: Some(palette.amber),
                color: Some(palette.bg),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        ));
        last = end;
    }
    displayed.push_str(&text[last..]);
    let mentions: Vec<_> = markdown::mention_spans(&displayed)
        .filter(|span| {
            !highlights
                .iter()
                .any(|(link, _)| span.start < link.end && link.start < span.end)
        })
        .map(|span| {
            (
                span,
                HighlightStyle {
                    color: Some(palette.accent_text),
                    ..Default::default()
                },
            )
        })
        .collect();
    highlights.extend(mentions);
    highlights.sort_by_key(|(range, _)| range.start);
    (displayed, highlights)
}

fn action(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::new(id).cursor_pointer()
        .small()
        .ghost()
        .compact()
        .accessibility_label(label)
}

fn reply_action_style(button: Button, palette: crate::theme::Palette) -> Button {
    button
        .xsmall()
        .h(px(24.))
        .px(px(7.))
        .gap(px(9.))
        .text_size(px(12.))
        .text_color(palette.appearance.color("--faint").unwrap_or(palette.muted))
        .hover(move |style| style.text_color(palette.ink).bg(palette.soft))
}

fn is_prompt_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, byte)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

#[derive(IntoElement)]
struct CopyButton {
    id: &'static str,
    label: &'static str,
    text: SharedString,
    palette: Option<crate::theme::Palette>,
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use std::time::{Duration, Instant};
        let state = window.use_keyed_state(self.id, cx, |_, _| None::<Instant>);
        let copied = state.read(cx).is_some_and(|until| until > Instant::now());
        let code = self.id == "copy-code";
        let duration = Duration::from_millis(if code { 1200 } else { 1400 });
        let button = action(self.id, self.label);
        let button = match self.palette {
            Some(palette) => reply_action_style(button, palette),
            None => button,
        };
        button
            .tooltip(self.label)
            .accessibility_label(if copied { "Copied" } else { self.label })
            .when(!code, |el| {
                el.icon(if copied {
                    IconName::Check
                } else {
                    IconName::Copy
                })
            })
            .when(matches!(self.id, "copy-code" | "copy-reply"), |el| {
                el.label(if copied { "Copied" } else { "Copy" })
            })
            // Room for "Copied" so the buttons beside it stay put.
            .when(code, |el| el.min_w(px(60.)))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text.to_string()));
                state.update(cx, |until, cx| {
                    let expires = Instant::now() + duration;
                    *until = Some(expires);
                    cx.notify();
                    let timer = cx.background_executor().timer(duration);
                    cx.spawn(async move |state, cx| {
                        timer.await;
                        let _ = state.update(cx, |until, cx| {
                            if *until == Some(expires) {
                                *until = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                });
            })
    }
}

fn copy_button(id: &'static str, label: &'static str, text: SharedString) -> CopyButton {
    CopyButton { id, label, text, palette: None }
}

fn toggle_button(
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    open: bool,
    row: &Row,
    index: usize,
    entity: &Entity<Desktop>,
) -> Button {
    let label = label.into();
    disclosure(key, label.clone(), open, row, index, entity).child(div().truncate().child(label))
}

fn disclosure(
    key: impl Into<SharedString>,
    label: SharedString,
    open: bool,
    row: &Row,
    index: usize,
    entity: &Entity<Desktop>,
) -> Button {
    disclosure_button(key, label, open, row, index, entity).child(DisclosureChevron {
        open,
        icon: IconName::ChevronRight,
        degrees: 90.,
        ms: 200,
        size: 12.,
    })
}

fn disclosure_button(
    key: impl Into<SharedString>,
    label: SharedString,
    open: bool,
    row: &Row,
    index: usize,
    entity: &Entity<Desktop>,
) -> Button {
    let key = key.into();
    let id = row.id.clone();
    let weak = entity.downgrade();
    action((ElementId::from("expand"), key.clone()), "Details")
        .accessibility_label(label)
        .toggled(open)
        .on_click(move |_, _, cx| {
            let _ = weak.update(cx, |app, cx| toggle_disclosure(app, index, &id, &key, cx));
        })
}

fn toggle_disclosure(
    app: &mut Desktop,
    index: usize,
    id: &str,
    key: &SharedString,
    cx: &mut Context<Desktop>,
) {
    let Some(row) = app
        .store
        .active
        .transcript
        .rows
        .get_mut(index)
        .filter(|row| row.id.as_ref() == id)
    else {
        return;
    };
    if !row.open.remove(key) {
        row.open.insert(key.clone());
    }
    if key.as_ref() == "activity" {
        row.activity_changed_at = Some(std::time::Instant::now());
    }
    app.list.pause_following_tail();
    app.list.remeasure_items(index..index + 1);
    cx.notify();
}

#[derive(IntoElement)]
struct DisclosureChevron {
    open: bool,
    icon: IconName,
    degrees: f32,
    ms: u64,
    size: f32,
}

impl RenderOnce for DisclosureChevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use std::time::{Duration, Instant};
        let state = window.use_keyed_state("disclosure-chevron", cx, |_, _| (self.open, None));
        let duration = Duration::from_millis(self.ms);
        let transition = state.update(cx, |(open, started), _| {
            if *open != self.open {
                *open = self.open;
                *started = Some(Instant::now());
            }
            started.map(|at| at.elapsed())
        });
        let target = f32::from(u8::from(self.open));
        let progress = if let Some(elapsed) =
            transition.filter(|time| *time < duration && !cx.reduce_motion())
        {
            window.request_animation_frame();
            let t = crate::theme::bezier(
                crate::theme::OUT,
                elapsed.as_secs_f32() / duration.as_secs_f32(),
            );
            if self.open { t } else { 1. - t }
        } else {
            target
        };
        gpui_component::Icon::new(self.icon)
            .size(px(self.size))
            .text_color(cx.theme().muted_foreground)
            .transform(gpui::Transformation::rotate(gpui::radians(
                (self.degrees * progress).to_radians(),
            )))
    }
}

fn request_button(
    id: &'static str,
    label: &'static str,
    session: &str,
    entity: &Entity<Desktop>,
    message: impl Fn(String) -> ClientMessage + 'static,
) -> Button {
    let session = session.to_owned();
    let entity = entity.downgrade();
    action(id, label).label(label).on_click(move |_, _, cx| {
        let _ = entity.update(cx, |app, cx| {
            if !app.is_selected(&session) {
                return;
            }
            if app.can_write() {
                app.request(message(session.clone()));
            } else if !app.store.connected() {
                app.store.notice = Some("Not connected".into());
            }
            cx.notify();
        });
    })
}

#[derive(IntoElement)]
struct DraftText {
    session: String,
    desktop: gpui::WeakEntity<Desktop>,
    text: SharedString,
    prefix: &'static str,
    tooltip: &'static str,
    icon_only: bool,
}

impl RenderOnce for DraftText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("draft-text-status", cx, |_, _| None::<&'static str>);
        let label = state.read(cx).unwrap_or("Send to chat");
        let button = action("draft-text", "Send to chat");
        let button = self.desktop.upgrade().map_or_else(
            || action("draft-text", "Send to chat"),
            |app| reply_action_style(button, app.read(cx).palette),
        );
        button
            .child(ConversationIcon(gpui_kit_assets::IconName::ArrowDownToLine, px(12.)))
            .when(!self.icon_only, |button| button.child(label))
            .when(self.icon_only, |button| button.size(px(22.)).px_0())
            .tooltip(self.tooltip)
            .on_click(move |_, window, cx| {
                let result = if self.text.trim().is_empty() {
                    "Nothing to send"
                } else if self
                    .desktop
                    .update(cx, |app, cx| {
                        if !app.is_selected(&self.session) {
                            return false;
                        }
                        app.attach_text(format!("{}{}", self.prefix, self.text), window, cx);
                        true
                    })
                    .unwrap_or(false)
                {
                    "Added"
                } else {
                    "No composer open"
                };
                state.update(cx, |value, cx| {
                    *value = Some(result);
                    cx.notify();
                    let ms = if result == "Added" { 1200 } else { 2600 };
                    cx.spawn(async move |state, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(ms))
                            .await;
                        let _ = state.update(cx, |value, cx| {
                            if *value == Some(result) {
                                *value = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                });
            })
    }
}

fn draft_reply(session: &str, reply: SharedString, entity: &Entity<Desktop>) -> DraftText {
    DraftText {
        session: session.to_owned(),
        desktop: entity.downgrade(),
        text: reply,
        prefix: "Your earlier reply:\n\n",
        tooltip: "Attach this reply to your message",
        icon_only: false,
    }
}
