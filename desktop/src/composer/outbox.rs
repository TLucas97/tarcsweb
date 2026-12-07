use crate::i18n::{tr, trf};
use super::DraftPersistence;
use crate::{
    conversation::Row,
    protocol::{ClientMessage, ServerEvent, ServerMessage},
    shell::Desktop,
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Render, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 50;
const FILE_BUDGET: usize = 5 * 1024 * 1024;
const WIRE_LIMIT: usize = 40 << 20;

struct WireBudget(usize);

impl io::Write for WireBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other(crate::i18n::tr("Message and attachments are too large")))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Saved {
    message: ClientMessage,
    server: Option<String>,
    at: u128,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
}

impl Saved {
    fn ids(&self) -> (&str, &str) {
        match &self.message {
            ClientMessage::Send {
                id: Some(id),
                session_id,
                ..
            } => (id, session_id),
            _ => unreachable!("outbox stores identified sends"),
        }
    }
}

enum Status {
    Pending,
    Sent(Instant),
    Failed(&'static str),
}

pub(crate) struct Outgoing {
    saved: Saved,
    status: Status,
    pub(crate) message: Row,
    changed: Instant,
}

impl Outgoing {
    fn new(saved: Saved, status: Status) -> Self {
        Self {
            message: Row::outgoing(&saved.message),
            saved,
            status,
            changed: Instant::now(),
        }
    }

    pub(crate) fn failed(&self) -> bool {
        matches!(self.status, Status::Failed(_))
    }

    pub(crate) fn in_flight(&self) -> bool {
        matches!(self.status, Status::Sent(_))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct StatusDot {
    since: Instant,
    color: gpui::Hsla,
    breathe: bool,
}

#[derive(gpui::IntoElement)]
struct OutgoingDot {
    id: SharedString,
    style: StatusDot,
}

impl RenderOnce for OutgoingDot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let dot = window.use_keyed_state((ElementId::from("outgoing-dot"), self.id), cx, |_, _| {
            self.style
        });
        dot.update(cx, |dot, cx| {
            if *dot != self.style {
                *dot = self.style;
                cx.notify();
            }
        });
        dot
    }
}

impl Render for StatusDot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        let style = *self;
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let animate = style.breathe
                    && !cx.reduce_motion()
                    && bounds.intersects(&window.content_mask().bounds);
                let scale = if animate {
                    let phase = (style.since.elapsed().as_secs_f32() / 1.6) % 2.;
                    let progress = 1. - (1. - phase).abs();
                    window.request_animation_frame();
                    0.85 + 0.30 * crate::theme::bezier([0.42, 0., 0.58, 1.], progress)
                } else {
                    1.
                };
                window.paint_quad(
                    gpui::fill(
                        gpui::Bounds::new(
                            bounds.center() - gpui::point(px(3. * scale), px(3. * scale)),
                            gpui::size(px(6. * scale), px(6. * scale)),
                        ),
                        style.color,
                    )
                    .corner_radii(px(9.)),
                );
            },
        )
        .size(px(6.))
        .flex_none()
    }
}

#[derive(Default)]
pub(super) struct Outbox {
    loaded: bool,
    server: Option<String>,
    retry: Option<Task<()>>,
    rows: Vec<Outgoing>,
}

impl Outbox {
    fn directory() -> Option<PathBuf> {
        Some(DraftPersistence::directory()?.with_file_name("desktop-outbox"))
    }

