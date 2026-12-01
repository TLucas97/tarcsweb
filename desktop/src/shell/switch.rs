use super::Desktop;
use crate::protocol::ServerMessage;
use gpui::{Context, KeyDownEvent, Task, Window};
use std::time::{Duration, Instant};

const LOAD_LIMIT: Duration = Duration::from_millis(250);
const FADE: Duration = Duration::from_millis(120);

pub(super) struct Pending {
    id: String,
    started: Instant,
    fade: Option<Instant>,
    backlog: Vec<ServerMessage>,
    _timer: Task<()>,
}

impl Desktop {
    pub(super) fn native_dock_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if crate::shell::modal_open(window, cx) {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if mods.platform || mods.control == mods.alt {
            return false;
        }
        if mods.control && !mods.shift {
            match key {
                "t" => {
                    self.open_all_folders(window, cx);
                    return true;
                }
                "w" => {
                    if let Some(id) = self.store.current.clone() {
                        self.close_session(id, window, cx);
                    }
                    return true;
                }
                _ => {}
            }
        }
        let direction = match key {
            "tab" if mods.control => if mods.shift { -1 } else { 1 },
            "[" if mods.alt => -1,
            "]" if mods.alt => 1,
            _ => return false,
        };
        if self.dock_open || self.panel_ui.expanded || self.dock_motion.has_open_menu() {
            return true;
        }
        let ordered = self.numbered_tabs();
        if ordered.is_empty() {
            return true;
        }
        let index = ordered.iter().position(|session| self.is_selected(&session.id)).map_or(
            if direction > 0 { 0 } else { ordered.len() - 1 },
            |index| (index as isize + direction).rem_euclid(ordered.len() as isize) as usize,
        );
        self.select(ordered[index].id.clone(), window, cx);
        true
    }

    pub(crate) fn select_clicked(
        &mut self,
        id: String,
        event: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pointer = matches!(
            event,
            gpui::ClickEvent::Mouse(_) | gpui::ClickEvent::Touch(_)
        );
        if !pointer
            || self.is_selected(&id)
            || self.pending_switch.is_some()
            || self.store.active.transcript.rows.is_empty()
            || self.panel_ui.expanded
            || !self.can_animate_switch(cx)
        {
            self.select(id, window, cx);
            return;
        }
        if self.request(self.store.hello(Some(id.clone()))) {
            self.pending_switch = Some(Pending {
                id,
                started: Instant::now(),
                fade: None,
                backlog: Vec::new(),
                _timer: self.switch_after(LOAD_LIMIT, window, cx),
            });
        }
    }

    pub(super) fn can_animate_switch(&self, cx: &Context<Self>) -> bool {
        self.window_visible && self.stress.is_none() && !self.lite_mode() && !cx.reduce_motion()
    }

    fn switch_after(&self, delay: Duration, window: &Window, cx: &Context<Self>) -> Task<()> {
        let timer = cx.background_executor().timer(delay);
        cx.spawn_in(window, async move |weak, cx| {
            timer.await;
            let _ = weak.update_in(cx, |app, window, cx| {
                app.finish_switch(window, cx);
                cx.notify();
            });
        })
    }

    pub(super) fn stage_switch_message(
        &mut self,
        message: ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ServerMessage> {
        self.observe_dock_response(&message, cx);
        let Some(pending) = self.pending_switch.as_ref() else {
            return Some(message);
        };
        let target = match &message {
            ServerMessage::Hello { session_id, .. } => session_id.as_deref(),
            // The destination's map and commands wait too, or the outgoing tab's composer would take them.
            ServerMessage::Events { session_id, .. }
            | ServerMessage::UiPrompt { session_id, .. }
            | ServerMessage::Map { session_id, .. }
            | ServerMessage::Commands { session_id, .. }
            | ServerMessage::Mcp { session_id, .. } => Some(session_id.as_str()),
            ServerMessage::Event(event) => Some(event.session_id.as_str()),
            _ => None,
        };
        if target != Some(pending.id.as_str()) {
            return Some(message);
        }
        let ready = matches!(message, ServerMessage::Events { .. });
        let rejected = matches!(message, ServerMessage::Hello { found: false, .. });
        let limit = pending.backlog.len() >= 128;
        let animated = ready
            && pending.fade.is_none()
            && pending.started.elapsed() < LOAD_LIMIT
            && self.can_animate_switch(cx);
        let timer = animated.then(|| self.switch_after(FADE, window, cx));
        let pending = self.pending_switch.as_mut().unwrap();
        pending.backlog.push(message);
        if let Some(timer) = timer {
            pending.fade = Some(Instant::now());
            pending._timer = timer;
        } else if rejected || limit || (ready && pending.fade.is_none()) {
            self.finish_switch(window, cx);
        }
        None
    }

    fn finish_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_switch.take() else {
            return;
        };
        self.perform_selection(pending.id, window, cx);
        for message in pending.backlog {
            self.receive(
                crate::server::Incoming::Message(Box::new(message)),
                window,
                cx,
            );
        }
        if pending.fade.is_some() && self.can_animate_switch(cx) {
            self.switch_reveal = Some(Instant::now());
        }
    }

    pub(super) fn switch_progress(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> (f32, Option<f32>) {
        if !self.can_animate_switch(cx) {
            self.switch_reveal = None;
            return (1., None);
        }
        let fade = self
            .pending_switch
            .as_ref()
            .and_then(|pending| pending.fade);
        let opacity = fade.map_or(1., |start| {
            1. - (start.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.)
        });
        let reveal = self.switch_reveal.and_then(|start| {
            let elapsed = start.elapsed().as_secs_f32();
            (elapsed < 0.12).then_some(elapsed)
        });
        if reveal.is_none() {
            self.switch_reveal = None;
        }
        if fade.is_some() || reveal.is_some() {
            window.request_animation_frame();
        }
        (opacity, reveal)
    }
}
