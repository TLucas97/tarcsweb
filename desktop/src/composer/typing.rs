use crate::i18n::tr;
use crate::{
    dock::led::{Led, LedPattern},
    protocol::{ClientMessage, ServerEvent, ServerMessage, SttState},
    shell::Desktop,
    theme::TypeRole,
};
use gpui::{
    Context, Focusable as _, InteractiveElement as _, KeyDownEvent, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, prelude::FluentBuilder as _,
    px,
};
use gpui_component::input::{InputEditsEvent, RopeExt as _};
use std::{
    cell::Cell,
    ops::Range,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Typing {
    history: Option<(Vec<String>, usize)>,
    warmed: Option<(String, Instant)>,
    spared: Option<(String, Instant)>,
    // Set while the app itself moves focus into the composer, so only the user's focus counts as intent.
    app_focus: Cell<bool>,
}

impl Typing {
    pub(super) fn app_focus(&self) {
        self.app_focus.set(true);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DictationPhase {
    Starting,
    Listening,
    Transcribing,
}

struct Take {
    id: u32,
    session: String,
    phase: DictationPhase,
    started: Instant,
}

#[derive(Default)]
pub(super) struct Dictation {
    sequence: u32,
    space_at: Option<usize>,
    holding: bool,
    pointer: bool,
    ready: bool,
    unavailable: Option<SharedString>,
    warmed: Option<Instant>,
    active: Option<Take>,
    previous: Option<Take>,
    timeout: Option<Task<()>>,
}

impl Dictation {
    pub(super) fn phase(&self) -> Option<DictationPhase> {
        self.active.as_ref().map(|take| take.phase)
    }

    pub(super) fn connected_reset(&mut self) {
        *self = Self {
            sequence: self.sequence,
            ..Self::default()
        };
    }
}

struct ListItem {
    line: Range<usize>,
    indent_end: usize,
    marker_end: usize,
    next: String,
    empty: bool,
}

impl Desktop {
    // Dictation runs on the server's Claude Code engine, so every session kind gets the mic.
    fn dictation_available(&self) -> bool {
        self.can_write() && self.show_mic()
    }

    pub(super) fn show_mic(&self) -> bool {
        self.panel_ui.preferences.voice_input && self.store.selected().is_some()
    }

    pub(super) fn pointer_dictation(&self) -> bool {
        self.composer_ui.dictation.pointer && self.composer_ui.dictation.holding
    }

    pub(super) fn mic_enabled(&self) -> bool {
        self.dictation_available()
            && (self.composer_ui.dictation.phase().is_none() || self.pointer_dictation())
    }

    pub(super) fn mic_title(&self) -> SharedString {
        self.composer_ui.dictation.unavailable.clone().map(|text| if text.as_ref() == "Voice input is unavailable" { tr("Voice input is unavailable").into() } else { text }).unwrap_or_else(|| {
            if self.pointer_dictation() { tr("Click to stop and transcribe").into() }
            else { tr("Voice: click to dictate, or hold Space while typing").into() }
        })
    }

    pub(super) fn mic_icon() -> gpui_component::Icon {
        super::settings::menu_icon(16, "M8 1.75a2.25 2.25 0 0 1 2.25 2.25v3.5a2.25 2.25 0 0 1-4.5 0V4A2.25 2.25 0 0 1 8 1.75ZM3.25 7.75a4.75 4.75 0 0 0 9.5 0M8 12.5v1.75", 1.5)
    }

    pub(crate) fn toggle_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.mic_enabled() {
            return false;
        }
        self.focus_composer(window, cx);
        if self.pointer_dictation() {
            self.end_dictation_hold(false, cx)
        } else {
            self.warm_dictation();
            let started = self.start_dictation(true, window, cx);
            cx.notify();
            started
        }
    }

    fn warm_dictation(&mut self) {
        if self
            .composer_ui
            .dictation
            .warmed
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
            && self.request(ClientMessage::SttWarm)
        {
            self.composer_ui.dictation.warmed = Some(Instant::now());
        }
    }

    pub(super) fn dictation_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key != "space" {
            self.composer_ui.dictation.space_at = None;
            return;
        }
        if self.pointer_dictation() {
            return;
        }
        if self.composer_ui.dictation.holding {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }

        let modifiers = key.modifiers;
        if modifiers.control
            || modifiers.platform
            || modifiers.alt
            || modifiers.shift
            || !self.dictation_available()
            || self.composing(window, cx)
        {
            self.composer_ui.dictation.space_at = None;
            return;
        }

        let range = self.composer.read(cx).selected_range();
        if !event.is_held {
            self.composer_ui.dictation.space_at = range.is_empty().then_some(range.start);
            self.warm_dictation();
            return;
        }

        let Some(at) = self.composer_ui.dictation.space_at.take() else {
            return;
        };
        if !self.start_dictation(false, window, cx) {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();

        if range.is_empty()
            && range.start > at
            && self
                .composer
                .read(cx)
                .text()
                .slice(at..range.start)
                .bytes()
                .all(|byte| byte == b' ')
        {
            self.replace_composer_text(at..range.start, String::new(), window, cx);
        }
        cx.notify();
    }

    fn start_dictation(&mut self, pointer: bool, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        let Some(session) = self.store.current.clone() else {
            return false;
        };
        let id = self.composer_ui.dictation.sequence + 1;
        if !self.request(ClientMessage::SttStart { take: id.into() }) {
            return false;
        }
        let dictation = &mut self.composer_ui.dictation;
        let busy = dictation.phase() == Some(DictationPhase::Transcribing);
        if busy {
            dictation.previous = dictation.active.take();
            dictation.timeout = None;
        }
        let phase = if dictation.ready && !busy { DictationPhase::Listening } else { DictationPhase::Starting };
        dictation.sequence = id;
        dictation.active = Some(Take { id, session, phase, started: Instant::now() });
        dictation.holding = true;
        dictation.pointer = pointer;
        dictation.warmed = Some(Instant::now());
        true
    }

    pub(crate) fn end_dictation_hold(&mut self, cancel: bool, cx: &mut Context<Self>) -> bool {
        let dictation = &mut self.composer_ui.dictation;
        dictation.space_at = None;
        if !std::mem::take(&mut dictation.holding) {
            return false;
        }
        let Some(take) = dictation.active.as_ref() else {
            return true;
        };
        let id = take.id;
        let starting = take.phase == DictationPhase::Starting;
        if cancel || starting {
            dictation.active = None;
            dictation.timeout = None;
            self.request(ClientMessage::SttCancel { take: id.into() });
            if starting && !cancel {
                self.store.notice =
                    Some(tr("Voice input is still starting. Hold again in a moment.").into());
            }
        } else {
            self.request(ClientMessage::SttStop { take: id.into() });
            self.transcribe_take(cx);
        }
        cx.notify();
        true
    }

    fn transcribe_take(&mut self, cx: &mut Context<Self>) {
        let dictation = &mut self.composer_ui.dictation;
        let Some(take) = dictation.active.as_mut() else {
            return;
        };
        if take.phase == DictationPhase::Transcribing {
            return;
        }
        take.phase = DictationPhase::Transcribing;
        let id = take.id;
        dictation.timeout = Some(cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(35))
                .await;
            let _ = app.update(cx, |app, cx| {
                app.composer_ui.dictation.active = None;
                app.composer_ui.dictation.holding = false;
                app.request(ClientMessage::SttCancel { take: id.into() });
                cx.notify();
            });
        }));
    }

    pub(super) fn observe_dictation(
        &mut self,
        message: &ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ServerMessage::Stt {
            state,
            take,
            text,
            error,
            cancelled,
        } = message
        else {
            return false;
        };
        // The server took this take (a refused one answers with an error), so its session may boot now.
        if let Some(id) = take
            && error.is_none()
            && cancelled.is_none()
            && matches!(state, SttState::Starting | SttState::Recording)
            && let Some(session) = self
                .composer_ui
                .dictation
                .active
                .as_ref()
                .filter(|active| f64::from(active.id) == *id)
                .map(|active| active.session.clone())
        {
            self.warm_spare(session);
        }
        let dictation = &mut self.composer_ui.dictation;
        let Some(id) = take else {
            dictation.ready = *state == SttState::Ready;
            dictation.unavailable = (*state == SttState::Unavailable)
                .then(|| error.as_deref().unwrap_or("Voice input is unavailable").into());
            cx.notify();
            return true;
        };
        let finished = text.is_some() || error.is_some() || cancelled.is_some();
        let take = if finished
            && dictation
                .previous
                .as_ref()
                .is_some_and(|take| f64::from(take.id) == *id)
        {
            dictation.previous.take()
        } else if let Some(active) = dictation
            .active
            .as_mut()
            .filter(|take| f64::from(take.id) == *id)
        {
            if finished {
                dictation.timeout = None;
                if *state == SttState::Unavailable {
                    dictation.ready = false;
                    dictation.unavailable = Some(error.as_deref().unwrap_or("Voice input is unavailable").into());
                }
                dictation.holding = false;
                dictation.active.take()
            } else {
                match state {
                    SttState::Starting if dictation.holding => {
                        active.phase = DictationPhase::Starting
                    }
                    SttState::Recording if dictation.holding => {
                        active.phase = DictationPhase::Listening
                    }
                    SttState::Recording | SttState::Transcribing => self.transcribe_take(cx),
                    _ => {}
                }
                None
            }
        } else {
            return true;
        };
        if let Some(take) = take {
            if let Some(text) = text.as_deref().filter(|text| !text.is_empty()) {
                if self.is_selected(&take.session) {
                    let editor = self.composer.read(cx);
                    let range = editor.selected_range();
                    let value = editor.value();
                    let before = if range.start > 0
                        && !value[..range.start].ends_with(char::is_whitespace)
                    {
                        " "
                    } else {
                        ""
                    };
                    let after = if range.end < value.len()
                        && !value[range.end..].starts_with(char::is_whitespace)
                    {
                        " "
                    } else {
                        ""
                    };
                    self.replace_composer_text(range, format!("{before}{text}{after}"), window, cx);
                    let editor = self.composer.read(cx);
                    let draft = editor.text().clone();
                    let caret = editor.selected_range();
                    let composer = self.composer.downgrade();
                    // Frame callbacks run before layout. Let the first frame size the editor.
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            let _ = composer.update(cx, |editor, cx| {
                                if editor.focus_handle(cx).is_focused(window)
                                    && editor.selected_range() == caret
                                    && editor.text() == &draft
                                {
                                    let position = editor.cursor_position();
                                    editor.set_cursor_position(position, window, cx);
                                }
                            });
                        });
                    });
                    self.save_composer_draft(window, cx);
                } else {
                    let draft = self.composer_ui.draft_mut(&take.session);
                    let gap =
                        if !draft.text.is_empty() && !draft.text.ends_with(char::is_whitespace) {
                            " "
                        } else {
                            ""
                        };
                    draft.text = format!("{}{gap}{text}", draft.text).into();
                    let saved = draft.clone();
                    self.composer_ui
                        .persistence
                        .enqueue(take.session, saved, cx);
                }
            } else if let Some(error) = error {
                self.store.notice = Some(if error == "No speech detected" { tr("No speech detected").into() } else { error.clone().into() });
            }
        }
        cx.notify();
        true
    }

    pub(super) fn render_dictation_tag(
        &self,
        narrow: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl gpui::IntoElement + use<>> {
        let take = self.composer_ui.dictation.active.as_ref()?;
        let (text, pattern) = match take.phase {
            DictationPhase::Starting => (tr("Starting voice…"), LedPattern::Calm),
            DictationPhase::Listening => (tr("Listening…"), LedPattern::Listen),
            DictationPhase::Transcribing => (tr("Transcribing…"), LedPattern::Edit),
        };
        let listening = take.phase == DictationPhase::Listening;
        let color = if listening {
            self.palette.accent_text
        } else {
            self.palette.muted
        };
        let animate = !self.lite_mode() && !cx.reduce_motion() && window.is_visible();
        let elapsed = take.started.elapsed().as_secs_f32() / 0.14;
        let progress = if animate && elapsed < 1. {
            window.request_animation_frame();
            crate::theme::bezier(crate::theme::OUT, elapsed)
        } else {
            1.
        };
        Some(
            div()
                .id("composer-dictation-status")
                .role(gpui::Role::Status)
                .flex()
                .items_center()
                .gap(px(7.))
                .min_w_0()
                .relative()
                .top(px(2. * (1. - progress)))
                .opacity(progress)
                .pl(px(4.))
                .pr(px(6.))
                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                .text_color(color)
                .child(Led::new(
                    "composer-dictation-led", pattern, self.palette.accent,
                    self.palette.faint.opacity(0.4), animate,
                ).in_slot(10.))
                .child(div().min_w_0().truncate().child(text))
                .when(listening && !narrow, |tag| {
                    tag.child(
                        div()
                            .text_size(self.text_scale.reading_size(TypeRole::Caption))
                            .text_color(self.palette.faint)
                            .child(if self.pointer_dictation() { tr("click the mic to stop") } else { tr("release Space to stop") }),
                    )
                }),
        )
    }

    pub(super) fn warm_composer(&mut self) {
        let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        if self
            .composer_ui
            .typing
            .warmed
            .as_ref()
            .is_some_and(|(id, at)| *id == session_id && at.elapsed() < Duration::from_secs(20))
        {
            return;
        }
        if self.request(ClientMessage::Warm {
            session_id: session_id.clone(),
            style: None,
            spare: None,
        }) {
            self.composer_ui.typing.warmed = Some((session_id, Instant::now()));
        }
    }

    // A guessed intent (focus, a restored draft, dictation): the server boots only into a free idle slot, never in Lite.
    // Its own throttle, so typing right after still sends the plain warm.
    pub(super) fn warm_spare(&mut self, session_id: String) {
        if std::env::var_os("TARCSWEB_GPUI_CAPTURE_COMPOSER").is_some()
            || self
                .composer_ui
                .typing
                .spared
                .as_ref()
                .is_some_and(|(id, at)| *id == session_id && at.elapsed() < Duration::from_secs(20))
        {
            return;
        }
        if self.request(ClientMessage::Warm {
            session_id: session_id.clone(),
            style: None,
            spare: Some(true),
        }) {
            self.composer_ui.typing.spared = Some((session_id, Instant::now()));
        }
    }

    pub(super) fn warm_current_spare(&mut self) {
        if let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) {
            self.warm_spare(session_id);
        }
    }

    pub(super) fn composer_focus_changed(&mut self, focused: bool) {
        let by_app = self.composer_ui.typing.app_focus.replace(false);
        if focused && !by_app {
            self.warm_current_spare();
        }
    }

    pub(super) fn reset_prompt_recall(&mut self) {
        self.composer_ui.typing.history = None;
    }

    pub(super) fn composer_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_prompt_recall();
        self.composer_ui.link_clicked = None;
        self.composer_ui.selection_pending = None;
        self.composer_ui.attachment_tools_dismissed = true;
        if std::env::var_os("TARCSWEB_GPUI_CAPTURE_COMPOSER").is_none() {
            self.warm_composer();
            if self.dictation_available() {
                self.warm_dictation();
            }
        }
        self.refresh_typed_picker(window, cx);
    }

    pub(super) fn convert_bullet(
        &self,
        event: &InputEditsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [(edit, after)] = event.edits() else {
            return;
        };
        if edit.start_byte != edit.old_end_byte
            || edit.new_end_byte != edit.start_byte + 1
            || after.byte(edit.start_byte) != b' '
            || edit.start_byte == 0
        {
            return;
        }
        let marker = edit.start_byte - 1;
        let start = after.line_start_offset(edit.start_position.row);
        if marker >= start
            && matches!(after.byte(marker), b'-' | b'*')
            && after
                .slice(start..marker)
                .chars()
                .all(|c| c == ' ' || c == '\t')
            && self.composer.read(cx).selected_range() == (edit.new_end_byte..edit.new_end_byte)
        {
            self.replace_composer_text(marker..edit.new_end_byte, "• ".into(), window, cx);
        }
    }

    fn list_item(&self, cx: &Context<Self>) -> Option<ListItem> {
        let editor = self.composer.read(cx);
        let rope = editor.text();
        let caret = editor.selected_range().start;
        let row = rope.offset_to_point(caret).row;
        let start = rope.line_start_offset(row);
        let line = rope.slice_line(row).to_string();
        let line = line.trim_end_matches(['\r', '\n']);
        let rest = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - rest.len()];
        let (size, next) = if rest.starts_with("• ") {
            ("• ".len(), format!("\n{indent}• "))
        } else {
            let (number, _) = rest.split_once(". ")?;
            if !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let next_num = number.parse::<u64>().ok()?.checked_add(1)?;
            (number.len() + 2, format!("\n{indent}{next_num}. "))
        };
        Some(ListItem {
            line: start..start + line.len(),
            indent_end: start + indent.len(),
            marker_end: start + indent.len() + size,
            next,
            empty: rest[size..].trim().is_empty(),
        })
    }

    pub(super) fn continue_composer_list(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = self.list_item(cx) else {
            return false;
        };
        let selection = self.composer.read(cx).selected_range();
        if item.empty {
            self.replace_composer_text(item.line, String::new(), window, cx);
        } else {
            self.replace_composer_text(selection, item.next, window, cx);
        }
        true
    }

    pub(super) fn composer_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write() || self.composing(window, cx) {
            return;
        }
        let selection = self.composer.read(cx).selected_range();
        if !selection.is_empty() {
            return;
        }
        if let Some(item) = self.list_item(cx)
            && selection.start == item.marker_end
        {
            self.replace_composer_text(item.indent_end..item.marker_end, String::new(), window, cx);
            cx.stop_propagation();
        } else if selection.start == 0 && self.composer_ui.draft.skills.pop().is_some() {
            self.save_composer_draft(window, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn recall_prompt(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write() || self.composing(window, cx) || !self.composer_ui.picker.is_closed() {
            return;
        }
        let editor = self.composer.read(cx);
        let text = editor.text();
        let selection = editor.selected_range();
        let recalling = self.composer_ui.typing.history.is_some();
        if !recalling && (delta > 0 || text.len() != 0) {
            return;
        }
        if delta < 0 && text.offset_to_point(selection.start).row > 0
            || delta > 0 && text.offset_to_point(selection.end).row + 1 < text.lines_len()
        {
            return;
        }
        let history = self.composer_ui.typing.history.get_or_insert_with(|| {
            let prompts: Vec<_> = self
                .store
                .active
                .events
                .iter()
                .filter_map(|event| match &event.body {
                    ServerEvent::User {
                        text, origin: None, ..
                    } if !text.trim().is_empty() && !text.starts_with("[Handoff") => {
                        Some(text.clone())
                    }
                    _ => None,
                })
                .collect();
            let len = prompts.len();
            (prompts, len)
        });
        if history.0.is_empty() {
            self.reset_prompt_recall();
            return;
        }
        history.1 = history.1.saturating_add_signed(delta);
        let value = history
            .0
            .get(history.1)
            .map_or_else(SharedString::default, |s| s.clone().into());
        if value.is_empty() {
            self.reset_prompt_recall();
        }
        let caret = if delta < 0 { 0 } else { value.len() };
        self.composer.update(cx, |editor, cx| {
            editor.set_value(value, window, cx);
            editor.set_selected_range(caret..caret, cx);
        });
        self.sync_composer_edit_text(cx);
        self.save_composer_draft(window, cx);
        cx.stop_propagation();
        cx.notify();
    }
}
