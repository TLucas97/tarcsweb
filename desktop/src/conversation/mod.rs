use crate::i18n::{tr, trf};
mod activity;
mod advisor;
mod find;
mod handoff;
pub(crate) mod images;
pub(crate) mod local_time;
pub(crate) mod markdown;
mod pairing;
pub(crate) use pairing::PairDraftEditors;
mod memory;
mod notes;
mod notices;
mod practice;
mod reading;
mod receipt;
mod recovery;
mod rows;
mod scroll;
mod shown;
mod stretch;
mod robot_director;
mod working;

pub(crate) use find::ConversationFind;
pub(crate) use images::{open_image_focus, open_viewer as open_conversation_image};
pub(crate) use markdown::{local_image_path, markdown_view, tool_image_thumbnail};
pub(crate) use markdown::open_app_link;
pub(crate) use notices::PluginAttachment;
pub(crate) use notices::notice_rows;
pub(crate) use practice::{PracticeUi, mark_label as practice_mark_label, secondary as practice_secondary};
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
    theme::{
        CODE_FONT, ConversationIcon, TypeRole,
        focus_overlay::{FocusMode, FocusOverlay, open_focus},
    },
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClipboardItem, Context, ElementId, Entity,
    FontWeight, HighlightStyle, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, StyledText, Window,
    accesskit::Live, div, image_cache, img, list, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};
use markdown::browser_url;
use rows::{Activity, Tool};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

type PermissionVisibility = Rc<RefCell<Vec<(i64, crate::shell::VisiblePermission)>>>;

// The cards under the transcript (group note, narrow working, handoff): 8px between them. The last reply's action row
// leaves about 50px above; FOOTER_BELOW plus the 30px working slot leaves 40px below (measured, round 4).
const FOOTER_GAP: f32 = 8.;
const FOOTER_BELOW: f32 = 10.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplyListen {
    Listen,
    Preparing,
    Stop,
    Replay,
}

#[derive(IntoElement)]
struct NavigationAnchor {
    rise: f32,
    desktop: gpui::WeakEntity<Desktop>,
    pill: gpui::Div,
}

