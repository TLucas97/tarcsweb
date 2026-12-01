use super::DraftPersistence;
use crate::{
    protocol::{ClientMessage, ServerEvent, ServerMessage},
    shell::Desktop,
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 50;

#[derive(Clone, Deserialize, Serialize)]
struct Saved {
    message: ClientMessage,
    server: Option<String>,
    at: u128,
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

struct Outgoing {
    saved: Saved,
    status: Status,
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
                Some(Outgoing {
                    saved,
                    status: Status::Failed("Not sent before the app closed"),
                })
            })
            .collect();
        self.rows.sort_by_key(|row| row.saved.at);
    }

    fn persist(saved: &Saved) -> io::Result<()> {
        let path = Self::path(saved.ids().0)
            .ok_or_else(|| io::Error::other("Outbox directory unavailable"))?;
        fs::create_dir_all(path.parent().expect("outbox directory"))?;
        DraftPersistence::replace(&path, saved)?;
        if fs::metadata(&path)?.len() >= 40 << 20 {
            let _ = fs::remove_file(path);
            return Err(io::Error::other("Message and attachments are too large"));
        }
        Ok(())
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
            if matches!(row.status, Status::Sent(_)) {
                row.status = Status::Pending;
            }
        }
    }
}

impl Desktop {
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
        };
        if let Err(error) = Outbox::persist(&saved) {
            self.store.notice =
                Some(format!("Could not save the outgoing message: {error}").into());
            return false;
        }
        outbox.rows.push(Outgoing {
            saved,
            status: Status::Pending,
        });
        self.flush_composer_outbox(window, cx);
        self.schedule_outbox_notices(window, cx);
        true
    }

    fn schedule_outbox_notices(&self, window: &Window, cx: &Context<Self>) {
        cx.spawn_in(window, async move |weak, cx| {
            for delay in [1, 3] {
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
                let _ = weak.update_in(cx, |_, _, cx| cx.notify());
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
            } else {
                let notice = self.store.notice.clone();
                if self.request(row.saved.message.clone()) {
                    self.composer_ui.outbox.rows[index].status = Status::Sent(Instant::now());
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
        if let ServerMessage::Notice { unsent: Some(id), restore: Some(_), message, .. } = message {
            if !self.composer_ui.outbox.rows.iter().any(|row| row.saved.ids().0 == id) {
                return true;
            }
            if self.edit_outbox_message(id, window, cx) {
                let notice = gpui::SharedString::from(format!("{message} It is back in the message box."));
                self.show_restored_prompt_notice(notice);
                return true;
            }
        }
        if self.composer_ui.outbox.rows.is_empty() {
            return false;
        }
        let outbox = &mut self.composer_ui.outbox;
        let mut acknowledge = |event: &crate::protocol::SeqEvent| {
            if let ServerEvent::User { id, .. } = &event.body {
                outbox.remove(id);
            }
        };
        match message {
            ServerMessage::Event(event) => acknowledge(event),
            ServerMessage::Events { events, .. } => events.iter().for_each(acknowledge),
            ServerMessage::Hello { .. } => {
                self.flush_composer_outbox(window, cx);
                self.schedule_outbox_notices(window, cx);
            }
            ServerMessage::Notice { unsent: Some(id), restore, .. } => {
                if let Some(row) = outbox.rows.iter_mut().find(|row| row.saved.ids().0 == id) {
                    row.status = Status::Failed("This session was closed elsewhere");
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
            self.store.notice = Some("No room in the message box for these attachments".into());
            return false;
        }
        let content = format!("{}{lead}{text}", self.composer.read(cx).value());
        let focus = !crate::blocks::replay_open(cx);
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

    pub(super) fn render_composer_outbox(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.handoff_label().is_some() || self.latest_is_far() {
            return None;
        }
        let rows = self
            .composer_ui
            .outbox
            .rows
            .iter()
            .filter(|row| self.is_selected(row.saved.ids().1));
        if rows.clone().next().is_none() {
            return None;
        }
        Some(
            div()
                .id("composer-outbox")
                .aria_label("Outgoing messages")
                .max_h(px(102.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(rows.enumerate().map(|(index, row)| {
                    let ClientMessage::Send { text, .. } = &row.saved.message else {
                        unreachable!()
                    };
                    let note = match row.status {
                        Status::Pending if self.composer_ui.outbox.server.is_some() => {
                            "Waiting to send…"
                        }
                        Status::Pending => "Waiting for connection",
                        Status::Sent(at) if at.elapsed() >= Duration::from_secs(4) => {
                            "Still waiting for the server…"
                        }
                        Status::Sent(at) if at.elapsed() >= Duration::from_secs(1) => "Sending…",
                        Status::Sent(_) => "",
                        Status::Failed(note) => note,
                    };
                    let failed = matches!(row.status, Status::Failed(_));
                    let id = row.saved.ids().0.to_owned();
                    let edit_id = id.clone();
                    let retry_id = id.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .p(px(5.))
                        .bg(self.palette.soft)
                        .rounded(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().truncate().child(if text.is_empty() {
                                    "Attachments".into()
                                } else {
                                    text.chars().take(120).collect::<String>()
                                }))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(if failed {
                                            self.palette.red
                                        } else {
                                            self.palette.muted
                                        })
                                        .child(note),
                                ),
                        )
                        .children(
                            (failed || note == "Still waiting for the server…").then(|| {
                                Button::new(("retry-outbox", index)).cursor_pointer()
                                    .small()
                                    .ghost()
                                    .label("Send again")
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        if let Some(row) = app
                                            .composer_ui
                                            .outbox
                                            .rows
                                            .iter_mut()
                                            .find(|r| r.saved.ids().0 == retry_id)
                                        {
                                            row.saved.server.clone_from(&app.store.server_id);
                                            row.status = Status::Pending;
                                        }
                                        app.flush_composer_outbox(window, cx);
                                        app.schedule_outbox_notices(window, cx);
                                        cx.notify();
                                    }))
                            }),
                        )
                        .children(failed.then(|| {
                            Button::new(("edit-outbox", index)).cursor_pointer()
                                .small()
                                .ghost()
                                .label("Edit")
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.edit_outbox_message(&edit_id, window, cx);
                                    cx.notify();
                                }))
                        }))
                        .children(
                            (failed || note == "Still waiting for the server…").then(|| {
                                Button::new(("discard-outbox", index)).cursor_pointer()
                                    .small()
                                    .ghost()
                                    .label("Discard")
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.composer_ui.outbox.remove(&id);
                                        cx.notify();
                                    }))
                            }),
                        )
                }))
                .into_any_element(),
        )
    }
}
