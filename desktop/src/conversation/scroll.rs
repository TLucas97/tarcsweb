use crate::{
    protocol::{ClientMessage, SeqEvent, ServerEvent},
    shell::Desktop,
};
use gpui::{Context, FollowMode, ListOffset, Pixels, SharedString, Window, point, px};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const PIN_INSET: Pixels = px(80.);
const GLIDE: Duration = Duration::from_millis(480);
const STRETCH_GLIDE: Duration = Duration::from_millis(320);

#[derive(Default)]
pub(crate) struct ConversationScroll {
    sends: VecDeque<(String, String)>,
    pin: Option<SendPin>,
    pub(super) room: Pixels,
    pub(crate) history_error: Option<Instant>,
    pub(crate) edge_resume: Option<Instant>,
    pub(crate) reveal_after_history: Option<String>,
    history_request: Option<gpui::Task<()>>,
    pub(super) history_target: Option<String>,
    pub(super) first_update: Option<SharedString>,
    pub(super) updates: usize,
    pub(super) divider: Option<SharedString>,
    pub(super) return_to: Option<SharedString>,
    pub(super) flash: Option<(SharedString, Instant)>,
    pub(super) flash_generation: u64,
    pub(super) capture_hover: Option<SharedString>,
    pub(super) capture_pointer_pending: bool,
    pub(crate) capture_history: bool,
    pub(super) capture_before: Option<i64>,
    pub(super) visual_reports: VecDeque<(String, SharedString, usize)>,
    pub(super) queued_visual_reports: VecDeque<(String, SharedString, usize, String, String)>,
    pub(super) permission_viewport_reported: bool,
    pub(crate) notice_session_opened: Option<Instant>,
    history_trim: Option<gpui::Task<()>>,
    remembered: VecDeque<(String, SharedString)>,
    last_scroll: Option<Instant>,
    divider_timer: Option<gpui::Task<()>>,
    pin_frame_pending: bool,
    /// A smooth scroll in progress: start, total distance, distance applied so far.
    glide: Option<(Instant, Pixels, Pixels)>,
}

struct SendPin {
    id: String,
    held: bool,
    glide: Option<(Instant, Pixels)>,
}

impl ConversationScroll {
    pub(crate) fn record_send(&mut self, session: &str, id: &str) {
        if !self
            .sends
            .iter()
            .any(|(sid, mid)| sid == session && mid == id)
        {
            if self.sends.len() == 50 {
                self.sends.pop_front();
            }
            self.sends.push_back((session.to_owned(), id.to_owned()));
        }
    }

    pub(crate) fn acknowledge(&mut self, event: &SeqEvent) {
        let ServerEvent::User {
            id, queued, phone, ..
        } = &event.body
        else {
            return;
        };
        if let Some(index) = self
            .sends
            .iter()
            .position(|(session, message)| session == &event.session_id && message == id)
        {
            self.sends.remove(index);
            if *queued != Some(true) && *phone != Some(true) {
                self.pin = Some(SendPin {
                    id: id.clone(),
                    held: true,
                    glide: None,
                });
            }
        } else if *queued != Some(true) {
            self.clear_pin();
        }
    }

    pub(crate) fn clear_pin(&mut self) {
        self.pin = None;
        self.room = px(0.);
    }

    pub(super) fn clear_return_position(&mut self, session: Option<&str>) {
        if let Some(session) = session {
            self.remembered.retain(|(id, _)| id != session);
        }
        self.return_to = None;
    }

    pub(crate) fn manual_scroll(&mut self) {
        self.last_scroll = Some(Instant::now());
        self.glide = None;
        if let Some(pin) = &mut self.pin {
            pin.held = false;
            pin.glide = None;
        }
    }
}

