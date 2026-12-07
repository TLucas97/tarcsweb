use super::Desktop;
use crate::protocol::{ClientMessage, LiteralBool, TerminalAsk, TerminalSession};
use gpui::{AnyElement, Context, IntoElement, Styled as _, Window, prelude::FluentBuilder};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};

impl Desktop {
    fn terminal_ask(&self) -> Option<(&TerminalSession, &TerminalAsk)> {
        if !self.store.active.pending_asks.is_empty() || self.stress.is_some() {
            return None;
        }
        self.store
            .terminal
            .iter()
            .flat_map(|session| session.asks.iter().map(move |ask| (session, ask)))
            .min_by(|(_, left), (_, right)| left.at.total_cmp(&right.at))
    }

    fn answer_terminal_ask(&mut self, id: &str, allow: bool, always: bool) -> bool {
        if !self.request(ClientMessage::TerminalAnswer {
            id: id.to_owned(),
            allow,
            always: always.then_some(LiteralBool),
        }) {
            return false;
        }
        for session in &mut self.store.terminal {
            session.asks.retain(|ask| ask.id != id);
        }
        true
    }

    pub(super) fn terminal_ask_buttons(
        &self,
        ask: &TerminalAsk,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        [
            ("Deny", false, false),
            ("Always allow", true, true),
            ("Allow", true, false),
        ]
        .into_iter()
        .filter(|(_, _, always)| !*always || ask.always)
        .map(|(label, allow, always)| {
            let id = ask.id.clone();
            Button::new(("answer-terminal", label.len())).cursor_pointer()
                .small()
                .label(crate::i18n::tr(label))
                .when(allow && !always, |button| button.primary())
                .disabled(!self.store.connected())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.answer_terminal_ask(&id, allow, always);
                    cx.notify();
                }))
                .into_any_element()
        })
        .collect()
    }

    pub(crate) fn terminal_ask_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.modified()
            || !matches!(key.key.as_str(), "enter" | "n")
            || crate::shell::modal_open(window, cx)
            || self.dock_open
            || self.panel_ui.runbar.open
            || window
                .focused(cx)
                .is_some_and(|focus| focus != self.conversation_focus)
        {
            return false;
        }
        let Some((_, ask)) = self.terminal_ask() else {
            return false;
        };
        let id = ask.id.clone();
        if self.answer_terminal_ask(&id, key.key == "enter", false) {
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
            true
        } else {
            false
        }
    }
}