    fn path(id: &str) -> Option<PathBuf> {
        if id.len() != 36 || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return None;
        }
        Some(Self::directory()?.join(format!("{id}.json")))
    }

    pub(super) fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(entries) = Self::directory().and_then(|path| fs::read_dir(path).ok()) else {
            return;
        };
        self.rows = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let saved: Saved =
                    serde_json::from_reader(io::BufReader::new(fs::File::open(entry.path()).ok()?))
                        .ok()?;
                if !matches!(&saved.message, ClientMessage::Send { id: Some(_), .. })
                    || Self::path(saved.ids().0).as_deref() != Some(&entry.path())
                {
                    return None;
                }
                Some(Outgoing::new(
                    saved,
                    Status::Failed("Not sent before the app closed"),
                ))
            })
            .collect();
        self.rows.sort_by_key(|row| row.saved.at);
        if self.rows.len() > LIMIT {
            self.rows.drain(..self.rows.len() - LIMIT);
        }
    }

    fn persist(saved: &Saved) -> io::Result<()> {
        serde_json::to_writer(WireBudget(WIRE_LIMIT), &saved.message)?;
        let path = Self::path(saved.ids().0)
            .ok_or_else(|| io::Error::other(crate::i18n::tr("Outbox directory unavailable")))?;
        fs::create_dir_all(path.parent().expect("outbox directory"))?;
        let mut saved = saved.clone();
        if let ClientMessage::Send {
            files: Some(files),
            thumbs,
            links,
            ..
        } = &mut saved.message
        {
            let mut used = 0;
            let mut previews = Vec::new();
            let mut index = 0;
            files.retain(|file| {
                let size = file.data.len() * 3 / 4;
                let keep = used + size <= FILE_BUDGET;
                if keep {
                    used += size;
                    previews.push(
                        thumbs
                            .as_ref()
                            .and_then(|thumbs| thumbs.get(index))
                            .cloned()
                            .flatten(),
                    );
                } else {
                    saved.missing.push(file.name.clone());
                }
                index += 1;
                keep
            });
            if !saved.missing.is_empty() {
                *thumbs = Some(previews);
                *links = None;
            }
        }
        DraftPersistence::replace(&path, &saved)
    }

    fn remove(&mut self, id: &str) {
        if let Some(index) = self.rows.iter().position(|row| row.saved.ids().0 == id) {
            self.rows.remove(index);
            if let Some(path) = Self::path(id) {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub(super) fn disconnected(&mut self) {
        self.server = None;
        self.retry = None;
        for row in &mut self.rows {
            if matches!(row.status, Status::Sent(_)) && row.saved.server.as_deref() != Some(CAPTURE_SERVER) {
                row.status = Status::Pending;
                row.changed = Instant::now();
            }
        }
    }
}

const CAPTURE_SERVER: &str = "capture-fixture";

impl Desktop {
    /// Offline captures only: `TARCSWEB_GPUI_CAPTURE_SENDING=<seconds>` shows an outgoing bubble in flight for
    /// that long (0.5 → no note, 2 → "Sending…", 5 → "Still waiting…"); `pending` shows it waiting. Never saved or sent.
    pub(crate) fn capture_sending(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Ok(value) = std::env::var("TARCSWEB_GPUI_CAPTURE_SENDING") else { return };
        let Some(session) = self.store.current.clone().filter(|_| !self.store.connected()) else { return };
        let Ok(message) = serde_json::from_value::<ClientMessage>(serde_json::json!({
            "type": "send", "sessionId": session, "id": "00000000-0000-4000-8000-000000000001",
            "text": "Can you check why the deploy is slow today?",
        })) else {
            return;
        };
        let saved = Saved { message, server: Some(CAPTURE_SERVER.into()), at: 0, missing: Vec::new() };
        let status = match value.parse::<f32>() {
            Ok(seconds) => Status::Sent(
                Instant::now().checked_sub(Duration::from_secs_f32(seconds.max(0.))).unwrap_or_else(Instant::now),
            ),
            Err(_) => Status::Pending,
        };
        let sent = match status { Status::Sent(at) => Some(at), _ => None };
        let row = Outgoing::new(saved, status);
        let id = row.message.id.clone();
        self.composer_ui.outbox.rows.push(row);
        if let Some(at) = sent {
            self.schedule_outbox_notices(id.clone(), at, window, cx);
        }
        self.start_outgoing_pin(id.to_string(), window, cx);
        cx.notify();
    }

    pub(super) fn submit_composer_outbox(
        &mut self,
        message: ClientMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let outbox = &mut self.composer_ui.outbox;
        if outbox.rows.len() >= LIMIT {
            self.store.notice =
                Some("The outbox is full. Retry or discard an outgoing message.".into());
            return false;
        }
        let saved = Saved {
            message,
            server: self.store.server_id.clone(),
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            missing: Vec::new(),
        };
        if let Err(error) = Outbox::persist(&saved) {
            self.store.notice =
                Some(trf("Could not save the outgoing message: {error}", &[("error", &error)]).into());
            return false;
        }
        let (id, session) = saved.ids();
        let selected = self.store.current.as_deref() == Some(session);
        let id = id.to_owned();
        outbox.rows.push(Outgoing::new(saved, Status::Pending));
        if selected {
            self.clear_conversation_send_notices();
            self.start_outgoing_pin(id, window, cx);
        }
        self.flush_composer_outbox(window, cx);
        cx.notify();
        true
    }

    fn schedule_outbox_notices(
        &self,
        id: gpui::SharedString,
        at: Instant,
        window: &Window,
        cx: &Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak, cx| {
            for seconds in [1, 4] {
                cx.background_executor()
                    .timer(
                        (at + Duration::from_secs(seconds))
                            .saturating_duration_since(Instant::now()),
                    )
                    .await;
                let sending = weak
                    .update_in(cx, |app, window, cx| {
                        let sending = app
                            .composer_ui
                            .outbox
                            .rows
                            .iter()
                            .find(|row| row.message.id == id)
                            .filter(|row| matches!(row.status, Status::Sent(sent) if sent == at));
                        let active = sending.is_some();
                        if sending.is_some_and(|row| app.is_selected(row.saved.ids().1)) {
                            app.schedule_send_pin(window, cx);
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !sending {
                    break;
                }
            }
        })
        .detach();
    }

    fn flush_composer_outbox(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(server) = self.composer_ui.outbox.server.clone() else {
            return;
        };
        if !self.store.connected() || self.stress.is_some() {
            return;
        }
        for index in 0..self.composer_ui.outbox.rows.len() {
            let row = &self.composer_ui.outbox.rows[index];
            if !matches!(row.status, Status::Pending) {
                continue;
            }
            if row.saved.server.as_deref().is_some_and(|id| id != server) {
                self.composer_ui.outbox.rows[index].status =
                    Status::Failed("Not sent · the server restarted");
                self.composer_ui.outbox.rows[index].changed = Instant::now();
            } else {
                let notice = self.store.notice.clone();
                if self.request(row.saved.message.clone()) {
                    let row = &mut self.composer_ui.outbox.rows[index];
                    let at = Instant::now();
                    row.saved.server = Some(server.clone());
                    row.status = Status::Sent(at);
                    let id = row.message.id.clone();
                    self.schedule_outbox_notices(id, at, window, cx);
                } else {
                    self.store.notice = notice;
                    self.retry_composer_outbox(window, cx);
                    break;
                }
            }
        }
    }

    fn retry_composer_outbox(&mut self, window: &Window, cx: &Context<Self>) {
        let outbox = &mut self.composer_ui.outbox;
        if outbox.retry.is_none() {
            outbox.retry = Some(cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                let _ = weak.update_in(cx, |app, window, cx| {
                    app.composer_ui.outbox.retry = None;
                    app.flush_composer_outbox(window, cx);
                    cx.notify();
                });
            }));
        }
    }

    pub(super) fn observe_composer_outbox(
        &mut self,
        message: &ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let ServerMessage::Hello { server_id, .. } = message {
            self.composer_ui.outbox.server = Some(server_id.clone());
        }
        if let ServerMessage::Notice {
            unsent: Some(id),
            restore: Some(_),
            message,
            ..
        } = message
        {
            if !self
                .composer_ui
                .outbox
                .rows
                .iter()
                .any(|row| row.saved.ids().0 == id)
            {
                return true;
            }
            if self.edit_outbox_message(id, window, cx) {
                let notice =
                    gpui::SharedString::from(trf("{message} It is back in the message box.", &[("message", &message)]));
                self.show_restored_prompt_notice(notice);
                return true;
            }
        }
        if self.composer_ui.outbox.rows.is_empty() {
            return false;
        }
        let background_peek = matches!(message, ServerMessage::PeekEvents { session_id, .. } if !self.is_selected(session_id));
        let mut acknowledge = |event: &crate::protocol::SeqEvent| {
            if let ServerEvent::User { id, .. } = &event.body
                && self
                    .composer_ui
                    .outbox
                    .rows
                    .iter()
                    .any(|row| row.saved.ids() == (id.as_str(), event.session_id.as_str()))
            {
                if self.is_selected(&event.session_id) {
                    self.hold_outgoing_anchor(id);
                }
                self.composer_ui.outbox.remove(id);
            }
        };
        match message {
            ServerMessage::Event(event) => acknowledge(event),
            ServerMessage::Events { events, .. } => {
                events.iter().for_each(acknowledge);
            }
            ServerMessage::PeekEvents { events, .. } if background_peek => {
                events.iter().for_each(acknowledge);
            }
            ServerMessage::Hello { .. } => {
                self.flush_composer_outbox(window, cx);
            }
            ServerMessage::Notice {
                unsent: Some(id),
                restore,
                ..
            } => {
                if let Some(row) = self
                    .composer_ui
                    .outbox
                    .rows
                    .iter_mut()
                    .find(|row| row.saved.ids().0 == id)
                {
                    row.status = Status::Failed("This session was closed elsewhere");
                    row.changed = Instant::now();
                    return restore.is_none();
                }
            }
            _ => {}
        }
        false
    }

    fn edit_outbox_message(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Outgoing { saved, .. }) = self
            .composer_ui
            .outbox
            .rows
            .iter()
            .find(|r| r.saved.ids().0 == id)
        else {
            return false;
        };
        let ClientMessage::Send {
            text,
            files,
            pastes,
            links,
            ..
        } = &saved.message
        else {
            return false;
        };
        let (text, files, pastes, links) =
            (text.clone(), files.clone(), pastes.clone(), links.clone());
        if self.restore_composer_payload(
            &text,
            files.as_deref().unwrap_or_default(),
            pastes.as_deref().unwrap_or_default(),
            links.as_deref().unwrap_or_default(),
            window,
            cx,
        ) {
            self.composer_ui.outbox.remove(id);
            true
        } else {
            false
        }
    }

    pub(super) fn restore_composer_payload(
        &mut self,
        text: &str,
        files: &[crate::protocol::Upload],
        pastes: &[String],
        links: &[crate::protocol::TextLink],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let position = self.composer.read(cx).text().len();
        let lead = if position > 0 && !text.is_empty() {
            "\n\n"
        } else {
            ""
        };
        if !self.composer_ui.draft.tray.restore_payload(
            files,
            pastes,
            links,
            text,
            position + lead.len(),
        ) {
            self.store.notice = Some(tr("No room in the message box for these attachments").into());
            return false;
        }
        let content = format!("{}{lead}{text}", self.composer.read(cx).value());
        let focus = !crate::blocks::replay_open(cx) && !crate::theme::focus_overlay::focus_open(cx);
        self.composer.update(cx, |editor, cx| {
            let end = content.len();
            editor.set_value(content, window, cx);
            editor.set_selected_range(end..end, cx);
            if focus {
                editor.focus(window, cx);
            }
        });
        self.sync_composer_edit_text(cx);
        self.restore_attachment_previews(window, cx);
        self.flush_composer_draft(cx);
        true
    }

    pub(crate) fn outgoing_rows(&self) -> impl Iterator<Item = &Outgoing> {
        let held = self.handoff_label().is_some();
        self.composer_ui
            .outbox
            .rows
            .iter()
            .filter(move |row| !held && self.is_selected(row.saved.ids().1))
    }

    pub(crate) fn outgoing_status(
        &self,
        row: &Outgoing,
        entity: &Entity<Self>,
    ) -> Option<AnyElement> {
        let (note, since, discard) = match row.status {
            Status::Pending => ("Waiting for connection", row.changed, true),
            Status::Sent(at) if at.elapsed() >= Duration::from_secs(4) => (
                "Still waiting for the server…",
                at + Duration::from_secs(4),
                true,
            ),
            Status::Sent(at) if at.elapsed() >= Duration::from_secs(1) => {
                ("Sending…", at + Duration::from_secs(1), false)
            }
            Status::Sent(_) => return None,
            Status::Failed(note) => (note, row.changed, true),
        };
        let p = self.palette;
        let failed = row.failed();
        let retry = matches!(row.status, Status::Failed(note) if note != "This session was closed elsewhere")
            && row.saved.missing.is_empty();
        let id = row.message.id.clone();
        let desktop = entity.downgrade();
        let action =
            |name, label, apply: fn(&mut Desktop, &str, &mut Window, &mut Context<Self>)| {
                let id = id.clone();
                let desktop = desktop.clone();
                div()
                    .id(name)
                    .role(Role::Button)
                    .tab_stop(true)
                    .cursor_pointer()
                    .px(px(7.))
                    .py(px(1.))
                    .rounded(px(6.))
                    .text_color(p.muted)
                    .hover(|style| style.bg(p.soft).text_color(p.ink))
                    .child(label)
                    .on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            apply(app, &id, window, cx);
                            app.schedule_send_pin(window, cx);
                            cx.notify();
                        });
                    })
            };
        let dot = OutgoingDot {
            id: row.message.id.clone(),
            style: StatusDot {
                since,
                color: if failed {
                    p.red
                } else {
                    p.appearance.color("--decor").unwrap_or(p.faint)
                },
                breathe: !failed && self.window_visible && !self.lite_mode(),
            },
        };
        let note: gpui::SharedString = if row.saved.missing.is_empty() {
            tr(note).into()
        } else {
            trf("{note} · re-add {files}", &[("note", &tr(note)), ("files", &row.saved.missing.join(", "))]).into()
        };
        let status = div()
            .id("outgoing-status")
            .role(Role::Status)
            .a11y_synthetic_children(|tree| {
                tree.parent_node().set_live(gpui::accesskit::Live::Polite)
            })
            .w_full()
            .max_w(px(800.))
            .flex()
            .items_center()
            .justify_end()
            .flex_wrap()
            .gap(px(7.))
            .pb(px(1.))
            .pl(px(2.))
            .text_size(self.text_scale.reading_size(crate::theme::TypeRole::Meta))
            .text_color(if failed { p.red } else { p.faint })
            .child(dot)
            .child(note)
            .children(discard.then(|| {
                div()
                    .flex()
                    .gap(px(2.))
                    .ml(px(6.))
                    .children(retry.then(|| {
                        action("retry-outbox", tr("Send again"), |app, id, window, cx| {
                            let Some(row) = app
                                .composer_ui
                                .outbox
                                .rows
                                .iter_mut()
                                .find(|row| row.message.id.as_ref() == id)
                            else {
                                return;
                            };
                            row.saved.server = None;
                            row.status = Status::Pending;
                            row.changed = Instant::now();
                            app.flush_composer_outbox(window, cx);
                        })
                    }))
                    .children(failed.then(|| {
                        action("edit-outbox", tr("Edit"), |app, id, window, cx| {
                            app.edit_outbox_message(id, window, cx);
                        })
                    }))
                    .child(action("discard-outbox", tr("Discard"), |app, id, _, _| {
                        app.composer_ui.outbox.remove(id);
                    }))
            }));
        Some(
            status
                .with_animation(
                    "outgoing-status-in",
                    Animation::new(Duration::from_millis(160))
                        .with_easing(|time| crate::theme::bezier(crate::theme::OUT, time)),
                    |el, progress| el.opacity(progress),
                )
                .into_any_element(),
        )
    }
}