impl Desktop {
    pub(crate) fn schedule_history_trim(&mut self, cx: &mut Context<Self>) {
        if self.stress.is_some()
            || self.store.active.transcript.rows.len() <= 3000
            || self.conversation_scroll.history_trim.is_some()
        {
            return;
        }
        let session = self.store.current.clone();
        let timer = cx.background_executor().timer(Duration::from_secs(2));
        self.conversation_scroll.history_trim = Some(cx.spawn(async move |app, cx| {
            timer.await;
            let _ = app.update(cx, |app, cx| {
                app.conversation_scroll.history_trim = None;
                if app.store.current != session
                    || app.store.active.history_loading
                    || !app.store.active.pending_asks.is_empty()
                {
                    return;
                }
                let rows = &app.store.active.transcript.rows;
                let count = rows
                    .len()
                    .saturating_sub(2000)
                    .min(app.list.logical_scroll_top().item_ix.saturating_sub(500));
                if count < 200 {
                    return;
                }
                let boundary = rows[..=count]
                    .iter()
                    .enumerate()
                    .rev()
                    .take_while(|(index, _)| *index >= 200)
                    .find_map(|(index, row)| {
                        (row.kind == super::Kind::User
                            && row.relay.is_none()
                            && row
                                .user
                                .as_ref()
                                .is_none_or(|user| user.state != Some("Queued")))
                        .then_some(row.first_seq)
                        .flatten()
                        .map(|seq| (index, seq))
                    });
                if let Some((count, before)) = boundary {
                    app.store.active.discard_history_prefix(count, before);
                    app.list.splice(0..count, 0);
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn clear_conversation_send_notices(&mut self) {
        if let Some(session) = &self.store.current {
            self.store.group_summaries.remove(session);
        }
        self.conversation_scroll.clear_return_position(self.store.current.as_deref());
        self.conversation_scroll.last_scroll = None;
    }

    pub(super) fn latest_gap(&self) -> Pixels {
        if self.list.is_following_tail() {
            return px(0.);
        }
        let Some(last) = self.list.item_count().checked_sub(1) else {
            return px(0.);
        };
        let viewport = self.list.viewport_bounds();
        if viewport.size.height <= px(0.) || self.list.logical_scroll_top().item_ix > last {
            return px(0.);
        }
        // Use the last message's bounds so reserved space below it doesn't count as unread.
        self.list.bounds_for_item(last).map_or(px(f32::INFINITY), |tail| {
            (tail.bottom() - viewport.bottom()).max(px(0.))
        })
    }

    pub(crate) fn latest_is_far(&self) -> bool {
        let threshold = if self.conversation_scroll.pin.is_some() {
            px(48.)
        } else {
            self.list.viewport_bounds().size.height * 0.6
        };
        self.latest_gap() > threshold
    }

    pub(crate) fn remember_conversation_position(&mut self, next: &str) {
        let scroll = &mut self.conversation_scroll;
        if let Some(session) = &self.store.current
            && !self.list.is_following_tail()
            && scroll.pin.is_none()
        {
            let top = self.list.logical_scroll_top().item_ix;
            let middle = self.list.viewport_bounds().center().y;
            let rows = &self.store.active.transcript.rows;
            let index = (top..rows.len()).find(|&index| {
                self.list
                    .bounds_for_item(index)
                    .is_none_or(|bounds| bounds.bottom() >= middle)
            });
            if let Some(row) = index.and_then(|index| rows.get(index)) {
                scroll.remembered.retain(|(id, _)| id != session);
                if scroll.remembered.len() == 30 {
                    scroll.remembered.pop_front();
                }
                scroll
                    .remembered
                    .push_back((session.clone(), row.id.clone()));
            }
        }
        scroll
            .remembered
            .retain(|(id, _)| self.store.tab_order.contains(id));
        scroll.return_to = scroll
            .remembered
            .iter()
            .find(|(id, _)| id == next)
            .map(|(_, row)| row.clone());
        scroll.first_update = None;
        scroll.updates = 0;
        scroll.divider = None;
        scroll.flash = None;
        scroll.divider_timer = None;
        scroll.last_scroll = None;
        scroll.reveal_after_history = None;
    }

    pub(crate) fn observe_new_conversation_rows(&mut self, previous: usize) {
        let Some(rows) = self.store.active.transcript.rows.get(previous..) else {
            return;
        };
        if self.stress.is_some() || self.opening.is_some() || rows.is_empty() || rows.len() > 8 {
            return;
        }
        let scroll = &mut self.conversation_scroll;
        if rows.iter().any(|row| {
            row.kind == super::Kind::User
                && row.user.as_ref().is_none_or(|user| user.state.is_none())
        }) {
            scroll.clear_return_position(self.store.current.as_deref());
            scroll.first_update = None;
            scroll.updates = 0;
            scroll.last_scroll = None;
            if scroll.pin.is_none() {
                self.list.set_follow_mode(FollowMode::Tail);
            }
        }
        let first_wake = rows.iter().find(|row| row.wake);
        if first_wake.is_some()
            && scroll
                .last_scroll
                .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
        {
            self.list.pause_following_tail();
        }
        if (!self.window_visible || !self.list.is_following_tail())
            && !scroll.pin.as_ref().is_some_and(|pin| pin.held)
        {
            scroll.divider_timer = None;
            scroll.divider.get_or_insert_with(|| rows[0].id.clone());
            if let Some(wake) = first_wake {
                scroll.first_update.get_or_insert_with(|| wake.id.clone());
                scroll.updates += rows.iter().filter(|row| row.wake).count();
            }
        }
    }

    pub(crate) fn conversation_scrolled(&mut self, window: &Window, cx: &mut Context<Self>) {
        let at_end = self.latest_gap() <= px(1.);
        let scroll = &mut self.conversation_scroll;
        if let Some(id) = &scroll.return_to
            && self
                .store
                .active
                .transcript
                .reveal_index(id)
                .is_some_and(|index| {
                    self.list.bounds_for_item(index).is_some_and(|bounds| {
                        let viewport = self.list.viewport_bounds();
                        bounds.top() < viewport.bottom() && bounds.bottom() > viewport.top()
                    })
                })
        {
            scroll.clear_return_position(self.store.current.as_deref());
        }
        if at_end && !scroll.pin.as_ref().is_some_and(|pin| pin.held) {
            if scroll.pin.is_some() {
                scroll.clear_pin();
                self.list.set_follow_mode(FollowMode::Tail);
            }
            scroll.first_update = None;
            scroll.updates = 0;
            if scroll.divider.is_some() && scroll.divider_timer.is_none() {
                scroll.divider_timer = Some(cx.spawn_in(window, async move |weak, cx| {
                    cx.background_executor().timer(Duration::from_secs(4)).await;
                    let _ = weak.update_in(cx, |app, _, cx| {
                        app.conversation_scroll.divider = None;
                        cx.notify();
                    });
                }));
            }
        } else {
            scroll.divider_timer = None;
        }
    }

    pub(crate) fn jump_to_conversation_item(
        &mut self,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.store.active.transcript.reveal_index(id) else {
            if self.store.active.older.is_some() && !self.store.active.history_loading {
                self.conversation_scroll.reveal_after_history = Some(id.to_owned());
                self.load_history_page(Some(id.to_owned()), window, cx);
                return self.store.active.history_loading;
            }
            return false;
        };
        self.conversation_scroll.clear_pin();
        self.conversation_scroll.flash = Some((
            self.store.active.transcript.rows[index].id.clone(),
            Instant::now(),
        ));
        self.conversation_scroll.flash_generation += 1;
        self.conversation_scroll.edge_resume = Some(Instant::now() + Duration::from_millis(700));
        let height = self.list.viewport_bounds().size.height;
        let inset = self.list.bounds_for_item(index).map_or(px(80.), |bounds| {
            ((height - bounds.size.height) * 0.5).max(px(80.))
        });
        self.list.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: -inset,
        });
        cx.notify();
        true
    }

    pub(crate) fn load_history_page(
        &mut self,
        target: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(session_id), Some(before)) =
            (self.store.current.clone(), self.store.active.older)
        else {
            return;
        };
        if self.store.active.history_loading {
            return;
        }
        let sent = self.request(ClientMessage::HistoryLoad {
            session_id: session_id.clone(),
            before,
            id: target.clone(),
            until: None,
        });
        self.store.active.history_loading = sent;
        self.conversation_scroll.history_target = target.filter(|_| sent);
        self.conversation_scroll.history_error = (!sent).then(Instant::now);
        cx.notify();
        if !sent {
            return;
        }
        self.conversation_scroll.history_request =
            Some(cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(20))
                    .await;
                let _ = weak.update_in(cx, |app, window, cx| {
                    if app.is_selected(&session_id)
                        && app.store.active.older == Some(before)
                        && app.store.active.history_loading
                    {
                        app.store.active.history_loading = false;
                        app.conversation_scroll.history_error = Some(Instant::now());
                        app.complete_find_history(false, window, cx);
                        cx.notify();
                    }
                });
            }));
    }

    /// Scrolls the list by `dy` like the web's `scrollBy({behavior: 'smooth'})`; a wheel or drag cancels it.
    pub(crate) fn glide_list_by(&mut self, dy: Pixels, window: &Window, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            self.scroll_list_by(dy);
            return;
        }
        self.conversation_scroll.glide = Some((Instant::now(), dy, px(0.)));
        self.step_glide(window, cx);
    }