impl RenderOnce for NavigationAnchor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        div().absolute().children(self.desktop.upgrade().map(|desktop| {
            let bottom = desktop.read(cx).bottom_obstruction(window) + px(14. - self.rise);
            gpui::deferred(
                gpui::anchored()
                    .anchor(gpui::Anchor::BottomLeft)
                    .position(gpui::point(px(0.), viewport.height - bottom))
                    .child(self.pill.w(viewport.width)),
            )
        }))
    }
}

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
    ) -> AnyElement {
        let row_entity = cx.entity();
        let palette = self.palette;
        // No list this frame (start page, practice, loading) means no fades; the list's layout sets them again.
        self.conversation_scroll.edges.set([None, None]);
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
        if self.store.current.is_some() || !self.store.connected() {
            self.conversation_scroll.start_fetched.set(false);
        } else if self.stress.is_none() && !self.conversation_scroll.start_fetched.replace(true) {
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |app, _| {
                    if app.store.current.is_none() {
                        app.request(ClientMessage::ListPast { fresh: Some(true) });
                    }
                });
            });
        }
        let row_count = transcript.rows.len();
        let total = row_count + self.outgoing_rows().count();
        let measured = self.list.item_count();
        if total != measured {
            self.list.splice(row_count.min(measured)..measured, total - row_count);
        }
        for id in transcript.refolded.take() {
            if let Some(index) = transcript.lookup(Kind::Tool, &id) {
                self.list.remeasure_items(index..index + 1);
            }
        }
        let pt_br = crate::i18n::pt_br();
        if self.conversation_scroll.pt_br.replace(pt_br) != pt_br {
            self.list.remeasure_items(0..total);
        }
        if let Some((id, mut anchor)) = self.conversation_scroll.outgoing_anchor.take()
            && let Some(index) = transcript.lookup(Kind::User, &id)
        {
            anchor.item_ix = index;
            self.list.scroll_to(anchor);
        }
        // Practice mode is a Focus view over this column; the list keeps its place underneath.
        if let Some(practice) = self.render_practice(width, cx) {
            return practice;
        }
        let show_latest = self.conversation_scroll.updates_held || self.latest_is_far();
        let show_footer = self.show_footer();
        let footer_cards: Vec<AnyElement> = if show_footer {
            [
                self.render_group_notes(cx).map(IntoElement::into_any_element),
                narrow.then(|| self.render_working(true, cx)).flatten().map(IntoElement::into_any_element),
                self.render_handoff(cx).map(IntoElement::into_any_element),
            ]
            .into_iter()
            .flatten()
            .collect()
        } else {
            Vec::new()
        };
        // Footer cards sit between the list and the working strip, so the list's tail room for that strip goes unused.
        let compact_tail = self.heads_up_capture_open() || !footer_cards.is_empty();
        let bottom_padding = self.conversation_scroll.room.max(if compact_tail { px(12.) } else { scroll::BOTTOM_INSET });
        self.conversation_scroll.bottom_padding.set(bottom_padding);
        let card_width = width;
        let announcement = transcript.announcement.clone();
        let session = self.store.selected();
        let message = if matches!(self.store.connection, crate::state::ConnectionState::Disconnected) {
            session.map_or_else(
                || tr("Can't reach the local server. Retrying…").to_owned(),
                |session| trf("{name} · Can't reach the local server. Retrying…", &[("name", &session.name)]),
            )
        } else if !self.store.connected() {
            tr("Connecting to the local server…").to_owned()
        } else if self.opening.is_some() {
            session.map_or_else(
                || tr("Loading the conversation…").to_owned(),
                |session| trf("{name} · Loading the conversation…", &[("name", &session.name)]),
            )
        } else {
            String::new()
        };

        div()
            .id("conversation")
            .relative()
            .role(Role::Log)
            .aria_label(tr("Conversation"))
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
                    if event.is_middle_click() && !crate::shell::modal_open(window, cx) {
                        app.toggle_reading_lens(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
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
                            .child(div()
                                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                                .child(trf("Branched from {name}", &[("name", &parent.name)])))
                            .tooltip(tr("Open the conversation this one was branched from"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.select(id.clone(), window, cx);
                                cx.notify();
                            })),
                    )
                },
            )
            .children(self.render_conversation_notices(narrow, cx))
            .when(total == 0, |element| {
                if self.opening.is_none() && self.store.connected() {
                    return element.child(if let Some(session) = session {
                        self.render_fresh_conversation(session)
                    } else {
                        self.render_conversation_start(cx)
                    });
                }
                let empty = div()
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
                                    .gap(px(18.))
                                    .pt(px(16.))
                                    .w_full()
                                    .max_w(px(700.))
                                    .child(div().w(gpui::relative(0.46)).h(px(40.)).ml_auto()
                                        .rounded(px(12.)).bg(palette.line.opacity(0.7)))
                                    .children([[0.94, 0.88, 0.65], [0.92, 0.78, 0.52]].into_iter().enumerate()
                                        .flat_map(|(index, widths)| {
                                            let reply = div().flex().flex_col().gap(px(9.)).children(
                                                widths.map(|width| div().w(gpui::relative(width)).h(px(12.))
                                                    .rounded(px(4.)).bg(palette.line.opacity(0.7))),
                                            );
                                            [
                                                (index == 1).then(|| div().w(gpui::relative(0.27)).h(px(14.))
                                                    .rounded(px(4.)).bg(palette.line.opacity(0.7))),
                                                Some(reply),
                                            ].into_iter().flatten()
                                        })),
                            )
                        });
                let Some(opened) = self.opening else {
                    return element.child(empty);
                };
                let reduced = cx.reduce_motion() || self.lite_mode();
                let elapsed = opened.elapsed().as_secs_f32();
                let opacity = if elapsed < 0.2 { 0. } else if reduced { 1. } else {
                    crate::theme::bezier(crate::theme::OUT, ((elapsed - 0.2) / 0.24).min(1.))
                };
                element.child(empty.opacity(opacity).children(
                    (opacity < 1. && self.window_visible).then(|| {
                        gpui::canvas(|_, _, _| (), |_, _, window, _| window.request_animation_frame())
                            .absolute().size_0()
                    }),
                ))
            })
            .when(total > 0, |element| {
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
                        .children(self.inline_reading_visibility().map(|visible| {
                            // A bottom-aligned list can report its end sentinel as the scroll top.
                            gpui::canvas(|_, _, _| (), move |_, _, _, _| visible.set(false))
                                .absolute()
                                .inset_0()
                        }))
                        .child(
                            list(self.list.clone(), move |index, _, cx| {
                                let app = row_entity.read(cx);
                                let row = app.render_row(
                                    index,
                                    &row_entity,
                                    row_visibility.as_ref(),
                                    card_width,
                                    viewport_top,
                                    narrow,
                                    cx,
                                );
                                image_cache(image_cache_entity.clone())
                                    .w_full()
                                    .child(if index == 0 && row_count > 0 && app.opening.is_none() {
                                        // Keep the top slot below the opaque edge of the transcript fade.
                                        div()
                                            .w_full()
                                            .pt(px(48.))
                                            .child(app.history_top(&row_entity, cx))
                                            .child(row)
                                            .into_any_element()
                                    } else {
                                        row
                                    })
                                    .into_any_element()
                            })
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .pb(bottom_padding),
                        )
                        .child({
                            // The shell paints these bands from the backdrop (Parts::edge_fades), after this part.
                            let edges = self.conversation_scroll.edges.clone();
                            gpui::canvas(move |bounds, _, _| {
                                let top = px(72.).min(bounds.size.height / 3.);
                                let bottom = if compact_tail { px(20.) } else { scroll::BOTTOM_FADE };
                                let band = |y, height| gpui::Bounds::new(gpui::point(bounds.left(), y), gpui::size(bounds.size.width, height));
                                edges.set([
                                    Some(crate::theme::fades::Edge { band: band(bounds.top(), top), opaque_top: true }),
                                    Some(crate::theme::fades::Edge { band: band(bounds.bottom() - bottom, bottom), opaque_top: false }),
                                ]);
                            }, |_, _, _, _| {})
                            .absolute()
                            .inset_0()
                        })
                )
            })
            .when(!footer_cards.is_empty(), |el| {
                let footer = self.conversation_scroll.footer.clone();
                el.child(
                    div().relative().flex_none().flex().flex_col().gap(px(FOOTER_GAP)).pb(px(FOOTER_BELOW))
                        .children(footer_cards)
                        .child(gpui::canvas(move |bounds, _, _| {
                            footer.set((footer.get().0, bounds.size.height));
                        }, |_, _, _, _| {}).absolute().inset_0()),
                )
            })
            .children((total > 0).then(|| self.conversation_navigation(show_latest, cx)).flatten())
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
            // In the chat, so a linked session's new ask is heard even with the Linked tab closed.
            .children(session.filter(|session| !crate::panels::pairing::controls(session).is_empty())
                .map(|session| self.linked_announcement(session)))
            .into_any_element()
    }

    fn history_top(&self, entity: &Entity<Self>, cx: &App) -> impl IntoElement {
        let p = self.palette;
        let font_size = self.text_scale.reading_size(TypeRole::Meta);
        let control = div()
            .id("history-top")
            .ml(px(16.))
            .mr(px(64.))
            .max_w(px(1000.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .text_size(font_size)
            .text_color(p.faint);
        if self.store.active.history_loading {
            return control.role(Role::Status).child(tr("Loading earlier messages…"));
        }
        if self.store.active.older.is_none() {
            return control
                .role(Role::Splitter)
                .child(div().flex_1().h(px(1.)).bg(p.line))
                .child(tr("Start of conversation"))
                .child(div().flex_1().h(px(1.)).bg(p.line));
        }
        let failed = self.conversation_scroll.history_error.is_some();
        let label = if failed { "Retry" } else { tr("Older messages") };
        let desktop = entity.downgrade();
        control
            .role(Role::Status)
            .when(failed, |el| el.child(tr("Couldn't load earlier messages")))
            .child(
                action("older", label)
                    .rounded(px(6.))
                    .px(px(7.))
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .foreground(p.muted)
                            .hover(p.soft)
                            .active(p.hover),
                    )
                    .child(div().text_size(font_size).child(label))
                    .on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| app.load_history_page(None, window, cx));
                    }),
            )
    }

    fn start_mascot(&self) -> impl IntoElement {
        let accent = self.palette.accent;
        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
            let unit = 112. / 512.;
            let rect = |x, y, w, h| gpui::Bounds::new(
                bounds.origin + gpui::point(px(x * unit), px(y * unit)),
                gpui::size(px(w * unit), px(h * unit)),
            );
            for (column, (x, w)) in [(64., 132.), (200., 112.), (316., 132.)].into_iter().enumerate() {
                window.paint_quad(gpui::fill(rect(x, 69., w, 374.), gpui::rgb(0x252421)).corner_radii(px(2.)));
                let inset = if column == 0 { 13. } else { 3. };
                window.paint_quad(gpui::fill(rect(x + inset, 72., w - 16., 368.), gpui::rgb(0x383530)).corner_radii(px(1.5)));
                for seam in [210., 313.] {
                    window.paint_quad(gpui::fill(rect(x + 4., seam, w - 8., 9.), gpui::rgb(0x1a1916)));
                }
                for (row, y) in [158., 262., 364.].into_iter().enumerate() {
                    let lit = row == 1 && column == 1;
                    let d = if lit { 32. } else { 56. };
                    let tint = if lit { accent } else { gpui::rgb(0x201e1a).into() };
                    window.paint_quad(gpui::fill(rect(x + (w - d) / 2., y - d / 2., d, d), tint).corner_radii(px(d * unit / 2.)));
                }
            }
        }).size(px(112.)).flex_none()
    }

    fn render_fresh_conversation(&self, session: &crate::protocol::SessionSummary) -> AnyElement {
        let p = self.palette;
        div().id("fresh-conversation").flex_1().flex().items_end().px(px(16.)).pb(px(8.))
            .child(div().w_full().max_w(px(640.)).flex().items_center().gap(px(14.))
                .child(div().flex_none().child(self.start_mascot()))
                .child(div().min_w_0().flex().flex_wrap().items_baseline().gap(px(5.))
                    .text_size(px(16. * self.text_scale.multiplier())).text_color(p.muted)
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(tr("New session")))
                    .child(tr("in"))
                    .child(div().max_w_full().truncate().font_family(CODE_FONT).child(session.cwd.clone()))
                    .children(session.branch.as_ref().map(|branch| {
                        div().flex().min_w_0().gap(px(5.)).child(tr("on"))
                            .child(div().min_w_0().truncate().font_family(CODE_FONT).child(branch.clone()))
                    }))
                    .child(tr("Ask anything to start."))))
            .into_any_element()
    }

    fn render_conversation_start(&self, cx: &Context<Self>) -> AnyElement {
        use crate::protocol::DockState;
        let p = self.palette;
        let status = |session: &crate::protocol::SessionSummary| {
            if session.needs_you || session.state == DockState::Waiting { 0 }
            else if session.state == DockState::Done { 1 }
            else if session.state == DockState::Working { 2 }
            else if session.at_background() { 3 }
            else { 4 }
        };
        let mut open: Vec<_> = self.store.roster.iter()
            .filter(|session| self.store.tab_order.contains(&session.id)).collect();
        open.sort_by_key(|session| (status(session), std::cmp::Reverse(session.last_active)));
        let mut recent: Vec<_> = self.store.past_for_active_account()
            .filter(|session| !session.archived && !open.iter().any(|open| open.id == session.id)).collect();
        recent.sort_by(|a, b| b.last_modified.total_cmp(&a.last_modified));
        let mut by_folder = std::collections::BTreeMap::new();
        for (cwd, at) in open.iter().map(|s| (&s.cwd, s.last_active as f64))
            .chain(self.store.past_for_active_account().filter(|s| !s.archived).map(|s| (&s.cwd, s.last_modified)))
        {
            by_folder.entry(cwd).and_modify(|time: &mut f64| *time = time.max(at)).or_insert(at);
        }
        let mut folders: Vec<_> = by_folder.into_iter().collect();
        folders.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        let folder_name = |cwd: &str| {
            if cwd == self.store.home { "~".to_owned() }
            else { std::path::Path::new(cwd).file_name().map_or(cwd.to_owned(), |name| name.to_string_lossy().into_owned()) }
        };
        let ui = self.text_scale.size(TypeRole::Meta);
        let body = self.text_scale.size(TypeRole::Body);
        let bar = |label| div().px(px(4.)).pb(px(6.)).min_h(px(28.)).flex().items_center()
            .justify_between().text_size(ui).text_color(p.faint).child(label);
        let card = || div().flex().flex_col().gap(px(2.)).p(px(4.)).border_1().border_color(p.line)
            .rounded(px(13.)).bg(p.surface);
        let row = |id: String, name: &str, cwd: &str, state: String, icon: gpui_component::Icon, at_risk| {
            div().id((ElementId::from("start-session"), SharedString::from(id.clone())))
                .role(Role::Button).tab_stop(true).cursor_pointer()
                .min_h(px(40.)).px(px(10.)).py(px(7.)).rounded(px(9.))
                .flex().items_center().gap(px(12.)).text_size(body).text_color(p.ink)
                .hover(|style| style.bg(p.soft)).focus_visible(|style| style.bg(p.soft))
                .child(icon.size(px(16.)).text_color(p.faint))
                .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                .child(div().min_w_0().max_w(px(180.)).truncate().text_size(ui).text_color(p.faint).child(folder_name(cwd)))
                .child(div().flex_none().text_size(ui).text_color(if at_risk { p.accent_text } else { p.muted }).child(state))
                .on_click(cx.listener(move |app, _, window, cx| app.open_session(id.clone(), window, cx)))
        };
        let more = |id, label: SharedString| Button::new(id).cursor_pointer().label(label)
            .small().ghost().on_click(cx.listener(|app, _, window, cx| app.open_all_sessions(window, cx)));
        let chip = |id: ElementId| Button::new(id).ghost().h(px(34.)).pl(px(11.)).pr(px(13.))
            .bg(p.surface).rounded(px(9.)).border_1().border_color(p.line).cursor_pointer();
        let mut counts = [0; 5];
        for session in &open { counts[status(session)] += 1; }
        let states = [tr("need you"), "finished", "working", tr("with agents running"), "idle"];
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
        div().id("conversation-start").role(Role::Group).aria_label(tr("Start"))
            .tab_group().tab_index(0).flex_1().min_h_0().flex().flex_col().overflow_y_scroll().px(px(16.))
            .on_key_down(|event, window, cx| {
                match event.keystroke.key.as_str() {
                    "up" => window.focus_prev(cx),
                    "down" => window.focus_next(cx),
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(div().mt_auto().flex_none().w_full().max_w(px(640.)).pt(px(4.)).pb(px(12.))
                .flex().flex_col().gap(px(28.))
                .child(div().flex().items_center().gap(px(14.))
                    .child(div().flex_none().child(self.start_mascot()))
                    .child(div().min_w_0().flex().flex_col().gap(px(6.))
                        .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(tr("No session open")))
                        .child(div().id("start-status").role(Role::Status)
                            .flex().flex_wrap().gap(px(10.)).text_size(body).text_color(p.muted)
                            .when(open.is_empty(), |el| el.child(tr("Nothing is running.")))
                            .children([0, 2, 3, 1, 4].into_iter().filter(|&index| counts[index] > 0).map(|index| {
                                let label = if index == 0 && counts[index] == 1 { "needs you" } else { states[index] };
                                let ink = if index == 0 { p.accent_text } else { p.muted };
                                div().flex().items_center().gap(px(7.)).text_color(ink)
                                    .child(div().size(px(7.)).rounded_full().bg(ink))
                                    .child(format!("{} {}", counts[index], tr(label)))
                            })))))
                .when(!open.is_empty(), |layout| layout.child(div().child(bar(tr("Open now##sessions")))
                    .child(card()
                        .children(open.iter().take(6).map(|session| {
                            let index = status(session);
                            let state = match index {
                                0 => tr("Needs you"),
                                1 => tr("Finished"),
                                2 => tr("Working"),
                                3 if session.background => tr("Agents running"),
                                3 => tr("In the background"),
                                _ => tr("Idle"),
                            };
                            row(session.id.clone(), &session.name, &session.cwd, state.into(),
                                crate::dock::path_icon(12, "M6 2a4 4 0 1 0 0 8 4 4 0 1 0 0-8"), index == 0)
                        }))
                        .children((open.len() > 6).then(|| more("start-more", trf("{n} more open…", &[("n", &(open.len() - 6))]).into())))))))
                .child(div().child(bar(tr("New session in")))
                    .child(div().flex().flex_wrap().gap(px(8.))
                        .children(folders.into_iter().take(3).map(|(cwd, _)| {
                            let name = folder_name(cwd);
                            let cwd = cwd.clone();
                            chip((ElementId::from("start-folder"), SharedString::from(cwd.clone())).into())
                                .icon(IconName::Folder).label(name)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.open_folder(cwd.clone(), window, cx);
                                    cx.notify();
                                }))
                        }))
                        .child(chip(ElementId::from("start-other-folder")).icon(IconName::Plus).label(tr("Other folder"))
                            .on_click(cx.listener(|app, _, window, cx| app.open_all_folders(window, cx)))))
                .when(!recent.is_empty(), |layout| layout.child(div()
                    .child(bar(tr("Pick up again")).child(more("start-all-sessions", tr("All sessions").into())))
                    .child(card().children(recent.iter().take(5).map(|session| {
                        row(session.id.clone(), &session.name, &session.cwd,
                            crate::panels::relative_session_time(session.last_modified as i64, now),
                            crate::dock::path_icon(12, "M6 2a4 4 0 1 0 0 8 4 4 0 1 0 0-8M6 3.5V6l1.5 1"), false)
                    }))))))
            .into_any_element()
    }

    fn conversation_navigation(
        &self,
        latest: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.store.current.is_none() || self.opening.is_some() {
            self.conversation_scroll.navigation_entrance.set(None);
            return None;
        }
        let back = self.conversation_scroll.return_to.clone().filter(|_| !latest);
        if !latest && back.is_none() {
            self.conversation_scroll.navigation_entrance.set(None);
            return None;
        }
        let up = back.is_some();
        let entrance = &self.conversation_scroll.navigation_entrance;
        let (session, started) = match entrance.take() {
            Some((session, direction, started)) if direction == up && self.is_selected(&session) => (session, started),
            _ => (self.store.current.clone().unwrap_or_default(), std::time::Instant::now()),
        };
        entrance.set(Some((session, up, started)));
        let time = (started.elapsed().as_secs_f32() / 0.18).min(1.);
        let fade = crate::theme::bezier(crate::theme::OUT, time);
        let motion = !cx.reduce_motion() && !self.lite_mode() && self.window_visible;
        let rise = if motion { 6. * (1. - fade) } else { 0. };
        let (scale, press_animating) = self.conversation_scroll.navigation_press.sample(0.18, crate::theme::OUT, motion);
        let p = self.palette;
        let label: SharedString = match (up, self.conversation_scroll.updates) {
            (true, _) => tr("Back to where you were").into(),
            (_, 1) => tr("1 new update").into(),
            (_, count) if count > 1 => trf("{count} new updates", &[("count", &count)]).into(),
            _ if self.store.active.transcript.status == Status::Working => tr("Jump to live").into(),
            _ => tr("Jump to latest").into(),
        };
        let shadow_color = match p.appearance {
            crate::theme::Appearance::Light | crate::theme::Appearance::Mist => gpui::Hsla::from(gpui::rgb(0x3c321e)).opacity(0.55),
            crate::theme::Appearance::Dark | crate::theme::Appearance::Forest | crate::theme::Appearance::Kanagawa | crate::theme::Appearance::Flexoki | crate::theme::Appearance::Gruvbox | crate::theme::Appearance::Nord => gpui::black().opacity(0.88),
            crate::theme::Appearance::Carbon => gpui::black(),
        };
        let shadow = gpui::BoxShadow::new(px(0.), px(10.), shadow_color)
            .blur_radius(px(14.))
            .spread_radius(px(-10.));
        const UP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 10V2M2.5 5.5 6 2l3.5 3.5"/></svg>"#;
        const DOWN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 2v8M2.5 6.5 6 10l3.5-3.5"/></svg>"#;
        let glyph = gpui_component::Icon::empty()
            .data(if up { UP } else { DOWN })
            .size(px(12. * scale))
            .text_color(p.on_fill);
        Some(NavigationAnchor { rise, desktop: cx.weak_entity(), pill: div()
            .w_full()
            .flex()
            .justify_center()
            .opacity(fade)
            .children(((time < 1. || press_animating) && self.window_visible).then(|| {
                gpui::canvas(|_, _, _| (), |_, _, window, _| window.request_animation_frame())
                    .absolute().size_0()
            }))
            .child(div()
                .id(if up { "return-to-message" } else { "latest" })
                .role(Role::Button)
                .group("conversation-navigation")
                .tab_stop(true)
                .cursor_pointer()
                .flex()
                .items_center()
                .h(px(36.))
                .rounded_full()
                .focus_visible(|style| style.shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(0.), p.bg).spread_radius(px(2.)),
                    gpui::BoxShadow::new(px(0.), px(0.), p.accent_text).spread_radius(px(4.)),
                ]))
                .child(div().id("navigation-disc").flex().items_center().gap(px(8. * scale))
                    .h(px(36. * scale)).pl(px(14. * scale)).pr(px(16. * scale)).rounded_full()
                    .bg(p.fill).text_color(p.on_fill).text_size(self.text_scale.size(TypeRole::Ui) * scale)
                    .shadow(vec![shadow])
                    .group_hover("conversation-navigation", |style| style.bg(p.appearance.color("--fill-hover").unwrap_or(p.fill)))
                    .child(glyph).child(label))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|app, _, _, cx| {
                    if app.conversation_scroll.navigation_press.set(true, 0.18, crate::theme::OUT) {
                        cx.notify();
                    }
                }))
                .on_mouse_up(gpui::MouseButton::Left, cx.listener(|app, _, _, cx| {
                    if app.conversation_scroll.navigation_press.set(false, 0.18, crate::theme::OUT) {
                        cx.notify();
                    }
                }))
                .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(|app, _, _, cx| {
                    if app.conversation_scroll.navigation_press.set(false, 0.18, crate::theme::OUT) {
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |app, _, window, cx| {
                    if let Some(id) = &back {
                        app.conversation_scroll.clear_return_position(app.store.current.as_deref());
                        app.jump_to_conversation_item(id, window, cx);
                    } else {
                        app.navigate_conversation_latest(window, cx);
                    }
                    cx.notify();
                }))),
        }.into_any_element())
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
            || crate::shell::modal_open(window, cx)
        {
            return;
        }
        let mut delta = -event.delta.pixel_delta(px(20.)).y;
        if delta == px(0.) {
            return;
        }
        self.conversation_scroll.manual_scroll();
        self.list.pause_following_tail();
        // At the end, scroll_by starts after the last item instead of at the visible top.
        if delta < px(0.) && self.list.logical_scroll_top().item_ix == self.list.item_count() {
            delta -= viewport.size.height - self.conversation_scroll.bottom_padding.get();
        }
        self.scroll_list_by(delta);
        self.conversation_scrolled(window, cx);
        self.schedule_history_trim(cx);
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
        narrow: bool,
        cx: &App,
    ) -> AnyElement {
        let Some(row) = self.store.active.transcript.rows.get(index) else {
            let offset = index - self.store.active.transcript.rows.len();
            return self.outgoing_rows().nth(offset).map_or_else(
                || div().into_any_element(),
                |outgoing| div()
                    .id((ElementId::from("outgoing"), outgoing.message.id.clone()))
                    .w_full()
                    .pl(px(16.))
                    .pr(px(64.))
                    .py(px(8.))
                    .child(div().w_full().max_w(px(1080.))
                        .child(div().w_full().h(px(1.)).mt(px(16.)).mb(px(8.)).bg(self.palette.line))
                        .child(self.render_user(&outgoing.message, index, card_width, entity, Some(outgoing), cx)))
                    .into_any_element(),
            );
        };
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
            Kind::PairDraft | Kind::PairResult => self.render_pair_card(row, index, card_width, entity),
            Kind::User => self.render_user(row, index, card_width, entity, None, cx),
            Kind::Assistant => self.render_reply(row, index, entity, viewport_top, narrow, cx),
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
                .aria_label(row.text.split_once(" → ").map_or_else(|| format!("Switched from {}", row.text), |(from, to)| trf("Switched from {from} to {to}", &[("from", &from), ("to", &to)])))
                .flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .text_size(self.text_scale.reading_size(TypeRole::Caption))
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
            // Web `.pexit`: a background command that died right after starting, with its log one click away.
            Kind::Notice if row.summary.as_ref() == "proc-exit" => {
                let task = row.proc_task.clone();
                let label = row.text.clone();
                div()
                    .id("proc-exit")
                    .role(Role::Status)
                    .aria_label(label.clone())
                    .flex()
                    .max_w(px(1000.))
                    .min_h(px(26.))
                    .items_center()
                    .gap(px(8.))
                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
                    .text_color(palette.muted)
                    .child(gpui_component::Icon::new(gpui_kit_assets::IconName::CircleX).size(px(14.)).text_color(palette.red))
                    .child(div().min_w_0().truncate().child(label))
                    .children(self.row_time(row))
                    .children(task.zip(self.store.current.clone()).map(|(task, session)| {
                        let title = row.text.clone();
                        let entity = entity.clone();
                        action("proc-exit-log", "View log")
                            .h(px(22.)).px(px(7.)).rounded(px(6.))
                            .text_size(self.text_scale.reading_size(TypeRole::Meta))
                            .child(tr("View log"))
                            .on_click(move |_, window, cx| {
                                let _ = entity.update(cx, |app, cx| {
                                    app.open_process_log(session.clone(), task.clone(), title.clone(), window, cx);
                                });
                            })
                    }))
                    .into_any_element()
            }
            // Web `.prov-switch.lk-mark`: "Ana unlinked · 17:52", the time in the label's own size and color.
            Kind::Notice if row.summary.as_ref() == "link-mark" => {
                let label = match row.at.and_then(local_time::clock) {
                    Some(time) => format!("{} · {time}", row.text),
                    None => row.text.clone(),
                };
                div()
                    .id("link-mark")
                    .role(Role::Splitter)
                    .aria_label(label.replace(" · ", ", "))
                    .flex()
                    .w_full()
                    .max_w(px(1000.))
                    .items_center()
                    .gap(px(10.))
                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
                    .text_color(palette.muted)
                    .child(div().flex_1().h(px(1.)).bg(palette.line))
                    .child(div().min_w_0().truncate().child(label))
                    .child(div().flex_1().h(px(1.)).bg(palette.line))
                    .into_any_element()
            }
            Kind::Notice => {
                let (notice, wake_subject) = row.display_notice();
                div()
                .id("transcript-notice")
                .role(Role::Status)
                .aria_label(notice.clone())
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
                .text_size(self.text_scale.reading_size(TypeRole::Ui))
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
                    let highlights = wake_subject.map(|range| {
                        (range, HighlightStyle {
                            color: Some(palette.ink),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..Default::default()
                        })
                    });
                    let text = StyledText::new(SharedString::from(notice))
                        .with_highlights(highlights);
                    div().min_w_0().truncate().child(text).into_any_element()
                } else {
                    markdown_view(
                        "update",
                        notice,
                        palette,
                        self.text_scale.multiplier(),
                    )
                    .into_any_element()
                })
                .children(self.quiet_action(row, index, entity))
                .children(self.row_time(row))
                .into_any_element()
            }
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
                            .child(self.render_diff_frame(
                                detail,
                                &row.id,
                                None,
                                true,
                                self.text_scale.reading_size(TypeRole::Meta),
                                entity,
                            ))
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
                .aria_label(tr("Conversation error"))
                .text_color(palette.red)
                .child(row.text.clone())
                .when(
                    index + 1 == self.store.active.transcript.rows.len()
                        && self.store.active.transcript.status == Status::Idle
                        && !row.open.contains("error-recovery-used")
                        && !self.recovering_conversation_prompt(),
                    |el| el.child(div().flex().items_center().gap(px(2.))
                        .children(self.error_recovery(row, index, entity))
                        .child(copy_button("copy-error", "Copy error", row.text.clone().into()))),
                )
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
                .aria_label(trf("From {name}", &[("name", &name)]))
                .border_l_2()
                .border_color(palette.line)
                .pl(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(palette.muted)
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .child(trf("From {name}", &[("name", &name)]))
                        .when(relay.gone, |el| el.child(tr("No longer waiting")))
                        .child(
                            action("open-relay-source", "Open source conversation")
                                .label(tr("Open source"))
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
            .when_some(
                self.reader_mark(&row.id)
                    .and_then(|_| self.inline_reading_visibility()),
                |row, visible| {
                    let desktop = entity.downgrade();
                    row.on_mouse_down_out(move |event, window, cx| {
                        if event.button == gpui::MouseButton::Left && !crate::shell::modal_open(window, cx) {
                            let _ = desktop.update(cx, |app, cx| {
                                app.stop_conversation_reading();
                                cx.notify();
                            });
                        }
                    })
                    .child(
                        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                            let clipped = bounds.intersect(&window.content_mask().bounds);
                            visible.set(clipped.size.height > px(0.) && clipped.size.width > px(0.));
                        })
                        .absolute()
                        .inset_0(),
                    )
                },
            )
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
                    .max_w(px(1080.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .when(
                        self.conversation_scroll.divider.as_ref() == Some(&row.id),
                        |el| {
                            let at = row.at.and_then(local_time::clock);
                            let fading = self.conversation_scroll.divider_fade;
                            let fade = fading.map_or(0., |at| (at.elapsed().as_secs_f32() / 0.3).min(1.));
                            let coral = palette.appearance.color("--coral").unwrap_or(palette.accent).opacity(0.45);
                            el.child(
                                div()
                                    .id("new-messages")
                                    .role(Role::Splitter)
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .mb(px(8.))
                                    .opacity(1. - crate::theme::bezier([0.25, 0.1, 0.25, 1.], fade))
                                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.accent_text)
                                    .child(div().flex_none().w(px(18.)).h(px(1.)).bg(coral))
                                    .child(
                                        at.map_or_else(|| "New".into(), |at| trf("New · {at}", &[("at", &at)])),
                                    )
                                    .child(div().flex_1().h(px(1.)).bg(coral))
                                    .children((fading.is_some() && fade < 1. && self.window_visible).then(|| {
                                        gpui::canvas(|_, _, _| (), |_, _, window, _| window.request_animation_frame())
                                            .absolute().size_0()
                                    })),
                            )
                        },
                    )
                    .when((row.kind == Kind::User || row.wake) && index > 0
                        && self.conversation_scroll.divider.as_ref() != Some(&row.id), |el| {
                        el.child(div().w_full().h(px(1.)).mt(px(6.)).mb(px(8.)).bg(palette.line))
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
        narrow: bool,
        cx: &App,
    ) -> AnyElement {
        let palette = self.palette;
        let scale = self.text_scale.multiplier();
        let live = self.store.active.transcript.live == Some(index);
        let action_size = self.text_scale.reading_size(TypeRole::Meta);
        let current = self.store.current.as_deref().unwrap_or_default();
        let text = markdown::visible_source(current, row, live);
        let shown = text.shown.clone();
        let item = row.id.to_string();
        let capture_hover = self.conversation_scroll.capture_hover.as_ref() == Some(&row.id);
        let animate = !cx.reduce_motion() && !self.lite_mode() && self.window_visible;
        div()
            .id("assistant")
            .group("assistant-reply")
            .role(Role::Article)
            .aria_label(tr("Assistant reply"))
            .a11y_synthetic_children(move |tree| {
                if live {
                    tree.parent_node().set_live(Live::Polite);
                }
            })
            .flex()
            .flex_col()
            .gap(px(12.))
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
            .child(ReplySummary {
                summary: row.tldr.clone(),
                palette,
                scale,
                animate,
            })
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
            // Room so the receipt doesn't touch the action row under it.
            .children(row.receipt.clone().map(|data| div().pb(px(8.)).child(receipt::Receipt { data, palette, size: action_size })))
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
                let reading = self.reader_mark(&row.id).is_some();
                let row_id = row.id.clone();
                let desktop = entity.downgrade();
                let reader_source = raw.clone();
                let check = self.store.selected()
                    .is_some_and(|session| session.provider == Provider::Claude)
                    .then(|| {
                        transcript_action_style(
                            request_button(
                                "check",
                                "Check",
                                current,
                                entity,
                                reply_action_content(
                                    gpui_component::Icon::new(IconName::Check).size(px(14.)),
                                    "Check",
                                    action_size,
                                ),
                                move |session_id| ClientMessage::ClaimsCheck {
                                    session_id,
                                    reply_id: item.clone(),
                                },
                            ),
                            palette,
                            cx,
                        )
                        .tooltip(tr("Check factual claims in this reply"))
                        .into_any_element()
                    });
                let send = draft_reply(current, raw.clone(), action_size, entity);
                let listen_state = self.reply_listen(current, &row.id);
                let listen = (row.relay.is_none() && self.store.voice_on && !self.lite_mode())
                    .then(|| self.listen_button(current, row, listen_state, entity, cx));
                let listening = listen.is_some() && matches!(listen_state, ReplyListen::Preparing | ReplyListen::Stop);
                ReplyActions {
                    reply,
                    measure: (raw.clone(), scale),
                    reading,
                    listening,
                    compact_gutter: narrow,
                    capture_hover,
                    animate,
                    copy: CopyButton {
                        palette: Some(palette),
                        font_size: Some(action_size),
                        ..copy_button("copy-reply", "Copy message", raw.clone())
                    },
                    viewport_top,
                    floating: self.reader_mark(&row.id).is_none()
                        && index + 1 < self.store.active.transcript.rows.len(),
                    gutter: div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(4.))
                        .child(self.reading_toolbar(row.id.clone(), raw.clone(), entity, narrow))
                        .when(!reading, |el| {
                            el.child(images::ViewerTrigger(
                                "reply-reader-trigger".into(),
                                reply_action_style(
                                    action("read-reply", "Read full screen")
                                        .tooltip(tr("Read full screen"))
                                        .on_click(move |_, window, cx| {
                                            let _ = desktop.update(cx, |app, cx| {
                                                app.open_reply_reader(row_id.clone(), reader_source.clone(), window, cx);
                                            });
                                        }),
                                    palette,
                                )
                                .label("")
                                .child(div().text_size(px(16.)).child("⤢"))
                                .size(px(22.))
                                .px_0(),
                            ))
                        })
                        .into_any_element(),
                    send,
                    listen,
                    check,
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
        outgoing: Option<&crate::composer::outbox::Outgoing>,
        cx: &App,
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
        let decorative = p.appearance.color("--decor").unwrap_or(p.faint);
        let animate = !cx.reduce_motion() && self.window_visible && !self.lite_mode();
        let delivery = row.delivered_at.filter(|_| animate)
            .map_or(1., |at| crate::theme::bezier(crate::theme::OUT, (at.elapsed().as_secs_f32() / 0.24).min(1.)));
        let in_flight = outgoing.is_some_and(|row| row.in_flight());
        let (prompt, skills) = markdown::split_sent_skills(&row.text);
        div()
            .id("user")
            .role(Role::Article)
            .a11y_synthetic_children(move |tree| {
                if in_flight {
                    tree.parent_node().set_busy();
                }
            })
            .aria_label(if via {
                tr("Message from another agent")
            } else {
                tr("You")
            })
            .w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.))
            .when(via, |element| element.items_start())
            .children(outgoing.and_then(|row| self.outgoing_status(row, entity)))
            .children(details.and_then(|user| user.state).map(|status| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .when(queued, |el| el.flex_wrap())
                    .text_color(p.faint)
                    .text_size(self.text_scale.reading_size(TypeRole::Meta))
                    .when(
                        status == "Queued" || status == "Stopped before a reply",
                        |el| {
                            el.child(
                                gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
                                    let mut size = px(6.);
                                    if queued && animate && !cx.reduce_motion()
                                        && window.is_visible()
                                        && bounds.intersects(&window.content_mask().bounds)
                                    {
                                        static BREATH_START: std::sync::OnceLock<std::time::Instant> =
                                            std::sync::OnceLock::new();
                                        let phase = BREATH_START.get_or_init(std::time::Instant::now)
                                            .elapsed().as_secs_f32() % 3.2;
                                        let travel = 1. - (phase / 1.6 - 1.).abs();
                                        let ease = crate::theme::bezier([0.42, 0., 0.58, 1.], travel);
                                        size *= 0.85 + 0.3 * ease;
                                        crate::shell::part::mark_ambient_frame(window, cx);
                                        window.request_animation_frame();
                                    }
                                    let bead = gpui::Bounds::centered_at(bounds.center(), gpui::size(size, size));
                                    window.paint_quad(gpui::fill(bead, decorative)
                                        .corner_radii(if stopped { px(1.) } else { size / 2. }));
                                }).size(px(6.)),
                            )
                        },
                    )
                    .child(if status == "Queued" {
                        tr("Queued · read at the next step")
                    } else if status == "Not sent" && !details.is_some_and(|user| user.retryable) {
                        tr("Not sent. Send it again.")
                    } else {
                        tr(status)
                    })
                    .when(queued, |el| {
                        let queued_action = |id, label, tooltip, then: ClientMessageUnqueueThen| {
                            let item = item.clone();
                            request_button(
                                id, label, current, entity,
                                div().text_size(self.text_scale.reading_size(TypeRole::Caption)).child(tr(label)),
                                move |session_id| ClientMessage::Unqueue {
                                    session_id,
                                    id: item.clone(),
                                    then: then.clone(),
                                },
                            )
                            .tooltip(tooltip)
                            .disabled(!self.can_write())
                        };
                        el.child(
                            div().flex().flex_none().items_center().gap(px(2.))
                                .child(queued_action(
                                    "send-now", "Send now", tr("Stop the current step and send this now"),
                                    ClientMessageUnqueueThen::Now,
                                ))
                                .children(details.filter(|user| user.files.is_empty()).map(|_| {
                                    self.edit_queued(&item, row.text.clone().into(), entity)
                                }))
                                .child(queued_action(
                                    "remove-queued", "Remove", tr("Remove this queued message"),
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
                        el.child(action("retry", "Retry").label(tr("Retry")).on_click(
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
                                            Some(tr("Not connected to the server").into());
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                    })
            }))
            .child(
                UserMessageActions {
                    width: column_width.min(px(800.)),
                    via,
                    paired: details.is_some_and(|user| user.paired),
                    queued,
                    animate,
                    copy: (outgoing.is_none() && !row.text.trim().is_empty())
                        .then(|| row.text.clone().into()),
                    palette: p,
                    bubble: {
                        let shadow = match p.appearance {
                            crate::theme::Appearance::Light | crate::theme::Appearance::Mist => gpui::Hsla::from(gpui::rgb(0x3c321e)).opacity(0.06),
                            crate::theme::Appearance::Dark | crate::theme::Appearance::Forest | crate::theme::Appearance::Kanagawa | crate::theme::Appearance::Flexoki | crate::theme::Appearance::Gruvbox | crate::theme::Appearance::Nord => gpui::black().opacity(0.096),
                            crate::theme::Appearance::Carbon => gpui::black().opacity(0.12),
                        };
                        div()
                            .max_w(px(760.))
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when(outgoing.is_some_and(|row| row.failed()), |el| el.opacity(0.6))
                            .when(via, |el| el.border_l_2().border_color(p.line2))
                            .when(!via, |el| {
                                el.when(!queued && !stopped, |el| {
                                    el.bg(p.soft.opacity(delivery))
                                        .text_color(p.muted.blend(p.ink.opacity(delivery)))
                                        .shadow(vec![
                                            gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)),
                                            gpui::BoxShadow::new(px(0.), px(1.), shadow.opacity(delivery)).blur_radius(px(2.)),
                                        ])
                                })
                                    .when(!queued && !stopped && delivery < 1., |el| {
                                        el.relative().child(gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                                            if window.is_visible()
                                                && bounds.intersects(&window.content_mask().bounds)
                                            {
                                                window.request_animation_frame();
                                            }
                                        }).absolute().inset_0())
                                    })
                                    .when(queued, |el| el.text_color(p.muted))
                                    .when(stopped, |mut el| {
                                        el.text_style().strikethrough = Some(gpui::StrikethroughStyle {
                                            thickness: px(1.),
                                            color: Some(p.ink.opacity(0.25)),
                                        });
                                        el.text_color(p.faint)
                                    })
                                    .when(queued || stopped, |el| el.border_1().border_color(p.line))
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
                            .when(via, |el| {
                                el.gap(px(4.))
                                    .pt_0()
                                    .pb(px(1.))
                                    .pr_0()
                                    .text_size(TypeRole::Body.scaled(scale))
                            })
                            .children(origin.map(|origin| {
                                let name = self
                                    .store
                                    .roster
                                    .iter()
                                    .find(|s| s.id == origin.session_id)
                                    .map(|s| s.name.as_str());
                                let closed = name.unwrap_or(tr("a closed session"));
                                let label = match origin.role {
                                    SessionOriginRole::Call => tr("From voice call").to_owned(),
                                    SessionOriginRole::Commander => tr("From another session").to_owned(),
                                    SessionOriginRole::Approval => {
                                        tr("Asks for auto-approve").to_owned()
                                    }
                                    SessionOriginRole::Delegated => {
                                        trf("Task ended in {closed}", &[("closed", &closed)])
                                    }
                                    SessionOriginRole::Consult => {
                                        trf("About an ask in {closed}", &[("closed", &closed)])
                                    }
                                    SessionOriginRole::Main => name.map_or_else(
                                        || tr("From the main session").to_owned(),
                                        |name| trf("From main session {name}", &[("name", &name)]),
                                    ),
                                    SessionOriginRole::Child => name.map_or_else(
                                        || tr("From a sub-session").to_owned(),
                                        |name| trf("From sub-session {name}", &[("name", &name)]),
                                    ),
                                    _ => name.map_or_else(
                                        || tr("From another session").to_owned(),
                                        |name| trf("From session {name}", &[("name", &name)]),
                                    ),
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_color(p.muted)
                                    .text_size(self.text_scale.reading_size(TypeRole::Caption))
                                    .when(via, |el| {
                                        let size = TypeRole::Meta.scaled(scale);
                                        el.gap(px(6.))
                                            .min_w_0()
                                            .text_size(size)
                                            .line_height(size * 1.4)
                                            .child(
                                                gpui_component::Icon::empty()
                                                    .data(notes::GROUP_ICON.as_bytes())
                                                    .size(px(14.))
                                                    .text_color(p.faint),
                                            )
                                    })
                                    .child(div().min_w_0().truncate().child(label))
                                    .children(if via {
                                        row.at.and_then(local_time::clock).map(|time| {
                                            div()
                                                .flex_none()
                                                .font_family(CODE_FONT)
                                                .text_size(TypeRole::Caption.scaled(scale))
                                                .text_color(p.faint)
                                                .child(time)
                                                .into_any_element()
                                        })
                                    } else {
                                        self.row_time(row).map(|time| time.into_any_element())
                                    })
                            }))
                            .when(details.is_some_and(|user| user.phone), |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_color(p.muted)
                                        .text_size(self.text_scale.reading_size(TypeRole::Caption))
                                        .child(
                                            crate::dock::chrome_icon(
                                                gpui_kit_assets::IconName::Phone,
                                            )
                                            .small(),
                                        )
                                        .child(tr("From your phone")),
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
                                                        .with_fallback(|| div().child(tr("Image unavailable")).into_any_element())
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
                                                    trf("Attachment {n}: {name}", &[("n", &(i + 1)), ("name", &file.name)])
                                                };
                                                let attach = file
                                                    .src
                                                    .as_deref()
                                                    .and_then(markdown::local_image_path)
                                                    .or_else(|| markdown::local_image_path(src))
                                                    .map(|path| images::attach_thumbnail(path, desktop.clone()));
                                                let trigger = action(("image", i), tr("Image attachment"))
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
                                        let src = file.src.clone();
                                        let desktop = entity.downgrade();
                                        action(("file", i), tr("File attachment"))
                                            .accessibility_label(name.clone())
                                            .label(format!(
                                                "{} · {}",
                                                activity::middle_cut(&name),
                                                match file.kind {
                                                    FileKind::Image => tr("Image"),
                                                    FileKind::Pdf => "PDF",
                                                    _ => tr("Text"),
                                                }
                                            ))
                                            .disabled(url.is_none())
                                            .on_click(move |_, window, cx| {
                                                if src.as_deref().is_some_and(|src| {
                                                    open_app_link(src, &desktop, window, cx)
                                                }) {
                                                    return;
                                                }
                                                if let Some(url) = &url {
                                                    cx.open_url(url);
                                                }
                                            })
                                            .into_any_element()
                                    }))))
                                    .children(user.pastes.iter().enumerate().map(|(i, text)| {
                                        let title = if links.is_empty() {
                                            tr("Pasted text").to_owned()
                                        } else {
                                            trf(
                                                "Attachment {n}: Pasted text",
                                                &[("n", &(user.files.len() + i + 1))],
                                            )
                                        };
                                        let label = trf(
                                            "Pasted text · {lines} lines · {chars} chars",
                                            &[("lines", &text.split('\n').count()),
                                              ("chars", &text.encode_utf16().count())],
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
                                            .tooltip(tr("Open the pasted text"))
                                            .on_click(move |_, window, cx| {
                                                let source = source.clone();
                                                open_focus(FocusOverlay::new(
                                                    tr("Pasted text"),
                                                    p,
                                                    FocusMode::Text,
                                                    move |_, _, _| {
                                                        gpui_base::SelectableText::new(
                                                            "pasted-text-reader",
                                                            source.clone(),
                                                        )
                                                    },
                                                ), window, cx);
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
                                        .aria_label(tr("Skills in this message"))
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(4.))
                                        .children(skills.into_iter().enumerate().map(
                                            |(index, (name, path))| {
                                                let path = path.to_owned();
                                                div()
                                                    .id(("sent-skill", index))
                                                    .role(Role::ListItem)
                                                    .aria_label(trf("Skill {name}", &[("name", &name)]))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .rounded_full()
                                                    .bg(p.surface)
                                                    .px(px(7.))
                                                    .text_size(
                                                        self.text_scale.reading_size(TypeRole::Caption),
                                                    )
                                                    .child(
                                                        gpui_component::Icon::new(
                                                            IconName::BookOpen,
                                                        )
                                                        .small(),
                                                    )
                                                    .child(name.to_owned())
                                                    .tooltip(move |window, cx| {
                                                        crate::theme::Tip::new(
                                                            path.clone(),
                                                        )
                                                        .build(window, cx)
                                                    })
                                            },
                                        )),
                                )
                            })
                            .when(!prompt.is_empty(), |el| {
                                let content = if links.is_empty() && outgoing.is_some() {
                                    markdown_view("outgoing-prompt", markdown::typed_source(prompt), p, scale).into_any_element()
                                } else if links.is_empty() {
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
                                el.child(content)
                            })
                    },
                },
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
        if tool.dup {
            return self.shown_below(tool, row, index, entity, || self.rich_card(tool, row, index, entity));
        }
        self.rich_card(tool, row, index, entity)
    }

    // An earlier render of a file its turn shows again further down: one muted line; the card mounts only when opened.
    fn shown_below(
        &self,
        tool: &Tool,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
        body: impl FnOnce() -> AnyElement,
    ) -> AnyElement {
        let key = SharedString::from(format!("shown:{}", tool.id));
        let open = row.open.contains(&key);
        let name = shown::shown_name(tool);
        let label = tr("Shown below");
        let p = self.palette;
        let line = disclosure(key, format!("{label} · {name}").into(), open, row, index, entity)
            .min_w_0()
            .max_w_full()
            .px_0()
            .h(px(23.))
            .gap(px(8.))
            .text_color(p.muted)
            .child(gpui_component::Icon::new(IconName::File).size(px(13.)).text_color(p.muted))
            .child(div().flex_none().text_size(self.text_scale.reading_size(TypeRole::Ui)).child(label))
            .when(!name.is_empty(), |line| {
                line.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(CODE_FONT)
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .text_color(p.faint)
                        .child(name),
                )
            });
        div()
            .id((ElementId::from("shown-below"), tool.id.clone()))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.))
            .min_w_0()
            .max_w_full()
            .child(line)
            .when(open, |el| el.child(body()))
            .into_any_element()
    }

    fn rich_card(
        &self,
        tool: &Tool,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> AnyElement {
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
                .text_size(self.text_scale.reading_size(TypeRole::Caption))
                .text_color(self.palette.muted)
                .child(text),
        )
    }

    /// Takes a queued message back: the server drops it, then its text fills the composer.
    fn edit_queued(&self, item: &str, text: SharedString, entity: &Entity<Self>) -> Button {
        let item = item.to_owned();
        let session = self.store.current.clone().unwrap_or_default();
        let entity = entity.downgrade();
        action("edit-queued", "Edit")
            .label(tr("Edit"))
            .tooltip(tr("Take it back into the message box"))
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

    fn listen_button(
        &self,
        session: &str,
        row: &Row,
        state: ReplyListen,
        entity: &Entity<Self>,
        cx: &App,
    ) -> Button {
        use gpui_kit_assets::IconName as Icon;
        let (action_id, label, tooltip, icon) = match state {
            ReplyListen::Listen => ("listen-reply", tr("Listen"), tr("Listen to a spoken summary"), Icon::Volume2),
            // The spinner carries the wait and the label stays put, so the button keeps its width.
            ReplyListen::Preparing => ("prepare-reply", tr("Listen"), tr("Preparing audio"), Icon::Loader),
            ReplyListen::Stop => ("stop-reply", "", tr("Stop and close"), Icon::Square),
            // Same label as Listen: one word in every state keeps the button one width.
            ReplyListen::Replay => ("replay-reply", tr("Listen"), tr("Listen to a spoken summary"), Icon::Volume2),
        };
        let icon = if state == ReplyListen::Preparing && self.window_visible && !cx.reduce_motion() {
            gpui_component::spinner::Spinner::new().color(self.palette.faint).with_size(px(12.))
                .into_any_element()
        } else {
            ConversationIcon(icon, px(12.)).into_any_element()
        };
        let desktop = entity.downgrade();
        let session = session.to_owned();
        let id = row.id.clone();
        let mut button = transcript_action_style(action(action_id, tooltip), self.palette, cx)
            .child(
                div().flex().items_center().gap(px(6.))
                    .text_size(self.text_scale.reading_size(TypeRole::Meta))
                    .child(icon)
                    // Stop shows only its icon; the hidden label keeps that state as wide as the others.
                    .child(div().relative()
                        .child(div().invisible().child(tr("Listen")))
                        .child(div().absolute().inset_0().child(label))),
            )
            .disabled(row.text.is_empty() || !self.can_write())
            .on_click(move |_, _, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    if !app.is_selected(&session) {
                        return;
                    }
                    let transcript = &app.store.active.transcript;
                    let Some(index) = transcript.lookup(Kind::Assistant, &id) else { return };
                    if transcript.live == Some(index) {
                        return;
                    }
                    let text = transcript.rows[index].text.clone();
                    let prompt = transcript.rows[..index].iter().rev().find(|row| row.kind == Kind::User)
                        .map(|row| row.text.clone()).unwrap_or_default();
                    app.toggle_reply_recap(session.clone(), id.to_string(), prompt, text, cx);
                });
            });
        // GPUI's keyed tooltip disappears in the same frame as the action it describes.
        button.interactivity().tooltip(move |window, cx| {
            crate::theme::Tip::new(tooltip).build(window, cx)
        });
        button
    }

    fn render_cut_turn(&self, entity: &Entity<Self>) -> Option<impl IntoElement + use<>> {
        if self.store.active.transcript.status == crate::protocol::Status::Working {
            return None;
        }
        let session = self.store.current.as_deref()?;
        let cut = self.store.notifications.get(session)?.cut_turn.as_ref()?;
        let resume = if cut.pending { tr("Resuming…") } else { tr("Resume") };
        let font_size = self.text_scale.reading_size(TypeRole::Meta);
        Some(
            div()
                .id("cut-turn")
                .role(Role::Status)
                .aria_label(tr("Interrupted turn"))
                .mt(px(12.))
                .max_w(px(1000.))
                .text_color(self.palette.muted)
                .text_size(self.text_scale.reading_size(TypeRole::Caption))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(div().child(cut.note.clone()))
                .child(
                    request_button(
                        "resume-turn",
                        resume,
                        session,
                        entity,
                        div().text_size(font_size).child(resume),
                        |session_id| ClientMessage::ResumeTurn {
                            session_id,
                            style: None,
                        },
                    )
                    .bg(self.palette.soft)
                    .h(px(22.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .disabled(cut.pending || !self.can_write()),
                )
                .when(cut.pending, |el| {
                    el.child(
                        request_button(
                            "stop-resuming",
                            "Stop",
                            session,
                            entity,
                            div().text_size(font_size).child(tr("Stop")),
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
        self.store.selected()?;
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
                                    .tooltip(tr("Dismiss"))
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
struct ReplySummary {
    summary: Option<(SharedString, f64)>,
    palette: crate::theme::Palette,
    scale: f32,
    animate: bool,
}

#[derive(Clone, Copy)]
enum SummaryEntrance {
    Unseen,
    Awaiting,
    Fading(Instant),
    Settled,
}

impl RenderOnce for ReplySummary {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let entrance = window.use_keyed_state("tldr-entrance", cx, |_, _| {
            Cell::new(SummaryEntrance::Unseen)
        });
        let motion = entrance.read(cx);
        let Some((text, words)) = self.summary else {
            if matches!(motion.get(), SummaryEntrance::Unseen) {
                return gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
                    if window.is_visible() && bounds.intersects(&window.content_mask().bounds) {
                        entrance.read(cx).set(SummaryEntrance::Awaiting);
                    }
                })
                .absolute().inset_0().into_any_element();
            }
            return div().absolute().size_0().into_any_element();
        };
        let started = match motion.get() {
            SummaryEntrance::Awaiting => {
                let at = Instant::now();
                motion.set(SummaryEntrance::Fading(at));
                Some(at)
            }
            SummaryEntrance::Fading(at) => Some(at),
            _ => None,
        };
        let opacity = started
            .filter(|_| self.animate && window.is_visible())
            .map_or(1., |at| {
                crate::theme::bezier(crate::theme::OUT, at.elapsed().as_secs_f32() / 0.26)
            });
        if opacity >= 1. {
            motion.set(SummaryEntrance::Settled);
        }
        let body_size = TypeRole::Body.scaled(self.scale);
        let meta_size = TypeRole::Meta.scaled(self.scale);
        let p = self.palette;
        div()
            .id("summary")
            .role(Role::Complementary)
            .aria_label(tr("Summary"))
            .relative()
            .top(px(-2. * (1. - opacity)))
            .opacity(opacity)
            .rounded(px(10.))
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.))])
            .bg(p.surface)
            .pt(px(9.))
            .px(px(14.))
            .pb(px(10.))
            .text_size(body_size)
            .line_height(body_size * 1.55)
            .text_color(p.muted)
            .child(
                div().flex().items_baseline().gap(px(4.)).mb(px(2.))
                    .text_size(meta_size).line_height(meta_size * 1.55).text_color(p.faint)
                    .child(div().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(tr("TL;DR")))
                    .child(trf("· {words} words", &[("words", &words)])),
            )
            .child(text)
            .when(opacity < 1., |summary| {
                summary.child(gpui::canvas(|_, _, _| (), |bounds, _, window, _| {
                    if window.is_visible() && bounds.intersects(&window.content_mask().bounds) {
                        window.request_animation_frame();
                    }
                }).absolute().inset_0())
            })
            .into_any_element()
    }
}

#[derive(IntoElement)]
struct ReplyActions {
    reply: gpui::Stateful<gpui::Div>,
    copy: CopyButton,
    send: DraftText,
    listen: Option<Button>,
    check: Option<AnyElement>,
    gutter: AnyElement,
    measure: (SharedString, f32),
    viewport_top: gpui::Pixels,
    reading: bool,
    listening: bool,
    compact_gutter: bool,
    floating: bool,
    capture_hover: bool,
    animate: bool,
}

impl RenderOnce for ReplyActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state("reply-toolbar-focus", cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let listen = self.listen.map(|button| {
            let focus = window.use_keyed_state("reply-listen-focus", cx, |_, cx| cx.focus_handle());
            button.track_focus(focus.read(cx))
        });
        let copy = window.use_keyed_state("copy-reply-status", cx, |_, _| None::<Instant>);
        let copied = copy.read(cx).is_some_and(|until| until > Instant::now());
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
            if self.animate && window.is_visible() {
                state.opacity(forced || state.hovered, window, cx)
            } else if forced || state.hovered {
                1.
            } else {
                0.
            }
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
        let (right, width) = match (self.compact_gutter, self.reading) {
            (true, false) => (-22., 22.),
            (true, true) => (-22., 50.),
            _ => (-64., 56.),
        };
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
            .right(px(right))
            .w(px(width))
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
                    .aria_label(tr("Reply actions"))
                    .self_start()
                    .max_w_full()
                    .ml(px(-7.))
                    .mt(px(if self.floating { -2. } else { -6. }))
                    .when(self.floating, |el| {
                        el.absolute().top(gpui::relative(1.)).left_0()
                    })
                    .opacity(if copied || self.listening { 1. } else { opacity })
                    .on_hover(watch(4))
                    .child(
                        div().flex().flex_wrap().items_center().gap(px(4.))
                            .child(CopyButton { state: Some(copy), ..self.copy })
                            .child(self.send)
                            .children(listen)
                            .children(self.check),
                    ),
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

#[derive(IntoElement)]
struct UserMessageActions {
    width: gpui::Pixels,
    via: bool,
    paired: bool,
    queued: bool,
    animate: bool,
    copy: Option<SharedString>,
    palette: crate::theme::Palette,
    bubble: gpui::Div,
}

impl RenderOnce for UserMessageActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let wrap = div()
            .id("user-message-content")
            .flex()
            .items_start()
            .gap(px(4.))
            .max_w(self.width)
            .when(!self.via, |el| el.flex_row_reverse())
            .when(self.queued, |el| el.flex_wrap())
            .child(self.bubble)
            .when(self.paired, |row| {
                let label = tr("From a paired session");
                row.child(div().id("paired-message-mark").role(Role::Image).aria_label(label)
                    .flex_none().flex().items_center().justify_center().w(px(20.)).h(px(24.)).mt(px(8.))
                    .text_color(self.palette.faint).child(crate::panels::pairing::pair_icon())
                    .tooltip(move |window, cx| crate::theme::Tip::new(label).build(window, cx)))
            });
        if self.copy.is_none() {
            return wrap;
        }
        let focus = window.use_keyed_state("user-actions-focus", cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let fade = window.use_keyed_state("user-actions-hover", cx, |_, _| crate::theme::HoverFade::default());
        let forced = focus.contains_focused(window, cx) || window.last_input_was_touch();
        let opacity = fade.update(cx, |state, cx| {
            if self.animate && window.is_visible() {
                state.opacity(forced || state.hovered, window, cx)
            } else if forced || state.hovered {
                1.
            } else {
                0.
            }
        });
        wrap.track_focus(&focus)
            .on_hover(move |hovered, window, cx| {
                fade.update(cx, |state, _| state.hovered = *hovered);
                window.refresh();
            })
            .children(self.copy.map(|text| {
                let state = window.use_keyed_state("copy-prompt-status", cx, |_, _| None::<Instant>);
                let copied = state.read(cx).is_some_and(|until| until > Instant::now());
                div().flex_none().mt(px(6.)).opacity(if copied { 1. } else { opacity })
                    .child(CopyButton {
                        palette: Some(self.palette),
                        state: Some(state),
                        ..copy_button("copy-prompt", "Copy message", text)
                    })
            }))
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
        .label(tr(label))
        .tooltip(tr(label))
        .on_click(move |_, window, cx| {
            open_reader(tr(title), source.clone(), palette, scale, window, cx);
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
    let overlay = FocusOverlay::new(title, palette, FocusMode::Text, move |stage, _, _| {
        let reader_scale = stage.text_size.map_or(scale, |size| f32::from(size) / 16.);
        div()
            .id("reader-text-document")
            .role(Role::Document)
            .aria_label(title)
            .child(markdown_view("reader-text", source.clone(), palette, reader_scale))
    });
    open_focus(overlay, window, cx);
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
        .accessibility_label(tr(label))
}

pub(crate) fn refresh_placeholder<M: gpui_base::input::InputModeKind>(
    input: &Entity<gpui_base::input::InputBaseState<M>>,
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if input.read(cx).presentation().placeholder().as_ref() != placeholder {
        input.update(cx, |input, cx| input.set_placeholder(placeholder.to_owned(), window, cx));
    }
}

fn reply_action_style(button: Button, palette: crate::theme::Palette) -> Button {
    button
        .xsmall()
        .h(px(24.))
        .px(px(7.))
        .text_size(px(12.))
        .text_color(palette.faint)
}

fn transcript_action_style(button: Button, palette: crate::theme::Palette, cx: &App) -> Button {
    reply_action_style(button, palette)
        .rounded(px(6.))
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(palette.faint)
                .hover(palette.soft)
                .active(palette.soft),
        )
}

fn reply_action_content(
    icon: impl IntoElement,
    label: impl Into<SharedString>,
    font_size: gpui::Pixels,
) -> impl IntoElement {
    div().flex().items_center().gap(px(6.)).text_size(font_size)
        .child(icon)
        .child(label.into())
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
    font_size: Option<gpui::Pixels>,
    state: Option<Entity<Option<Instant>>>,
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use std::time::Duration;
        let state = self.state
            .unwrap_or_else(|| window.use_keyed_state(self.id, cx, |_, _| None::<Instant>));
        let copied = state.read(cx).is_some_and(|until| until > Instant::now());
        let code = self.id == "copy-code";
        let duration = Duration::from_millis(if code { 1200 } else { 1400 });
        let button = action(self.id, self.label);
        let button = match self.palette {
            Some(palette) => transcript_action_style(button, palette, cx),
            None => button,
        };
        let icon = gpui_component::Icon::new(if copied { IconName::Check } else { IconName::Copy })
            .size(px(14.));
        let label = tr(if copied { "Copied" } else { "Copy" });
        button
            .tooltip(tr(self.label))
            .accessibility_label(tr(if copied { "Copied" } else { self.label }))
            .when(self.id == "copy-prompt", |el| {
                el.size(px(24.)).px_0().child(icon.clone())
            })
            .when_some(self.font_size, |el, size| {
                el.child(reply_action_content(icon, label, size))
            })
            .when_some(self.palette.filter(|_| copied).and_then(|p| p.appearance.color("--green")), |el, green| {
                el.text_color(green)
            })
            // Room for "Copied" so the buttons beside it stay put.
            .when(code, |el| {
                el.min_w(px(60.)).when(self.font_size.is_none(), |el| el.label(label))
            })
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
    CopyButton { id, label, text, palette: None, font_size: None, state: None }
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
    content: impl IntoElement,
    message: impl Fn(String) -> ClientMessage + 'static,
) -> Button {
    let session = session.to_owned();
    let entity = entity.downgrade();
    action(id, label).child(content).on_click(move |_, _, cx| {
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

#[derive(Clone, IntoElement)]
struct DraftText {
    session: String,
    desktop: gpui::WeakEntity<Desktop>,
    text: SharedString,
    prefix: &'static str,
    tooltip: &'static str,
    icon_only: bool,
    font_size: gpui::Pixels,
}

impl RenderOnce for DraftText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("draft-text-status", cx, |_, _| None::<&'static str>);
        let label = tr(state.read(cx).unwrap_or("Send to chat"));
        let button = action("draft-text", "Send to chat");
        let button = self.desktop.upgrade().map_or_else(
            || action("draft-text", "Send to chat"),
            |app| transcript_action_style(button, app.read(cx).palette, cx),
        );
        let icon = ConversationIcon(gpui_kit_assets::IconName::ArrowDownToLine, px(12.));
        let button = if self.icon_only {
            button.child(icon).size(px(22.)).px_0()
        } else {
            button.child(reply_action_content(icon, label, self.font_size))
        };
        button
            .tooltip(tr(self.tooltip))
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

fn draft_reply(
    session: &str,
    reply: SharedString,
    font_size: gpui::Pixels,
    entity: &Entity<Desktop>,
) -> DraftText {
    DraftText {
        session: session.to_owned(),
        desktop: entity.downgrade(),
        text: reply,
        prefix: "Your earlier reply:\n\n",
        tooltip: "Attach this reply to your message",
        icon_only: false,
        font_size,
    }
}
