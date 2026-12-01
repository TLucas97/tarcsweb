mod attachments;

/// The image viewer's decoded size (width << 32 | height), read by the behavior suite.
pub(crate) static VIEWER_DECODED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Per-frame composer geometry for the behavior suite; `None` keeps recording off.
pub(crate) static FRAME_PROBE: std::sync::Mutex<Option<Vec<serde_json::Value>>> = std::sync::Mutex::new(None);
pub(crate) use attachments::{image_format, prepare_upload_image};
mod drafts;
mod outbox;
mod pickers;
mod queue;
mod settings;
pub(crate) use settings::{PROVIDERS, label_model};
mod typing;
mod widgets;

use crate::{
    protocol::{ActiveSkill, ClientMessage, HandoffPhase, ServerMessage, Status},
    shell::{Desktop, Interrupt},
};
use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler as _, ExternalPaths, Focusable as _,
    FocusHandle, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, TextRun, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{
        Backspace, Enter, Escape, IndentInline, InputEditsEvent, InputEvent, MoveDown, MoveUp,
        OutdentInline, Rope, RopeExt as _, Textarea, TextareaState,
    },
};
use gpui_kit_assets::IconName;
use serde::{Deserialize, Serialize};
use gpui::Bounds;
use std::{
    cell::Cell,
    collections::VecDeque,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

use attachments::Tray;
pub(crate) use drafts::DraftPersistence;
use outbox::Outbox;
use pickers::{Picker, PickerState, SkillRef};
use settings::SettingsPicker;
use typing::{Dictation, DictationPhase, Typing};
use widgets::Widgets;

pub(crate) struct ComposerTriggers {
    add: FocusHandle,
    model: FocusHandle,
    mode: FocusHandle,
    usage: FocusHandle,
    skills: FocusHandle,
    attachment_tools: FocusHandle,
    anchors: Rc<Anchors>,
}

// Last painted window bounds of the composer and its popover triggers.
#[derive(Default)]
struct Anchors {
    composer: Cell<Option<Bounds<Pixels>>>,
    add: Cell<Option<Bounds<Pixels>>>,
    model: Cell<Option<Bounds<Pixels>>>,
    mode: Cell<Option<Bounds<Pixels>>>,
    usage: Cell<Option<Bounds<Pixels>>>,
}

fn anchor_probe(
    anchors: &Rc<Anchors>,
    slot: fn(&Anchors) -> &Cell<Option<Bounds<Pixels>>>,
) -> impl IntoElement {
    let anchors = anchors.clone();
    gpui::canvas(move |bounds, _, _| slot(&anchors).set(Some(bounds)), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

fn probe_frame(composer: Bounds<Pixels>, editor: &TextareaState) -> serde_json::Value {
    let rect = |b: Bounds<Pixels>| {
        [f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)]
    };
    serde_json::json!({
        "len": editor.text().len(),
        "rows": editor.display_map().wrap_row_count(),
        "box": rect(composer),
        "text": editor.text_bounds().map(rect),
        "scroll": f32::from(editor.scroll_offset().y),
        "caret": editor.cursor_layout().map(|(caret, _)| rect(caret)),
        "line": editor.line_height().map(f32::from),
    })
}

impl ComposerTriggers {
    pub(crate) fn composer_height(&self) -> Pixels {
        self.anchors.composer.get().map_or(px(54.), |bounds| bounds.size.height)
    }

    pub(crate) fn new(cx: &Context<Desktop>) -> Self {
        Self {
            add: cx.focus_handle(),
            model: cx.focus_handle(),
            mode: cx.focus_handle(),
            usage: cx.focus_handle(),
            skills: cx.focus_handle(),
            attachment_tools: cx.focus_handle(),
            anchors: Rc::default(),
        }
    }

    pub(crate) fn name(&self, focus: &FocusHandle) -> Option<&'static str> {
        [
            ("plus-trigger", &self.add),
            ("model-trigger", &self.model),
            ("mode-trigger", &self.mode),
            ("usage-trigger", &self.usage),
        ]
        .into_iter()
        .find_map(|(name, handle)| (handle == focus).then_some(name))
    }

    fn picker(&self, picker: Picker) -> Option<&FocusHandle> {
        Some(match picker {
            Picker::Add => &self.add,
            Picker::Model => &self.model,
            Picker::Mode => &self.mode,
            Picker::Usage => &self.usage,
            Picker::Skills => &self.skills,
            _ => return None,
        })
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Draft {
    text: SharedString,
    selection: Range<usize>,
    tray: Tray,
    skills: Vec<SkillRef>,
}

#[derive(Default)]
pub(crate) struct ComposerState {
    owner: Option<String>,
    draft: Draft,
    edit_text: Rope,
    pub(crate) interrupt_count: u64,
    // Closed and inactive tabs share the same 40-draft limit as the web client.
    parked: VecDeque<(String, Draft)>,
    picker: PickerState,
    restore_trigger: Option<FocusHandle>,
    settings: SettingsPicker,
    typing: Typing,
    dictation: Dictation,
    persistence: DraftPersistence,
    outbox: Outbox,
    widgets: Widgets,
    recovery: Option<gpui::Task<()>>,
    composing: bool,
    composition_ended: Option<Instant>,
    placeholder: Option<&'static str>,
    compact: bool,
    text_rows: usize,
    fixed_draft_layout: bool,
    handoff: Option<HandoffPhase>,
    active_skills: Vec<ActiveSkill>,
    selection: Range<usize>,
    selection_pending: Option<gpui::Task<()>>,
    attachment_tools_dismissed: bool,
    selecting_with_mouse: bool,
    link_clicked: Option<Range<usize>>,
    external_file_drag: bool,
}

impl ComposerState {
    fn draft_mut(&mut self, session: &str) -> &mut Draft {
        if self.owner.as_deref() == Some(session) {
            return &mut self.draft;
        }
        if let Some(index) = self.parked.iter().position(|(id, _)| id == session) {
            let existing = self.parked.remove(index).expect("draft index exists");
            self.parked.push_front(existing);
        } else {
            self.parked.push_front((
                session.into(),
                DraftPersistence::read(session).unwrap_or_default(),
            ));
            self.parked.truncate(40);
        }
        &mut self.parked[0].1
    }
}

impl Desktop {
    fn toggle_composer_trigger(
        &mut self,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.composer_triggers.picker(picker).cloned();
        if let Some(focus) = &focus {
            focus.focus(window, cx);
        }
        self.toggle_composer_picker(picker, window, cx);
        self.composer_ui.restore_trigger = focus.filter(|_| !self.composer_ui.picker.is_closed());
    }

    pub(crate) fn restore_composer_trigger_after_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer_ui.picker.is_closed() {
            return;
        }
        let Some(focus) = self.composer_ui.restore_trigger.clone() else { return };
        let desktop = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if app.composer_ui.picker.is_closed()
                    && app.chrome_menu_capture_state().is_none()
                    && !crate::shell::modal_open(window, cx)
                {
                    focus.focus(window, cx);
                }
            });
        });
    }

    pub(crate) fn init_composer(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Ask anything")
                .submit_on_enter(true)
        });
        // The composer sizes the field from its wrapped rows, so a rewrap must render it again.
        cx.observe(&editor, |app, editor, cx| {
            let rows = editor.read(cx).display_map().wrap_row_count();
            if rows != app.composer_ui.text_rows {
                app.composer_ui.text_rows = rows;
                cx.notify();
            }
        })
        .detach();
        let editor_focus = editor.read(cx).focus_handle(cx);
        cx.on_blur(&editor_focus, window, |app, _, cx| {
            app.end_dictation_hold(false, cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |app, window, cx| {
            if !window.is_window_active() {
                app.end_dictation_hold(false, cx);
            }
        })
        .detach();
        cx.observe_window_visibility(window, |app, visibility, _, cx| {
            if !visibility.is_visible() {
                app.end_dictation_hold(false, cx);
            }
        })
        .detach();
        cx.observe_in(&editor, window, |app, editor, window, cx| {
            let marked = editor.update(cx, |editor, cx| {
                editor.marked_text_range(window, cx).is_some()
            });
            if app.composer_ui.composing && !marked {
                app.composer_ui.composition_ended = Some(Instant::now());
            }
            app.composer_ui.composing = marked;
            let range = editor.read(cx).selected_range();
            if range != app.composer_ui.selection
                && (!range.is_empty() || !app.composer_ui.selection.is_empty())
            {
                let wait_for_selection = !range.is_empty() && !app.composer_ui.selecting_with_mouse;
                app.composer_ui.selection = range;
                app.composer_ui.link_clicked = None;
                app.composer_ui.attachment_tools_dismissed = false;
                app.composer_ui.selection_pending = wait_for_selection.then(|| {
                    cx.spawn(async move |app, cx| {
                        cx.background_executor().timer(Duration::from_millis(150)).await;
                        let _ = app.update(cx, |app, cx| {
                            app.composer_ui.selection_pending = None;
                            cx.notify();
                        });
                    })
                });
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&editor, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let picker_closed = app.composer_ui.picker.is_closed();
                let had_link = app.composer_ui.link_clicked.is_some();
                if app.can_write() {
                    app.composer_changed(window, cx);
                }
                app.save_composer_draft(window, cx);
                let editor = app.composer.read(cx);
                let fixed = (editor.text().len() > 4096 || editor.text().lines_len() > 1)
                    && !app.composer_empty(cx)
                    && editor.text().byte(0) != b'/';
                let editor_only = fixed
                    && app.composer_ui.fixed_draft_layout
                    && picker_closed
                    && app.composer_ui.picker.is_closed()
                    && !had_link
                    && app.composer_ui.draft.tray.is_empty();
                app.composer_ui.fixed_draft_layout = fixed;
                if !editor_only {
                    cx.notify();
                }
            }
        })
        .detach();
        cx.subscribe_in(
            &editor,
            window,
            |app, editor, event: &InputEditsEvent, window, cx| {
                let caret = editor.read(cx).selected_range().end;
                let state = &mut app.composer_ui;
                let mut edits = event.edits().iter().peekable();
                while let Some((edit, after)) = edits.next() {
                    if state.draft.tray.has_links() {
                        let caret = if edits.peek().is_some() { edit.new_end_byte } else { caret };
                        let (start, old_end, new_end) =
                            attachments::composer_change(&state.edit_text, after, caret);
                        state.draft.tray.edit_links(start, old_end, new_end);
                    }
                    state.edit_text = after.clone();
                }
                if app.can_write() {
                    app.convert_bullet(event, window, cx);
                }
            },
        )
        .detach();
        cx.on_app_quit(|app, cx| {
            app.flush_composer_draft(cx);
            let drain = app.composer_ui.persistence.drain();
            async move {
                if let Some(drain) = drain {
                    let _ = drain.recv().await;
                }
            }
        })
        .detach();
        editor
    }

    pub(crate) fn reset_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.store.current.clone();
        if self.composer_ui.owner == current {
            return;
        }
        self.reset_transcript_selection();
        self.flush_composer_draft(cx);
        if self.stress.is_none() {
            self.composer_ui.outbox.load();
        }
        let editor = self.composer.read(cx);
        let starting_text = self.composer_ui.owner.is_none().then(|| editor.value());
        let old = std::mem::take(&mut self.composer_ui.draft);
        if let Some(id) = std::mem::replace(&mut self.composer_ui.owner, current.clone())
            && (editor.text().len() != 0 || old.tray.has_pending() || !old.skills.is_empty())
        {
            self.composer_ui.parked.push_front((
                id,
                Draft {
                    text: editor.value(),
                    selection: editor.selected_range(),
                    ..old
                },
            ));
            self.composer_ui.parked.truncate(40);
        }
        if let Some(index) = self
            .composer_ui
            .parked
            .iter()
            .position(|(id, _)| Some(id) == current.as_ref())
            && let Some((_, draft)) = self.composer_ui.parked.remove(index)
        {
            self.composer_ui.draft = draft;
        } else if self.stress.is_none()
            && let Some(draft) = current.as_deref().and_then(DraftPersistence::read)
        {
            self.composer_ui.draft = draft;
        }
        if let Some(text) = starting_text.filter(|text| !text.trim().is_empty())
            && self.composer_ui.draft.text.is_empty()
        {
            self.composer_ui.draft.selection = text.len()..text.len();
            self.composer_ui.draft.text = text;
        }
        self.composer_ui.draft.tray.clear_notice();
        self.composer_ui.picker.close();
        self.composer_ui.fixed_draft_layout = false;
        self.end_dictation_hold(false, cx);
        self.composer_ui.link_clicked = None;
        self.composer_ui.selection_pending = None;
        self.composer_ui.attachment_tools_dismissed = false;
        self.composer_ui.selecting_with_mouse = false;
        self.composer_ui.recovery = None;
        self.reset_prompt_recall();
        self.composer_ui.active_skills.clear();
        self.composer_ui.widgets = Widgets::default();
        self.composer_ui.handoff = None;
        self.composer_ui.composing = false;
        self.composer_ui.composition_ended = None;
        let draft = &mut self.composer_ui.draft;
        self.composer.update(cx, |editor, cx| {
            editor.set_value(std::mem::take(&mut draft.text), window, cx);
            editor.set_selected_range(std::mem::take(&mut draft.selection), cx);
        });
        self.sync_composer_edit_text(cx);
        if self.stress.is_none() && current.is_some() {
            self.focus_composer(window, cx);
            self.restore_attachment_previews(window, cx);
        }
    }

    pub(crate) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        // The replay viewer is modal: focus stays in it, so Enter there can never send the draft.
        if crate::blocks::replay_open(cx) {
            return;
        }
        self.composer
            .update(cx, |state, cx| state.focus(window, cx));
    }

    pub(crate) fn capture_composer_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.capture_attachments(window, cx);
        let Ok(token) = std::env::var("TARCSWEB_GPUI_CAPTURE_COMPOSER") else {
            return;
        };
        if !matches!(token.as_str(), "@" | "/") {
            return;
        }
        self.capture_action(window, cx, move |app, window, cx| {
            let len = app.composer.read(cx).value().len();
            app.replace_composer_text(0..len, token, window, cx);
            app.refresh_typed_picker(window, cx);
        });
    }

    fn composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.composer.update(cx, |editor, cx| {
            editor.marked_text_range(window, cx).is_some()
        })
    }

    fn composer_enter(&mut self, action: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if crate::shell::modal_open(window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.composing(window, cx)
            || self
                .composer_ui
                .composition_ended
                .take()
                .is_some_and(|at| at.elapsed() < Duration::from_millis(30))
        {
            cx.stop_propagation();
            return;
        }
        if !action.shift && !action.secondary && self.accept_typed_picker(false, window, cx) {
            cx.stop_propagation();
            return;
        }
        if !action.shift && !action.secondary {
            self.report_permission_composer_ready(self.permission_composer_ready());
            if self.answer_visible_permission_from_composer(window, cx) {
                return;
            }
        }
        if !action.secondary && self.stress.is_none() && self.continue_composer_list(window, cx) {
            cx.stop_propagation();
            return;
        }
        if action.shift || self.composer_empty(cx) {
            return;
        }
        cx.stop_propagation();
        self.send_prompt(window, cx);
        cx.notify();
    }

    fn send_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer_ui.dictation.phase().is_some() || crate::blocks::replay_open(cx) {
            return;
        }
        if self.composer_empty(cx)
            || self.stress.is_some()
            || self.composer_ui.draft.tray.is_reading()
            || self.composing(window, cx)
        {
            return;
        }
        let Some(session_id) = self.store.current.clone() else {
            self.new_session(window, cx);
            return;
        };
        let value = self.composer.read(cx).value();
        let body = value.trim();
        if self.can_write() && self.run_composer_command(body, window, cx) {
            self.composer_ui.draft.tray.clear_links();
            self.composer
                .update(cx, |editor, cx| editor.set_value("", window, cx));
            self.sync_composer_edit_text(cx);
            self.save_composer_draft(window, cx);
            return;
        }
        let draft = &self.composer_ui.draft;
        if body.is_empty() && draft.tray.is_empty() && draft.skills.is_empty() {
            return;
        }
        let mut text = body.to_owned();
        for (index, skill) in draft.skills.iter().enumerate() {
            if !text.is_empty() {
                text.push_str(if index == 0 { "\n\n" } else { "\n" });
            }
            text.push_str(&format!(
                "Use the skill \"{}\": read and follow {}",
                skill.name.replace('"', "'"),
                skill.path
            ));
        }
        let (files, pastes, links) = draft.tray.payload(&value);
        let stretch = self.stretch_seen_since_prompt();
        let mut message = ClientMessage::prompt(session_id, text);
        if let ClientMessage::Send {
            files: f,
            thumbs,
            pastes: p,
            links: l,
            id,
            seen,
            ..
        } = &mut message
        {
            *f = files;
            *thumbs = draft.tray.thumbnails();
            *p = pastes;
            *l = links;
            *id = Some(Self::composer_message_id());
            *seen = stretch.as_ref().map(|(seen, _)| seen.clone());
        }
        if self.submit_composer_outbox(message, window, cx) {
            if let Some((_, ids)) = stretch {
                self.mark_stretches_reported(ids);
            }
            self.clear_conversation_send_notices();
            self.jump_to_latest();
            self.composer_ui.draft = Draft::default();
            self.reset_prompt_recall();
            self.composer_ui.picker.close();
            self.composer
                .update(cx, |editor, cx| editor.set_value("", window, cx));
            self.sync_composer_edit_text(cx);
            self.flush_composer_draft(cx);
        }
    }

    pub(crate) fn recovering_conversation_prompt(&self) -> bool {
        self.composer_ui.recovery.is_some()
    }

    pub(crate) fn send_recovered_prompt(
        &mut self,
        session: String,
        text: String,
        files: Vec<crate::protocol::Upload>,
        pastes: Vec<String>,
        links: Vec<crate::protocol::TextLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let message = Self::recovered_prompt(session, text, files, pastes, links, None);
        self.send_recovered_message(message, window, cx)
    }

    fn recovered_prompt(
        session: String,
        text: String,
        files: Vec<crate::protocol::Upload>,
        pastes: Vec<String>,
        links: Vec<crate::protocol::TextLink>,
        thumbs: Option<Vec<Option<String>>>,
    ) -> ClientMessage {
        let mut message = ClientMessage::prompt(session, text);
        if let ClientMessage::Send {
            id,
            files: uploads,
            pastes: blocks,
            links: spans,
            thumbs: previews,
            ..
        } = &mut message
        {
            *id = Some(Self::composer_message_id());
            *uploads = (!files.is_empty()).then_some(files);
            *blocks = (!pastes.is_empty()).then_some(pastes);
            *spans = (!links.is_empty()).then_some(links);
            *previews = thumbs;
        }
        message
    }

    fn send_recovered_message(
        &mut self,
        message: ClientMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.submit_composer_outbox(message, window, cx) {
            self.clear_conversation_send_notices();
            self.jump_to_latest();
            cx.notify();
            true
        } else {
            false
        }
    }

    fn composer_message_id() -> String {
        let [a, b, c, d]: [u32; 4] = rand::random();
        format!(
            "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
            b >> 16,
            b & 0xffff,
            c >> 16,
            c & 0xffff
        )
    }

    pub(crate) fn interrupt(&mut self) {
        if self.can_write()
            && self.store.active.transcript.status == Status::Working
            && let Some(session_id) = self.store.current.clone()
            && self.request(ClientMessage::Interrupt { session_id })
        {
            self.composer_ui.interrupt_count += 1;
        }
    }

    pub(crate) fn observe_composer_message(
        &mut self,
        message: &ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.observe_explain(message, window, cx) || self.observe_dictation(message, window, cx) {
            return true;
        }
        self.composer_ui.settings.observe(message);
        if self.observe_composer_outbox(message, window, cx) {
            return true;
        }
        self.observe_composer_widgets(message);
        if let ServerMessage::Notice { message, .. } = message {
            crate::blocks::observe_upload_notice(message, cx);
        }
        if let ServerMessage::Map {
            session_id,
            handoff,
            skills,
            above,
            ..
        } = message
            && self.is_selected(session_id)
        {
            self.composer_ui.handoff = handoff.as_ref().map(|state| state.phase.clone());
            self.composer_ui.active_skills.clone_from(skills);
            self.observe_plugin_attachment(above.as_ref(), window, cx);
        }
        if self
            .composer_ui
            .picker
            .observe(message, self.store.current.as_deref())
        {
            self.refresh_typed_picker(window, cx);
        }
        false
    }

    pub(crate) fn composer_disconnected(&mut self) {
        self.explain_disconnected();
        self.composer_ui.dictation.connected_reset();
        self.composer_ui.picker.disconnected();
        self.composer_ui.settings = SettingsPicker::default();
        self.composer_ui.widgets = Widgets::default();
        self.composer_ui.outbox.disconnected();
    }

    pub(crate) fn sync_composer_edit_text(&mut self, cx: &gpui::App) {
        self.composer_ui.edit_text = self.composer.read(cx).text().clone();
    }

    // Web PluginBand.tsx appendComposer: after the draft, multi-line text as a new paragraph.
    pub(crate) fn append_composer(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_write() || self.store.current.is_none() {
            return false;
        }
        let value = self.composer.read(cx).value().to_string();
        let gap = if value.is_empty() || value.ends_with("\n\n") {
            ""
        } else if text.contains('\n') {
            if value.ends_with('\n') { "\n" } else { "\n\n" }
        } else if value.ends_with(char::is_whitespace) {
            ""
        } else {
            " "
        };
        let end = value.len();
        self.replace_composer_text(end..end, format!("{gap}{text}"), window, cx);
        self.save_composer_draft(window, cx);
        true
    }

    fn replace_composer_text(
        &self,
        range: Range<usize>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = !crate::blocks::replay_open(cx);
        self.composer.update(cx, |editor, cx| {
            editor.set_selected_range(range, cx);
            editor.replace(text, window, cx);
            if focus {
                // `replace` never scrolls; re-placing the caret brings it into view, as typing does.
                let caret = editor.cursor_position();
                editor.set_cursor_position(caret, window, cx);
            }
        });
    }

    fn composer_empty(&self, cx: &Context<Self>) -> bool {
        let draft = &self.composer_ui.draft;
        draft.tray.is_empty()
            && draft.skills.is_empty()
            && self
                .composer
                .read(cx)
                .text()
                .chars()
                .all(char::is_whitespace)
    }

    fn permission_composer_ready(&self) -> bool {
        let draft = &self.composer_ui.draft;
        self.can_write()
            && self.handoff_label().is_none()
            && draft.tray.is_empty()
            && !draft.tray.is_reading()
            && draft.skills.is_empty()
            && self.composer_ui.picker.is_closed()
            && !self.composer_ui.composing
    }

    fn handoff_label(&self) -> Option<&'static str> {
        match self.composer_ui.handoff {
            Some(HandoffPhase::Writing) => {
                Some("Writing the handoff… your message will send after")
            }
            Some(HandoffPhase::Compacting) => Some("Compacting… your message will send after"),
            Some(HandoffPhase::Handing) => Some("Handing over… your message will send after"),
            _ => None,
        }
    }

    pub(crate) fn render_composer(
        &mut self,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.composer_ui.picker.is_closed() {
            self.composer_ui.restore_trigger = None;
        }
        let writable = self.can_write();
        self.composer_ui.external_file_drag &= cx.has_active_drag();
        let external_file_drag = self.composer_ui.external_file_drag;
        let working = self.store.active.transcript.status == Status::Working;
        let hold = self.handoff_label();
        self.report_permission_composer_ready(self.permission_composer_ready());
        let placeholder = hold.unwrap_or(if working {
            "Queue a message…"
        } else {
            "Ask anything"
        });
        if Some(placeholder) != self.composer_ui.placeholder {
            self.composer_ui.placeholder = Some(placeholder);
            self.composer.update(cx, |editor, cx| {
                editor.set_placeholder(placeholder, window, cx)
            });
        }
        let editor = self.composer.read(cx);
        let draft = &self.composer_ui.draft;
        let empty = self.composer_empty(cx);
        let dictating = self.composer_ui.dictation.phase();
        let narrow = width <= px(400.);
        let compact = !draft.tray.has_pending()
            && draft.skills.is_empty()
            && !self.composer_ui.picker.expands()
            && hold.is_none()
            && dictating.is_none()
            && editor.text().lines_len() <= 1
            && editor.text().len() <= 4096
            && (editor.text().len() == 0 || {
                let value = editor.value();
                let gap = if narrow {
                    180.
                } else {
                    306.
                };
                let room = width - px(gap);
                let slack = if self.composer_ui.compact {
                    px(0.)
                } else {
                    px(32.)
                };
                room >= px(96.)
                    && !value.contains('\t')
                    && window
                        .text_system()
                        .shape_line(
                            value.clone(),
                            px(16. * self.text_scale.multiplier()),
                            &[TextRun {
                                len: value.len(),
                                font: gpui::font(self.panel_ui.preferences.message_font()),
                                color: self.palette.ink,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }],
                            None,
                        )
                        .width
                        + slack
                        <= room
            });
        self.composer_ui.compact = compact;
        let stop = working && empty && hold.is_none();
        let focused = editor.focus_handle(cx).is_focused(window);
        let palette = self.palette;
        let weak = cx.weak_entity();
        let session = self.store.current.clone();
        // styles.css `.input textarea`: line 24px and min 48px scaled, max 208px, no padding.
        let line_height = (24. * self.text_scale.multiplier()).round();
        let rows = self.composer.read(cx).display_map().wrap_row_count().max(1);
        let text_height = if compact {
            line_height
        } else {
            (rows.max(2) as f32 * line_height).min(208.)
        };
        let text = Textarea::new(&self.composer)
            .aria_label("Message")
            .appearance(false)
            .with_size(gpui_component::Size::XSmall)
            .readonly(self.stress.is_some() && !self.stress_composer)
            .text_size(px(16. * self.text_scale.multiplier()))
            .line_height(px(line_height))
            .h(px(text_height))
            .w_full()
            .on_paste(move |item, window, cx| {
                Self::handle_composer_paste(&weak, session.as_deref(), item, window, cx)
            });
        let text = div()
            .flex_1()
            .min_w_0()
            .when(compact, |text| text.ml(px(-1.)))
            .capture_key_down(cx.listener(Self::dictation_key_down))
            .capture_key_up(cx.listener(|app, event: &gpui::KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" {
                    app.end_dictation_hold(false, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.close_manual_composer_picker(cx);
                    app.composer_ui.selecting_with_mouse = true;
                    app.composer_ui.selection_pending = None;
                    app.composer_ui.link_clicked = None;
                    app.composer_ui.attachment_tools_dismissed = false;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.composer_ui.selecting_with_mouse = false;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    if app.composer_ui.selecting_with_mouse {
                        app.composer_ui.selecting_with_mouse = false;
                        cx.notify();
                    }
                }),
            )
            .id("composer-text")
            .when(!draft.tray.is_empty(), |text| {
                text.on_click(cx.listener(|app, event: &gpui::ClickEvent, _, cx| {
                    if !event.is_right_click() && event.click_count() == 1 {
                        app.inspect_composer_link(cx);
                    }
                }))
            })
            .capture_action(
                cx.listener(|app, action: &Enter, window, cx| {
                    app.composer_enter(action, window, cx)
                }),
            )
            .capture_action(
                cx.listener(|app, _: &Backspace, window, cx| app.composer_backspace(window, cx)),
            )
            .capture_action(cx.listener(|app, _: &Escape, window, cx| {
                if app.composing(window, cx)
                    || app.end_dictation_hold(true, cx)
                    || app.dismiss_attachment_tools(cx)
                    || app.close_composer_picker(cx)
                {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &MoveDown, window, cx| {
                app.move_composer_picker(1, window, cx);
                app.recall_prompt(1, window, cx);
            }))
            .capture_action(cx.listener(|app, _: &MoveUp, window, cx| {
                app.move_composer_picker(-1, window, cx);
                app.recall_prompt(-1, window, cx);
            }))
            .capture_action(cx.listener(|app, _: &IndentInline, window, cx| {
                if !app.composing(window, cx) && app.accept_typed_picker(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &OutdentInline, window, cx| {
                if !app.can_write() || app.composing(window, cx) {
                    return;
                }
                use crate::protocol::Mode;
                let mode = match app.store.selected().map(|s| &s.mode) {
                    Some(Mode::Default) => Mode::AcceptEdits,
                    Some(Mode::AcceptEdits) => Mode::Plan,
                    _ => Mode::Default,
                };
                app.set_composer_mode(mode);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(text)
            .children(self.render_composer_link_marks());
        let add = Button::new("composer-add").cursor_pointer()
            .track_focus(&self.composer_triggers.add)
            .accessibility_label("Attach and more")
            .tooltip("Attach, skills and more")
            .group("composer-attach")
            // Open, the web + turns 45° into an × on a soft disc.
            .child(div().id("attach-icon").group_hover("composer-attach", |icon| icon.text_color(palette.ink))
                .when(self.composer_ui.picker.expands(), |icon| icon.text_color(palette.ink))
                .child(crate::dock::path_icon(12, "M6 1v10M1 6h10").size(px(12.)).transform(
                    gpui::Transformation::rotate(gpui::radians(if self.composer_ui.picker.expands() {
                        std::f32::consts::FRAC_PI_4
                    } else {
                        0.
                    })),
                )))
            .small()
            .custom(
                gpui_component::button::ButtonCustomVariant::new(cx)
                    .foreground(palette.muted)
                    .hover(palette.soft)
                    .active(palette.soft),
            )
            .when(self.composer_ui.picker.expands(), |button| button.bg(palette.soft))
            .size(px(30.))
            .rounded(px(14.))
            .disabled(!writable)
            .on_click(cx.listener(|app, _, window, cx| {
                app.toggle_composer_trigger(Picker::Add, window, cx)
            }));
        let send_label = if stop {
            "Stop"
        } else if hold.is_some() {
            "Send after the handoff"
        } else if working {
            "Queue message"
        } else {
            "Send"
        };
        let send_disabled =
            self.stress.is_some() || stop && !writable || !stop && draft.tray.is_reading();
        let controls = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(self.composer_settings_controls(compact, narrow, cx))
            .child(
                div().relative()
                    .child(self.composer_usage_button(cx))
                    .child(anchor_probe(&self.composer_triggers.anchors, |a| &a.usage)),
            )
            .child(
                Button::new("composer-submit")
                    // styles.css:278 `.send:disabled` keeps the arrow.
                    .when(!(send_disabled || (dictating.is_some() && !stop)), |b| b.cursor_pointer())
                    .ml(px(4.))
                    .accessibility_label(send_label)
                    .tooltip(if stop { "Stop (Esc)" } else { send_label })
                    .icon(if stop {
                        IconName::Square
                    } else {
                        IconName::ArrowUp
                    })
                    .primary()
                    .when(!send_disabled, |button| {
                        button.bg(palette.fill).text_color(palette.on_fill)
                    })
                    .rounded(px(16.))
                    .w(px(32.))
                    .h(px(32.))
                    .disabled(send_disabled || (dictating.is_some() && !stop))
                    .on_click(cx.listener(|app, _, window, cx| {
                        if app.store.active.transcript.status == Status::Working
                            && app.composer_empty(cx)
                            && app.handoff_label().is_none()
                        {
                            app.interrupt();
                        } else {
                            app.send_prompt(window, cx);
                        }
                        cx.notify();
                    })),
            );
        let add = div()
            .relative()
            .flex_none()
            .child(add)
            .child(anchor_probe(&self.composer_triggers.anchors, |a| &a.add));
        let footer = div().flex().w_full().items_center().gap(px(4.)).child(add);
        let layout = if compact {
            footer.child(text).child(controls)
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(self.render_attachment_tray(cx))
                .child(div().pt(px(9.)).pb(px(5.)).pl(px(1.)).pr(px(2.)).child(text))
                .child(
                    footer
                        .children(hold.map(|label| {
                            div()
                                .text_size(px(12.))
                                .text_color(palette.muted)
                                .child(label)
                        }))
                        .children(self.composer_argument_hint(cx))
                        .children(self.render_dictation_tag(width < px(720.)))
                        .child(div().flex_1())
                        .children(self.composer_active_skills(cx))
                        .child(controls),
                )
        };
        let composer = div()
            .id("composer")
            .role(gpui::Role::Group)
            .aria_label("Composer")
            .relative()
            .w_full()
            .min_h(px(52.))
            .flex()
            .flex_col()
            .justify_center()
            .pl(px(11.))
            .pr(px(10.))
            .pt(px(if compact { 9. } else { 5. }))
            .pb(px(9.))
            .rounded(px(if compact { 26. } else { 16. }))
            .bg(palette.surface)
            .shadow({
                let base = gpui::BoxShadow::new(px(0.), px(8.), palette.ink.opacity(0.25))
                    .blur_radius(px(24.))
                    .spread_radius(px(-16.));
                let listening = dictating == Some(DictationPhase::Listening);
                let mut shadows = vec![gpui::BoxShadow::new(
                    px(0.), px(0.), if external_file_drag || listening { palette.accent } else { palette.line2 },
                ).spread_radius(px(if external_file_drag { 2. } else if listening { 1.5 } else { 1. }))];
                if external_file_drag {
                    shadows.push(base);
                } else if listening {
                    shadows.push(gpui::BoxShadow::new(px(0.), px(0.), palette.accent.opacity(0.14))
                        .spread_radius(px(5.)));
                } else if focused {
                    shadows.push(gpui::BoxShadow::new(px(0.), px(0.), palette.accent.opacity(0.10))
                        .spread_radius(px(4.)));
                }
                shadows
            })
            .on_drag_move(cx.listener(|app, _: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                if !app.composer_ui.external_file_drag {
                    app.composer_ui.external_file_drag = true;
                    cx.notify();
                }
            }))
            .capture_action(cx.listener(|app, _: &Interrupt, window, cx| {
                if app.composing(window, cx) {
                    app.focus_composer(window, cx);
                    cx.stop_propagation();
                } else if app.end_dictation_hold(true, cx) || app.dismiss_attachment_tools(cx) {
                    app.focus_composer(window, cx);
                    cx.stop_propagation();
                } else if app.close_composer_picker(cx) {
                    if let Some(focus) = app.composer_ui.restore_trigger.take() {
                        focus.focus(window, cx);
                    } else {
                        app.focus_composer(window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(layout)
            .child({
                let anchors = self.composer_triggers.anchors.clone();
                let editor = self.composer.clone();
                gpui::canvas(move |bounds, window, cx| {
                    let previous = anchors.composer.replace(Some(bounds));
                    if previous != Some(bounds) {
                        window.request_animation_frame();
                    }
                    if let Some(frames) = FRAME_PROBE.lock().ok().as_mut().and_then(|p| p.as_mut()) {
                        frames.push(probe_frame(bounds, editor.read(cx)));
                    }
                }, |_, _, _, _| {}).absolute().inset_0()
            })
            .children(self.render_composer_popup(width, window, cx))
            .children(
                writable
                    .then(|| self.render_attachment_selection(window, cx))
                    .flatten(),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(self.render_composer_outbox(cx))
            .child(composer)
            .children(self.render_transcript_overlays(window, cx))
    }
}
