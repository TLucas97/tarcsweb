use super::Desktop;
use crate::protocol::{ClientMessage, DockState, UiPromptAnswer, UiPromptOp};
use gpui::{
    AnyElement, Context, Focusable as _, IntoElement, ParentElement, Styled, Window, div, px,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
};

impl Desktop {
    pub(super) fn answer_ui_prompt(
        &mut self,
        session_id: String,
        id: String,
        op: UiPromptOp,
        text: Option<String>,
        mode: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selected(&session_id) || self.stress.is_some() {
            return;
        }
        let blocked = crate::shell::modal_open(window, cx) || self.panel_ui.expanded || self.dock_open;
        let mut answer = UiPromptAnswer {
            text: None,
            cursor: None,
            filled: None,
            shown: None,
        };
        match op {
            UiPromptOp::Read => {
                let editor = self.composer.read(cx);
                let value = editor.text().to_string();
                let offset = editor.selected_range().start;
                answer.cursor = Some(value[..offset].encode_utf16().count() as f64);
                answer.text = Some(value);
            }
            UiPromptOp::Fill => {
                if !blocked {
                    let editor = self.composer.read(cx);
                    let len = editor.text().len();
                    let range = match mode.as_deref() {
                        Some("append") => len..len,
                        Some("insert") => editor.selected_range(),
                        _ => 0..len,
                    };
                    self.prompt_suggestion = None;
                    self.composer.update(cx, |editor, cx| {
                        editor.set_selected_range(range, cx);
                        editor.replace(text.unwrap_or_default(), window, cx);
                    });
                    self.focus_composer(window, cx);
                }
                answer.filled = Some(!blocked);
            }
            UiPromptOp::Suggest => {
                let shown = !blocked
                    && self.composer.read(cx).text().len() == 0
                    && self
                        .store
                        .selected()
                        .is_some_and(|row| row.state != DockState::Working)
                    && text.as_ref().is_some_and(|text| !text.is_empty());
                if shown {
                    self.prompt_suggestion = text;
                }
                answer.shown = Some(shown);
            }
            UiPromptOp::Unknown(_) => return,
        }
        self.request(ClientMessage::UiPromptAnswer {
            session_id,
            id,
            answer,
        });
    }

    pub(super) fn render_prompt_suggestion(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let text = self.prompt_suggestion.as_ref()?;
        if self.composer.read(cx).text().len() != 0 {
            return None;
        }
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mb(px(4.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.palette.line)
                .bg(self.palette.surface)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(self.palette.muted)
                        .child(text.clone()),
                )
                .child(
                    Button::new("use-prompt-suggestion").cursor_pointer()
                        .ghost()
                        .label(crate::i18n::tr("Use suggestion"))
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.accept_prompt_suggestion(window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("dismiss-prompt-suggestion").cursor_pointer()
                        .ghost()
                        .label(crate::i18n::tr("Dismiss"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.prompt_suggestion = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn prompt_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompt_suggestion.is_none() {
            return;
        }
        if key.key == "tab"
            && !key.modifiers.modified()
            && self.composer.read(cx).focus_handle(cx).is_focused(window)
        {
            if self.accept_prompt_suggestion(window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        } else if key.key_char.is_some() || key.key == "escape" {
            self.prompt_suggestion = None;
            cx.notify();
        }
    }

    fn accept_prompt_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(text) = self.prompt_suggestion.take()
            && self.composer.read(cx).text().len() == 0
        {
            self.composer
                .update(cx, |editor, cx| editor.replace(text, window, cx));
            self.focus_composer(window, cx);
            return true;
        }
        false
    }
}