    fn step_glide(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((started, total, applied)) = self.conversation_scroll.glide else {
            return;
        };
        let progress = (started.elapsed().as_secs_f32() / STRETCH_GLIDE.as_secs_f32()).min(1.);
        let reached = total * crate::theme::bezier(crate::theme::OUT, progress);
        self.scroll_list_by(reached - applied);
        if progress >= 1. {
            self.conversation_scroll.glide = None;
            return;
        }
        self.conversation_scroll.glide = Some((started, total, reached));
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |app, cx| {
                app.step_glide(window, cx);
                cx.notify();
            });
        });
    }

    pub(crate) fn schedule_send_pin(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.conversation_scroll.pin.is_none() || self.conversation_scroll.pin_frame_pending {
            return;
        }
        self.conversation_scroll.pin_frame_pending = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |app, cx| {
                app.conversation_scroll.pin_frame_pending = false;
                app.update_send_pin(window, cx);
                cx.notify();
            });
        });
    }

    fn update_send_pin(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(pin) = &mut self.conversation_scroll.pin else {
            return;
        };
        let transcript = &self.store.active.transcript;
        let Some(index) = transcript.lookup(super::Kind::User, &pin.id) else {
            self.conversation_scroll.clear_pin();
            return;
        };
        let viewport = self.list.viewport_bounds();
        let height = viewport.size.height;
        let last = transcript.rows.len() - 1;
        let anchor = self.list.bounds_for_item(index);
        let tail = self.list.bounds_for_item(last);
        let room = match (anchor, tail) {
            (Some(anchor), Some(tail)) => {
                (height - PIN_INSET - (tail.bottom() - anchor.top())).max(px(0.))
            }
            _ if self.list.logical_scroll_top().item_ix > index => px(0.),
            _ => (height - PIN_INSET).max(px(0.)),
        };
        let room_changed = self.conversation_scroll.room != room;
        self.conversation_scroll.room = room;
        if pin.held {
            self.list.set_follow_mode(FollowMode::Normal);
            let target = ListOffset {
                item_ix: index,
                offset_in_item: -PIN_INSET,
            };
            if let Some(anchor) = anchor.filter(|_| !cx.reduce_motion()) {
                let delta = anchor.top() - viewport.top() - PIN_INSET;
                let at = Instant::now();
                let current = -self.list.scroll_px_offset_for_scrollbar().y;
                let (started, from) = *pin.glide.get_or_insert((at, current));
                let time = at.saturating_duration_since(started);
                if time < GLIDE && (delta.abs() > px(1.) || room_changed) {
                    let progress = time.as_secs_f32() / GLIDE.as_secs_f32();
                    let end = (current + delta).max(px(0.));
                    self.list.set_offset_from_scrollbar(point(
                        px(0.),
                        -(from + (end - from) * (1. - (1. - progress).powi(4))),
                    ));
                    self.schedule_send_pin(window, cx);
                } else {
                    self.list.scroll_to(target);
                }
            } else {
                self.list.scroll_to(target);
                if anchor.is_none() && room_changed {
                    self.schedule_send_pin(window, cx);
                }
            }
        }
    }
}
