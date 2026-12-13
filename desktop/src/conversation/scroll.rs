use crate::{
    protocol::{ClientMessage, SeqEvent, ServerEvent, ServerMessage, Status},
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
const STRETCH_INSET: Pixels = px(80.);
// The list's tail room: the bottom fade (BOTTOM_FADE) plus 8px, so the latest line rests fully clear of it.
pub(super) const BOTTOM_INSET: Pixels = px(40.);
pub(super) const BOTTOM_FADE: Pixels = px(32.);

#[derive(Default)]
pub(crate) struct ConversationScroll {
    /// The list's fade bands, set when it lays out; the shell paints them after the conversation part.
    pub(crate) edges: std::rc::Rc<std::cell::Cell<[Option<crate::theme::fades::Edge>; 2]>>,
    pub(super) pt_br: std::cell::Cell<bool>,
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
    pub(super) updates_held: bool,
    pub(super) divider: Option<SharedString>,
    pub(super) divider_fade: Option<Instant>,
    pub(super) return_to: Option<SharedString>,
    pub(super) navigation_entrance: std::cell::Cell<Option<(String, bool, Instant)>>,
    pub(super) navigation_press: crate::composer::ButtonPress,
    pub(super) outgoing_anchor: std::cell::Cell<Option<(SharedString, ListOffset)>>,
    pub(super) start_fetched: std::cell::Cell<bool>,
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
    reading_position: Option<SharedString>,
    reading_timer: Option<gpui::Task<()>>,
    last_scroll: Option<Instant>,
    divider_timer: Option<gpui::Task<()>>,
    pin_frame_pending: bool,
    pub(super) stretch_reveal: Option<std::rc::Rc<super::markdown::StretchReveal>>,
    stretch_glide: Option<(Instant, Pixels, Pixels, Duration)>,
    stretch_released_tail: bool,
    // Whether the "Start of conversation" row showed last frame; it takes room from the list, so it needs hysteresis.
    pub(super) history_top: std::cell::Cell<bool>,
    pub(super) bottom_padding: std::cell::Cell<Pixels>,
    // The footer cards' state last frame (shown, measured height); showing them shrinks the list, so they need hysteresis.
    pub(super) footer: std::rc::Rc<std::cell::Cell<(bool, Pixels)>>,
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
            if *queued != Some(true) && *phone != Some(true)
                && self.pin.as_ref().is_none_or(|pin| pin.id != *id)
            {
                self.pin = Some(SendPin {
                    id: id.clone(),
                    held: true,
                    glide: None,
                });
            }
        } else if *queued != Some(true) && self.pin.as_ref().is_none_or(|pin| pin.id != *id) {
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
        self.reading_position = None;
    }

    pub(crate) fn manual_scroll(&mut self) {
        self.last_scroll = Some(Instant::now());
        self.stretch_reveal = None;
        self.stretch_glide = None;
        if let Some(pin) = &mut self.pin {
            pin.held = false;
            pin.glide = None;
        }
    }
}

impl Desktop {
    pub(crate) fn hold_outgoing_anchor(&self, id: &str) {
        let anchor = self.list.logical_scroll_top();
        let transcript_count = self.store.active.transcript.rows.len();
        if anchor.item_ix < self.list.item_count()
            && let Some(index) = anchor.item_ix.checked_sub(transcript_count)
            && let Some(row) = self.outgoing_rows().nth(index)
            && row.message.id.as_ref() == id
        {
            self.conversation_scroll.outgoing_anchor.set(Some((row.message.id.clone(), anchor)));
        }
    }

