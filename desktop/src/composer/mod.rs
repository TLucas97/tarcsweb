use crate::i18n::tr;
mod attachments;

/// The image viewer's decoded size (width << 32 | height), read by the behavior suite.
pub(crate) static VIEWER_DECODED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Per-frame composer geometry for the behavior suite; `None` keeps recording off.
pub(crate) static FRAME_PROBE: std::sync::Mutex<Option<Vec<serde_json::Value>>> = std::sync::Mutex::new(None);
pub(crate) use attachments::{AttachmentIssue, image_format, prepare_upload_image};
mod drafts;
mod focus;
mod linked_session;
pub(crate) mod outbox;
mod pickers;
mod queue;
mod settings;
pub(crate) use settings::{PROVIDERS, label_model};
mod typing;
mod widgets;

use crate::{
    protocol::{ActiveSkill, ClientMessage, HandoffPhase, ServerMessage, Status},
    shell::{Desktop, Interrupt},
    theme::TypeRole,
};
use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler as _, ExternalPaths, Focusable as _,
    FocusHandle, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, TextRun, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, FocusTrapElement as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{
        Backspace, Enter, Escape, IndentInline, InputEditsEvent, InputEvent, MoveDown, MoveUp,
        OutdentInline, Rope, RopeExt as _, Textarea, TextareaState,
    },
};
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
    frame: FocusHandle,
    focus_panel: FocusHandle,
    add: FocusHandle,
    model: FocusHandle,
    effort: FocusHandle,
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
    // The height outside focus mode; the layout around the composer reads this one.
    resting_height: Cell<Option<Pixels>>,
    painted_height: Cell<Option<Pixels>>,
    painted_prompt: Cell<Option<gpui::Point<Pixels>>>,
    text_height: Cell<Option<Pixels>>,
    compact_text_inset: Cell<Option<(bool, Pixels)>>,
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

    /// The height the panels, list and notices leave room for: focus mode floats above and never pushes them.
    pub(crate) fn layout_height(&self) -> Pixels {
        self.anchors.resting_height.get().unwrap_or_else(|| self.composer_height())
    }

    pub(crate) fn new(cx: &Context<Desktop>) -> Self {
        Self {
            frame: cx.focus_handle(),
            focus_panel: cx.focus_handle(),
            add: cx.focus_handle(),
            model: cx.focus_handle(),
            effort: cx.focus_handle(),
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
    mentions: Rc<[Range<usize>]>,
    pub(crate) interrupt_count: u64,
    // Closed and inactive tabs share the same 40-draft limit as the web client.
    parked: VecDeque<(String, Draft)>,
    picker: PickerState,
    restore_trigger: Option<FocusHandle>,
    settings: SettingsPicker,
    typing: Typing,
    focus: focus::FocusMode,
    dictation: Dictation,
    persistence: DraftPersistence,
    outbox: Outbox,
    widgets: Widgets,
    recovery: Option<gpui::Task<()>>,
    composing: bool,
    composition_ended: Option<Instant>,
    placeholder: Option<&'static str>,
    compact: bool,
    shape_motion: Option<ShapeMotion>,
    plus_rotation: Option<(bool, Instant, f32)>,
    text_rows: usize,
    fixed_draft_layout: bool,
    handoff: Option<HandoffPhase>,
    send_press: ButtonPress,
    active_skills: Vec<ActiveSkill>,
    selection: Range<usize>,
    selection_pending: Option<gpui::Task<()>>,
    attachment_tools_dismissed: bool,
    selecting_with_mouse: bool,
    link_clicked: Option<Range<usize>>,
    external_file_drag: bool,
}

#[derive(Clone, Copy)]
struct ShapeMotion {
    started: Instant,
    radius: f32,
    height: Pixels,
    prompt: Option<gpui::Point<Pixels>>,
}

pub(crate) struct ButtonPress {
    down: bool,
    from: f32,
    changed: Instant,
}

impl Default for ButtonPress {
    fn default() -> Self {
        Self { down: false, from: 1., changed: Instant::now() }
    }
}

impl ButtonPress {
    pub(crate) fn set(&mut self, down: bool, seconds: f32, ease: [f32; 4]) -> bool {
        if self.down == down {
            return false;
        }
        self.from = self.sample(seconds, ease, true).0;
        self.changed = Instant::now();
        self.down = down;
        true
    }

    pub(crate) fn sample(&self, seconds: f32, ease: [f32; 4], motion: bool) -> (f32, bool) {
        let target = if self.down { 0.97 } else { 1. };
        if !motion {
            return (1., false);
        }
        let progress = (self.changed.elapsed().as_secs_f32() / seconds).min(1.);
        let scale = self.from + (target - self.from) * crate::theme::bezier(ease, progress);
        (scale, progress < 1. && self.from != target)
    }
}

const SEND_EASE: [f32; 4] = [0., 0., 0.58, 1.];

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
                .placeholder(tr("Ask anything"))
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
            if !app.pointer_dictation() {
                app.end_dictation_hold(false, cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |app, window, cx| {
            if !window.is_window_active() {
                app.end_dictation_hold(false, cx);
            } else {
                app.check_mcp_sign_ins(cx);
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
            match event {
                InputEvent::Focus => app.composer_focus_changed(true),
                InputEvent::Blur => app.composer_focus_changed(false),
                _ => {}
            }
            if matches!(event, InputEvent::Change) {
                let picker_closed = app.composer_ui.picker.is_closed();
                let had_link = app.composer_ui.link_clicked.is_some();
                if app.can_write() {
                    app.composer_changed(window, cx);
                }
                app.save_composer_draft(window, cx);
                let editor = app.composer.read(cx);
                let mentions = attachments::composer_mention_marks(editor.text());
                let mention_marks_changed = app.composer_ui.mentions.as_ref() != mentions.as_slice();
                if mention_marks_changed {
                    app.composer_ui.mentions = mentions.into();
                }
                let fixed = (editor.text().len() > 4096 || editor.text().lines_len() > 1)
                    && !app.composer_empty(cx)
                    && editor.text().byte(0) != b'/';
                let editor_only = fixed
                    && app.composer_ui.fixed_draft_layout
                    && picker_closed
                    && app.composer_ui.picker.is_closed()
                    && !had_link
                    && !mention_marks_changed
                    && app.composer_ui.draft.tray.is_empty();
                app.composer_ui.fixed_draft_layout = fixed;
                if editor_only {
                    // The editor paints live. Let the other parts reuse their last frame.
                    crate::shell::part::mark_ambient_frame(window, cx);
                } else {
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
        self.composer_ui.send_press = ButtonPress::default();
        self.composer_ui.fixed_draft_layout = false;
        self.composer_ui.focus = focus::FocusMode::default();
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
            if !self.composer_empty(cx) {
                self.warm_current_spare();
            }
        }
    }

    pub(crate) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        // The replay viewer is modal: focus stays in it, so Enter there can never send the draft.
        if crate::blocks::replay_open(cx) || crate::theme::focus_overlay::focus_open(cx) {
            return;
        }
        self.composer_ui.typing.app_focus();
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
        if self.composer_ui.dictation.phase().is_some()
            || crate::blocks::replay_open(cx)
            || crate::theme::focus_overlay::focus_open(cx)
        {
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
        if self.observe_explain(message, window, cx)
            || self.observe_dictation(message, window, cx)
            || crate::media::captions::observe(message, window, cx)
        {
            return true;
        }
        self.observe_composer_settings(message);
        self.observe_conversation_turn_start(message);
        if self.observe_composer_outbox(message, window, cx) {
            return true;
        }
        self.observe_composer_widgets(message, cx);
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
            if matches!(message, ServerMessage::Mentions { .. }) {
                self.sync_reference_path(window, cx);
            }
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
        self.composer_ui.mentions = attachments::composer_mention_marks(&self.composer_ui.edit_text).into();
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
        let focus = !crate::blocks::replay_open(cx) && !crate::theme::focus_overlay::focus_open(cx);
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

    pub(crate) fn handoff_label(&self) -> Option<&'static str> {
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
        let hold = self.handoff_label().map(tr);
        self.report_permission_composer_ready(self.permission_composer_ready());
        let placeholder = hold.unwrap_or(if working {
            tr("Queue a message…")
        } else {
            tr("Ask anything")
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
        let rows = editor.display_map().wrap_row_count().max(1);
        let compact_inset = self
            .composer_triggers
            .anchors
            .compact_text_inset
            .get()
            .filter(|(was_narrow, _)| *was_narrow == narrow)
            .map(|(_, inset)| inset);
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
                let room = width - compact_inset.unwrap_or(px(gap)).max(px(gap));
                let slack = if self.composer_ui.compact {
                    px(0.)
                } else {
                    px(32.)
                };
                room >= px(96.)
                    && (!self.composer_ui.compact || rows == 1)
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
        let line_height = (24. * self.text_scale.multiplier()).round();
        let natural_text_height = rows.max(2) as f32 * line_height;
        let motion = self.window_visible && !cx.reduce_motion() && !self.lite_mode();
        let shape_progress = |started: Instant| {
            crate::dock::css_out((started.elapsed().as_secs_f32() / 0.26).min(1.))
        };
        let anchors = &self.composer_triggers.anchors;
        if !motion {
            self.composer_ui.shape_motion = None;
        } else if compact != self.composer_ui.compact && let Some(height) = anchors.painted_height.get() {
            let previous = if self.composer_ui.compact { 26. } else { 16. };
            let radius = self.composer_ui.shape_motion.map_or(previous, |motion| {
                motion.radius + (previous - motion.radius) * shape_progress(motion.started)
            });
            self.composer_ui.shape_motion = Some(ShapeMotion {
                started: Instant::now(),
                radius,
                height,
                prompt: anchors.painted_prompt.get(),
            });
        }
        self.fit_composer_focus(compact, natural_text_height, window, cx);
        self.composer_ui.compact = compact;
        let expanded = self.composer_focus_open();
        let layered = self.composer_focus_layered();
        let target_radius = if compact { 26. } else { 16. };
        let shape = match self.composer_ui.shape_motion {
            Some(motion) if !layered && motion.started.elapsed() < Duration::from_millis(260) => {
                window.request_animation_frame();
                Some((motion, shape_progress(motion.started)))
            }
            _ => {
                self.composer_ui.shape_motion = None;
                None
            }
        };
        let radius = px(shape.map_or(target_radius, |(motion, progress)| {
            motion.radius + (target_radius - motion.radius) * progress
        }));
        let show_toggle = self.composer_ui.focus.show_toggle();
        let compact_text_height = natural_text_height.min(focus::COMPACT_TEXT_MAX);
        let panel_height = self.composer_focus_height(compact, compact_text_height, window);
        if layered && self.composer_ui.focus.is_moving() {
            window.request_animation_frame();
        }
        let draft = &self.composer_ui.draft;
        let stop = working && empty && hold.is_none();
        let focused = self.composer_triggers.frame.contains_focused(window, cx);
        let palette = self.palette;
        let weak = cx.weak_entity();
        let session = self.store.current.clone();
        // styles.css `.input textarea`: line 24px and min 48px scaled, max 208px, no padding.
        let text_height = if compact {
            line_height
        } else {
            compact_text_height
        };
        let text = Textarea::new(&self.composer)
            .aria_label(tr("Message"))
            .appearance(false)
            .with_size(gpui_component::Size::XSmall)
            .readonly(self.stress.is_some() && !self.stress_composer)
            .text_size(px(16. * self.text_scale.multiplier()))
            .line_height(px(line_height))
            .h(px(text_height))
            .when(expanded, |text| text.h(gpui::relative(1.)))
            .w_full()
            .on_paste(move |item, window, cx| {
                Self::handle_composer_paste(&weak, session.as_deref(), item, window, cx)
            });
        let text = div()
            .flex_1()
            .min_w_0()
            .when(expanded, |text| text.size_full().overflow_hidden())
            .when(compact, |text| text.ml(px(-1.)))
            .capture_key_down(cx.listener(Self::dictation_key_down))
            .capture_key_up(cx.listener(|app, event: &gpui::KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" && !app.pointer_dictation() {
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
                    || app.escape_composer_focus(window, cx)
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
        let text = focus::MovingPrompt {
            child: text.into_any_element(),
            anchors: self.composer_triggers.anchors.clone(),
            motion: shape.and_then(|(motion, progress)| Some((motion.prompt?, progress))),
        };
        let plus_open = self.composer_ui.picker.expands();
        let plus_angle = |open| if open { std::f32::consts::FRAC_PI_4 } else { 0. };
        let angle_at = |open, from, started: Instant| {
            let progress = (started.elapsed().as_secs_f32() / 0.2).min(1.);
            from + (plus_angle(open) - from) * crate::theme::bezier(crate::theme::OUT, progress)
        };
        let (open, started, from) = self.composer_ui.plus_rotation
            .unwrap_or((plus_open, Instant::now(), plus_angle(plus_open)));
        if open != plus_open {
            self.composer_ui.plus_rotation = Some((plus_open, Instant::now(), angle_at(open, from, started)));
        } else if self.composer_ui.plus_rotation.is_none() {
            self.composer_ui.plus_rotation = Some((open, started, from));
        }
        let (open, started, from) = self.composer_ui.plus_rotation.unwrap();
        let angle = if motion && started.elapsed() < Duration::from_millis(200) && from != plus_angle(open) {
            window.request_animation_frame();
            angle_at(open, from, started)
        } else {
            plus_angle(open)
        };
        let add = Button::new("composer-add").cursor_pointer()
            .track_focus(&self.composer_triggers.add)
            .accessibility_label(tr("Attach and more"))
            .tooltip(tr("Attach, voice, skills and more"))
            .group("composer-attach")
            // Open, the web + turns 45° into an × on a soft disc.
            .child(div().id("attach-icon").group_hover("composer-attach", |icon| icon.text_color(palette.ink))
                .when(plus_open, |icon| icon.text_color(palette.ink))
                .child(crate::dock::path_icon(12, "M6 1v10M1 6h10").size(px(12.)).transform(
                    gpui::Transformation::rotate(gpui::radians(angle)),
                )))
            .small()
            .custom(
                gpui_component::button::ButtonCustomVariant::new(cx)
                    .foreground(palette.muted)
                    .hover(palette.soft)
                    .active(palette.soft),
            )
            .when(plus_open, |button| button.bg(palette.soft))
            .size(px(28.))
            .rounded_full()
            .disabled(!writable)
            .on_click(cx.listener(|app, _, window, cx| {
                app.toggle_composer_trigger(Picker::Add, window, cx)
            }));
        let send_label = if stop {
            tr("Stop")
        } else if draft.tray.is_reading() {
            tr("Reading attachments…")
        } else if hold.is_some() {
            tr("Send after the handoff")
        } else if working {
            tr("Queue message")
        } else {
            tr("Send")
        };
        let send_disabled = self.stress.is_some()
            || stop && !writable
            || !stop && (draft.tray.is_reading() || dictating.is_some());
        let mic_pressed = self.pointer_dictation();
        let mic_enabled = self.mic_enabled();
        let mic_title = self.mic_title();
        let mic = (self.show_mic() && !(compact && width <= px(340.))).then(|| {
            div().id("composer-mic").role(gpui::Role::Button)
                .aria_label(if mic_pressed { tr("Stop dictating") } else { tr("Dictate") })
                .aria_toggled(if mic_pressed { gpui::accesskit::Toggled::True } else { gpui::accesskit::Toggled::False })
                .size(px(30.)).flex().items_center().justify_center().rounded(px(8.))
                .text_color(if mic_pressed { palette.accent_text } else { palette.muted })
                .when(mic_pressed, |el| el.bg(palette.appearance.color("--coral-wash").unwrap_or(palette.selection)))
                .when(mic_enabled, |el| el.cursor_pointer().hover(|style| style.bg(palette.soft)))
                .when(!mic_enabled, |el| el.opacity(0.35))
                .tooltip(move |window, cx| crate::theme::Tip::new(mic_title.clone()).build(window, cx))
                .child(Self::mic_icon().size(px(15.)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(|_, window, cx| {
                    crate::media::transcribe::dictation_toggle(window, cx);
                })
        });
        let (send_scale, send_animating) = self.composer_ui.send_press.sample(
            0.16, SEND_EASE, !send_disabled && self.window_visible && !cx.reduce_motion() && !self.lite_mode(),
        );
        if send_animating {
            window.request_animation_frame();
        }
        let glyph = if stop {
            div().size(px(7. * send_scale)).rounded(px(1.6 * send_scale)).bg(palette.on_fill).into_any_element()
        } else {
            settings::menu_icon(14, "M7 12V2M3 6l4-4 4 4", 1.6)
                .size(px(14. * send_scale)).text_color(palette.on_fill).into_any_element()
        };
        let send_fill = if hold.is_some() { palette.muted } else { palette.fill };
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
            .children(mic)
            .child(div().id("composer-send-control")
                .capture_any_mouse_down(cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                    if !send_disabled && event.button == MouseButton::Left && app.composer_ui.send_press.set(true, 0.16, SEND_EASE) {
                        cx.notify();
                    }
                }))
                .capture_any_mouse_up(cx.listener(|app, event: &gpui::MouseUpEvent, _, cx| {
                    if event.button == MouseButton::Left && app.composer_ui.send_press.set(false, 0.16, SEND_EASE) {
                        cx.notify();
                    }
                }))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|app, _, _, cx| {
                    if app.composer_ui.send_press.set(false, 0.16, SEND_EASE) {
                        cx.notify();
                    }
                }))
                .child(
                Button::new("composer-submit")
                    .when(!send_disabled, |b| b.cursor_pointer())
                    .ml(px(4.))
                    .accessibility_label(send_label)
                    .tooltip(if stop { tr("Stop (Esc)") } else { send_label })
                    .ghost()
                    .p_0()
                    .child(div().size(px(32. * send_scale)).rounded_full().bg(send_fill)
                        .flex().items_center().justify_center()
                        .when(send_disabled, |disc| disc.opacity(0.35))
                        .child(glyph))
                    .rounded(px(16.))
                    .w(px(32.))
                    .h(px(32.))
                    .disabled(send_disabled)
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
                    }))),
            );
        let add = div()
            .relative()
            .flex_none()
            .child(add)
            .child(anchor_probe(&self.composer_triggers.anchors, |a| &a.add));
        let footer = div().flex().w_full().items_center().gap(px(4.)).child(add)
            .children(self.composer_linked_session(cx));
        let layout = if compact {
            footer.child(text).child(controls)
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .when(layered, |layout| layout.flex_1().min_h_0())
                // The toggle floats in the top-right corner; content keeps clear of it instead of getting a row of its own.
                .children(self.render_attachment_tray(expanded.then_some(window.viewport_size().height), cx)
                    .map(|tray| div().when(show_toggle, |tray| tray.pr(px(focus::TOGGLE_CLEAR)))
                        .when_some(shape, |tray, (_, progress)| tray.opacity(progress)).child(tray)))
                .children(self.render_attachment_status(cx)
                    .map(|note| div().when(show_toggle, |note| note.pr(px(focus::TOGGLE_CLEAR)))
                        .when_some(shape, |note, (_, progress)| note.opacity(progress)).child(note)))
                .child(
                    div().relative().pt(px(9.)).pb(px(5.)).pl(px(1.)).pr(px(2.))
                        .when(layered, |text| text.flex_1().min_h_0().overflow_hidden())
                        .when(show_toggle, |text| text.pl_0().pr(px(focus::TOGGLE_CLEAR)))
                        .child(text),
                )
                .child(
                    footer.flex_none()
                        .children(hold.map(|label| {
                            div()
                                .id("composer-handoff")
                                .role(gpui::Role::Status)
                                .flex_1().min_w_0().flex().items_center().gap(px(7.)).pl(px(4.))
                                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                                .text_color(palette.accent_text)
                                .child(crate::dock::led::Led::new(
                                    "composer-handoff-led", crate::dock::led::LedPattern::Calm,
                                    palette.accent, palette.line, !self.lite_mode() && self.window_visible,
                                ).in_slot(10.))
                                .child(div().min_w_0().truncate().child(label))
                        }))
                        .children(self.composer_argument_hint(cx))
                        .children(self.render_dictation_tag(width < px(720.), window, cx))
                        .children(hold.is_none().then(|| div().flex_1()))
                        .children(self.composer_active_skills(cx))
                        .child(controls),
                )
        };
        let shadows = {
            let shadow = match palette.appearance {
                crate::theme::Appearance::Light | crate::theme::Appearance::Mist => gpui::Hsla::from(gpui::rgb(0x3c321e)).opacity(0.25),
                crate::theme::Appearance::Dark | crate::theme::Appearance::Forest | crate::theme::Appearance::Kanagawa | crate::theme::Appearance::Flexoki | crate::theme::Appearance::Gruvbox | crate::theme::Appearance::Nord => gpui::black().opacity(0.40),
                crate::theme::Appearance::Carbon => gpui::black().opacity(0.50),
            };
            let base = gpui::BoxShadow::new(px(0.), px(8.), shadow)
                .blur_radius(px(12.))
                .spread_radius(px(-16.));
            let listening = dictating == Some(DictationPhase::Listening);
            let mut shadows = vec![gpui::BoxShadow::new(
                px(0.), px(0.), if external_file_drag || listening { palette.accent } else { palette.line2 },
            ).spread_radius(px(if external_file_drag { 2. } else if listening { 1.5 } else { 1. }))];
            if !external_file_drag && listening {
                shadows.push(gpui::BoxShadow::new(px(0.), px(0.), palette.accent.opacity(0.14))
                    .spread_radius(px(5.)));
            } else if !external_file_drag && focused {
                // Focus stays quiet; the accent is kept for dictation and file drops.
                shadows.push(gpui::BoxShadow::new(px(0.), px(0.), palette.ink.opacity(0.06))
                    .spread_radius(px(4.)));
            }
            shadows.push(base);
            shadows
        };
        let mut composer = div()
            .id("composer")
            .track_focus(&self.composer_triggers.frame)
            .role(if expanded { gpui::Role::Dialog } else { gpui::Role::Group })
            .aria_label(if expanded { tr("Composer focus mode") } else { tr("Composer") })
            .relative()
            .w_full()
            .min_h(px(52.))
            .flex()
            .flex_col()
            .justify_center()
            .when(layered, |composer| composer.occlude())
            .when_some(panel_height, |composer, height| composer.h(height))
            .pl(px(11.))
            .pr(px(10.))
            .pt(px(if compact { 9. } else { 5. }))
            .pb(px(9.));
        if let Some((motion, progress)) = shape {
            let anchors = self.composer_triggers.anchors.clone();
            composer = composer.child(gpui::canvas(
                move |bounds, _, _| {
                    let height = motion.height + (bounds.size.height - motion.height) * progress;
                    anchors.painted_height.set(Some(height));
                    Bounds::new(
                        gpui::point(bounds.left(), bounds.bottom() - height),
                        gpui::size(bounds.size.width, height),
                    )
                },
                move |_, bounds, window, _| {
                    window.paint_drop_shadows(bounds, gpui::Corners::all(radius), &shadows);
                    window.paint_quad(gpui::quad(
                        bounds, radius, palette.surface, px(0.),
                        palette.line, gpui::BorderStyle::Solid,
                    ));
                },
            ).absolute().inset_0());
        } else {
            composer = composer.rounded(radius).bg(palette.surface).shadow(shadows);
        }
        let composer = composer
            .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| {
                if !window.default_prevented() {
                    app.focus_composer(window, cx);
                    window.prevent_default();
                }
            }))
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
                } else if app.escape_composer_focus(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .when(show_toggle, |composer| {
                composer.child(
                    div().absolute().top(px(focus::TOGGLE_INSET)).right(px(focus::TOGGLE_INSET))
                        .when_some(shape, |toggle, (_, progress)| toggle.opacity(progress))
                        .child(self.render_composer_focus_toggle(cx)),
                )
            })
            .child(layout)
            .child({
                let anchors = self.composer_triggers.anchors.clone();
                let editor = self.composer.clone();
                gpui::canvas(move |bounds, window, cx| {
                    let editor = editor.read(cx);
                    if shape.is_none() {
                        anchors.painted_height.set(Some(bounds.size.height));
                    }
                    anchors.text_height.set(Some(px(text_height)));
                    if !layered {
                        anchors.resting_height.set(Some(bounds.size.height));
                    }
                    if compact {
                        let text_width = editor.input_bounds().size.width;
                        if text_width > px(0.) {
                            // GPUI wraps 10px before the end of the text viewport.
                            let inset = bounds.size.width - text_width + px(10.);
                            anchors.compact_text_inset.set(Some((narrow, inset)));
                        }
                    }
                    let previous = anchors.composer.replace(Some(bounds));
                    if previous != Some(bounds) {
                        window.request_animation_frame();
                    }
                    if let Some(frames) = FRAME_PROBE.lock().ok().as_mut().and_then(|p| p.as_mut()) {
                        let height = anchors.painted_height.get().unwrap_or(bounds.size.height);
                        let painted = Bounds::new(
                            gpui::point(bounds.left(), bounds.bottom() - height),
                            gpui::size(bounds.size.width, height),
                        );
                        frames.push(probe_frame(painted, editor));
                    }
                }, |_, _, _, _| {}).absolute().inset_0()
            })
            .children(self.render_composer_add_handoff(window, cx))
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
            .children(self.render_composer_focus_scrim(window, cx))
            .child(if layered {
                let composer = if expanded {
                    composer.focus_trap("composer", &self.composer_triggers.focus_panel).into_any_element()
                } else {
                    composer.into_any_element()
                };
                // Focus mode grows up over the transcript from a box of the resting height, so nothing around it moves.
                div()
                    .relative()
                    .w_full()
                    .h(self.composer_triggers.layout_height())
                    .child(
                        div().absolute().left_0().right_0().bottom_0()
                            .child(gpui::deferred(composer).with_priority(focus::PANEL_LAYER)),
                    )
                    .into_any_element()
            } else {
                composer.into_any_element()
            })
            .children(self.render_transcript_overlays(window, cx))
    }
}