    pub(crate) fn start_outgoing_pin(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        self.jump_to_latest();
        if self.handoff_label().is_none() {
            self.conversation_scroll.pin = Some(SendPin { id, held: true, glide: None });
            self.schedule_send_pin(window, cx);
        }
    }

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
                    // The new first row now draws the 28 px history-top slot.
                    app.list.remeasure_items(0..1);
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
        self.conversation_scroll.first_update = None;
        self.conversation_scroll.updates = 0;
        self.conversation_scroll.updates_held = false;
    }

    pub(crate) fn observe_conversation_turn_start(&mut self, message: &ServerMessage) {
        if self.opening.is_none()
            && self.store.active.transcript.status != Status::Working
            && let ServerMessage::Event(event) = message
            && self.is_selected(&event.session_id)
            && event.seq > self.store.active.last_seq
            && matches!(event.body, ServerEvent::Status { state: Status::Working })
        {
            self.conversation_scroll.clear_return_position(self.store.current.as_deref());
        }
    }

    pub(super) fn latest_gap(&self) -> Pixels {
        self.measured_latest_gap().unwrap_or(px(f32::INFINITY))
    }

    fn measured_latest_gap(&self) -> Option<Pixels> {
        if self.list.is_following_tail() {
            return Some(px(0.));
        }
        let viewport = self.list.viewport_bounds();
        let count = self.list.item_count();
        if viewport.size.height <= px(0.) || self.list.logical_scroll_top().item_ix >= count {
            return Some(px(0.));
        }
        // Use the last message's bounds so reserved space below it doesn't count as unread.
        self.list
            .bounds_for_item(count - 1)
            .map(|tail| (tail.bottom() - viewport.bottom()).max(px(0.)))
    }

    pub(crate) fn latest_is_far(&self) -> bool {
        let (gap, threshold) = self.latest_distance();
        gap > threshold
    }

    fn latest_distance(&self) -> (Pixels, Pixels) {
        let threshold = if self.conversation_scroll.pin.is_some() {
            px(48.)
        } else {
            self.list.viewport_bounds().size.height * 0.6
        };
        // Streaming invalidates row bounds before layout, but the list retains their height hints.
        let gap = self.measured_latest_gap().unwrap_or_else(|| {
            let end = self.list.max_offset_for_scrollbar().y;
            if end > px(0.) {
                end + self.list.scroll_px_offset_for_scrollbar().y
            } else {
                px(0.)
            }
        });
        (gap, threshold)
    }

    /// Whether the footer cards show this frame. Showing them takes their height from the list, which moves the gap up
    /// by that height and the threshold down by 0.6 of it, so hiding waits for a band wider than that 1.6x swing.
    pub(super) fn show_footer(&self) -> bool {
        let (shown, height) = self.conversation_scroll.footer.get();
        let (gap, threshold) = self.latest_distance();
        let show = if shown { gap <= threshold + height * 1.6 + px(24.) } else { gap <= threshold };
        self.conversation_scroll.footer.set((show, height));
        show
    }

    pub(crate) fn remember_conversation_position(&mut self, next: &str) {
        let reading = self.latest_gap() > px(24.);
        let scroll = &mut self.conversation_scroll;
        if let Some(session) = &self.store.current
            && reading
            && let Some(row) = scroll.reading_position.take()
        {
            scroll.remembered.retain(|(id, _)| id != session);
            if scroll.remembered.len() == 30 {
                scroll.remembered.pop_front();
            }
            scroll.remembered.push_back((session.clone(), row));
        }
        scroll.reading_position = None;
        scroll.reading_timer = None;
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
        scroll.updates_held = false;
        scroll.divider = None;
        scroll.divider_fade = None;
        scroll.flash = None;
        scroll.navigation_press = Default::default();
        scroll.divider_timer = None;
        scroll.last_scroll = None;
        scroll.reveal_after_history = None;
        scroll.stretch_reveal = None;
        scroll.stretch_glide = None;
        scroll.stretch_released_tail = false;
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
            scroll.updates_held = false;
            scroll.last_scroll = None;
            if scroll.pin.is_none() {
                scroll.stretch_released_tail = false;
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
            scroll.divider_fade = None;
            scroll.divider.get_or_insert_with(|| rows[0].id.clone());
            if let Some(wake) = first_wake {
                scroll.updates_held |= !self.list.is_following_tail();
                scroll.first_update.get_or_insert_with(|| wake.id.clone());
                scroll.updates += rows.iter().filter(|row| row.wake).count();
            }
        }
    }

    pub(crate) fn conversation_scrolled(&mut self, window: &Window, cx: &mut Context<Self>) {
        let viewport_height = self.list.viewport_bounds().size.height;
        let above = if self.list.is_following_tail() {
            self.list.max_offset_for_scrollbar().y
        } else {
            -self.list.scroll_px_offset_for_scrollbar().y
        };
        if viewport_height > px(0.)
            && above < viewport_height * 1.5
            && self.conversation_scroll.edge_resume.is_none_or(|until| until <= Instant::now())
            && self.conversation_scroll.history_error.is_none_or(|failed| failed.elapsed() >= Duration::from_secs(3))
        {
            self.load_history_page(None, window, cx);
        }
        let at_end = self.latest_gap() <= px(24.);
        let scroll = &mut self.conversation_scroll;
        if scroll.stretch_released_tail
            && self.list.logical_scroll_top().item_ix == self.list.item_count()
        {
            scroll.stretch_released_tail = false;
            self.list.set_follow_mode(FollowMode::Tail);
        }
        scroll.reading_timer = Some(cx.spawn_in(window, async move |weak, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = weak.update_in(cx, |app, _, cx| app.settle_reading_position(cx));
        }));
        if at_end && !scroll.pin.as_ref().is_some_and(|pin| pin.held) {
            if scroll.pin.is_some() {
                scroll.clear_pin();
                self.list.set_follow_mode(FollowMode::Tail);
            }
            scroll.first_update = None;
            scroll.updates = 0;
            scroll.updates_held = false;
            if scroll.divider.is_some() && scroll.divider_timer.is_none() {
                scroll.divider_timer = Some(cx.spawn_in(window, async move |weak, cx| {
                    cx.background_executor().timer(Duration::from_secs(4)).await;
                    let fade = weak.update_in(cx, |app, _, cx| {
                        let animate = !app.lite_mode() && !cx.reduce_motion() && app.window_visible;
                        if animate {
                            app.conversation_scroll.divider_fade = Some(Instant::now());
                        } else {
                            app.conversation_scroll.divider = None;
                        }
                        cx.notify();
                        animate
                    }).unwrap_or(false);
                    if fade {
                        cx.background_executor().timer(Duration::from_millis(300)).await;
                        let _ = weak.update_in(cx, |app, _, cx| {
                            app.conversation_scroll.divider = None;
                            app.conversation_scroll.divider_fade = None;
                            cx.notify();
                        });
                    }
                }));
            }
        } else {
            scroll.divider_timer = None;
            scroll.divider_fade = None;
        }
    }

    fn settle_reading_position(&mut self, cx: &mut Context<Self>) {
        let at_end = self.latest_gap() <= px(24.);
        let viewport = self.list.viewport_bounds();
        let transcript = &self.store.active.transcript;
        let scroll = &mut self.conversation_scroll;
        if let Some(id) = &scroll.return_to
            && transcript.reveal_index(id)
                .and_then(|index| self.list.bounds_for_item(index))
                .is_some_and(|row| row.top() < viewport.bottom() && row.bottom() > viewport.top())
        {
            scroll.clear_return_position(self.store.current.as_deref());
            cx.notify();
        }
        let top = self.list.logical_scroll_top().item_ix;
        scroll.reading_position = if at_end || scroll.pin.as_ref().is_some_and(|pin| pin.held) {
            None
        } else {
            transcript.rows.iter().enumerate().skip(top)
                .map_while(|(index, row)| Some((row, self.list.bounds_for_item(index)?)))
                .find(|(_, bounds)| bounds.bottom() >= viewport.center().y)
                .map(|(row, _)| row.id.clone())
        };
    }

    pub(super) fn navigate_conversation_latest(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(id) = self.conversation_scroll.first_update.take()
            && let Some(index) = self.store.active.transcript.reveal_index(&id)
        {
            self.conversation_scroll.updates = self.conversation_scroll.updates.saturating_sub(1);
            self.conversation_scroll.first_update = self.store.active.transcript.rows[index + 1..]
                .iter().find(|row| row.wake).map(|row| row.id.clone());
            self.conversation_scroll.clear_pin();
            self.list.set_follow_mode(FollowMode::Normal);
            if let Some(bounds) = self.list.bounds_for_item(index).filter(|_| !cx.reduce_motion() && !self.lite_mode()) {
                let distance = bounds.top() - self.list.viewport_bounds().top() - px(56.);
                self.conversation_scroll.stretch_glide = Some((Instant::now(), distance, px(0.), STRETCH_GLIDE));
                self.step_stretch_glide(window, cx);
            } else {
                self.list.scroll_to(ListOffset { item_ix: index, offset_in_item: -px(56.) });
            }
            return;
        }
        let gap = self.latest_gap();
        if gap > px(0.) && gap <= self.list.viewport_bounds().size.height
            && !cx.reduce_motion() && !self.lite_mode()
        {
            self.conversation_scroll.clear_pin();
            self.list.set_follow_mode(FollowMode::Normal);
            let distance = self.list.max_offset_for_scrollbar().y + self.list.scroll_px_offset_for_scrollbar().y;
            self.conversation_scroll.stretch_glide = Some((Instant::now(), distance.max(px(0.)), px(0.), STRETCH_GLIDE));
            self.conversation_scroll.stretch_released_tail = true;
            self.step_stretch_glide(window, cx);
        } else {
            self.jump_to_latest();
            self.conversation_scrolled(window, cx);
        }
    }

    pub(crate) fn jump_to_conversation_item(
        &mut self,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.store.active.transcript.reveal_index(id) else {
            if self.store.active.older.is_some() {
                self.conversation_scroll.reveal_after_history = Some(id.to_owned());
                if !self.store.active.history_loading {
                    self.load_history_page(Some(id.to_owned()), window, cx);
                }
                if self.store.active.history_loading {
                    return true;
                }
                self.conversation_scroll.reveal_after_history = None;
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
        let bounds = self.list.bounds_for_item(index);
        let inset = bounds.map_or(px(80.), |bounds| {
            ((height - bounds.size.height) * 0.5).max(px(80.))
        });
        self.list.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: -inset,
        });
        if bounds.is_none() {
            let generation = self.conversation_scroll.flash_generation;
            let id = self.store.active.transcript.rows[index].id.clone();
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, _| window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |app, cx| {
                    if app.conversation_scroll.flash_generation != generation
                        || app.conversation_scroll.flash.as_ref().is_none_or(|(row, at)| {
                            row != &id || app.conversation_scroll.last_scroll.is_some_and(|scroll| scroll > *at)
                        })
                    {
                        return;
                    }
                    if let Some(index) = app.store.active.transcript.reveal_index(&id)
                        && let Some(bounds) = app.list.bounds_for_item(index)
                    {
                        let inset = ((app.list.viewport_bounds().size.height - bounds.size.height) * 0.5).max(PIN_INSET);
                        app.list.scroll_to(ListOffset { item_ix: index, offset_in_item: -inset });
                        cx.notify();
                    }
                });
            }));
        }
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

    pub(super) fn hold_conversation_for_stretch(&mut self) {
        self.conversation_scroll.manual_scroll();
        if self.list.is_following_tail() {
            // A paused tail re-engages within 1 px, before the new text has been laid out.
            self.list.set_follow_mode(FollowMode::Normal);
            self.conversation_scroll.stretch_released_tail = true;
        }
        if self.list.logical_scroll_top().item_ix < self.list.item_count() {
            return;
        }
        // Materialize the end sentinel at its current physical position before the row grows.
        let visible_span = self.list.viewport_bounds().size.height
            - self.conversation_scroll.room.max(BOTTOM_INSET);
        self.list.scroll_by(-visible_span);
    }

    pub(super) fn reveal_stretch(&mut self, top: Pixels, window: &Window, cx: &mut Context<Self>) {
        let distance = top - self.list.viewport_bounds().top() - STRETCH_INSET;
        if distance <= px(0.) {
            return;
        }
        if cx.reduce_motion() {
            self.scroll_list_by(distance);
        } else {
            self.conversation_scroll.stretch_glide = Some((Instant::now(), distance, px(0.), STRETCH_GLIDE));
            self.step_stretch_glide(window, cx);
        }
        cx.notify();
    }

    fn step_stretch_glide(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((start, distance, applied, duration)) = self.conversation_scroll.stretch_glide else {
            return;
        };
        let progress = if self.window_visible && !cx.reduce_motion() && !self.lite_mode() {
            (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.)
        } else {
            1.
        };
        let reached = distance * crate::theme::bezier(crate::theme::OUT, progress);
        self.scroll_list_by(reached - applied);
        self.conversation_scroll.stretch_glide = (progress < 1.).then_some((start, distance, reached, duration));
        if progress == 1. && self.conversation_scroll.stretch_released_tail {
            self.conversation_scroll.stretch_released_tail = false;
            self.list.set_follow_mode(FollowMode::Tail);
            self.list.scroll_to_end();
            self.conversation_scrolled(window, cx);
        }
        if progress < 1. {
            let weak = cx.weak_entity();
            let session = self.store.current.clone();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |app, cx| {
                    if app.store.current == session
                        && app
                            .conversation_scroll
                            .stretch_glide
                            .is_some_and(|glide| glide.0 == start)
                    {
                        app.step_stretch_glide(window, cx);
                        cx.notify();
                    }
                });
            });
        }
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
        let Some(pin) = &self.conversation_scroll.pin else {
            return;
        };
        let transcript = &self.store.active.transcript;
        let Some(index) = transcript.lookup(super::Kind::User, &pin.id).or_else(|| {
            self.outgoing_rows().position(|row| row.message.id.as_ref() == pin.id)
                .map(|offset| transcript.rows.len() + offset)
        }) else {
            self.conversation_scroll.clear_pin();
            return;
        };
        let viewport = self.list.viewport_bounds();
        let height = viewport.size.height;
        if index >= self.list.item_count() {
            self.schedule_send_pin(window, cx);
            return;
        }
        let simplify = cx.reduce_motion() || self.lite_mode() || !self.window_visible;
        let pin = self.conversation_scroll.pin.as_mut().expect("active send pin");
        let last = self.list.item_count() - 1;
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
            if let Some(anchor) = anchor.filter(|_| !simplify) {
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
