use crate::i18n::tr;
use super::{Kind, Row, action, is_prompt_id};
use crate::{protocol::Status, shell::Desktop, theme::TypeRole};
use gpui::{Entity, ParentElement as _, SharedString, div};
use gpui::Styled as _;
use gpui_component::{Disableable as _, Sizable as _, button::Button};

impl Desktop {
    fn recovery_available(&self) -> bool {
        self.can_write()
            && !self.recovering_conversation_prompt()
            && self.store.active.transcript.status == Status::Idle
    }

    pub(super) fn stopped_prompt_actions(&self, row: &Row, entity: &Entity<Self>) -> [Button; 2] {
        [
            self.recover_action("resend-stopped", tr("Send again"), row.id.clone(), true, None, entity),
            self.recover_action("edit-stopped", tr("Edit"), row.id.clone(), false, None, entity),
        ].map(|button| button.xsmall()
            .text_color(self.palette.muted))
    }

    pub(super) fn error_recovery(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> Option<Button> {
        let session = self.store.current.as_ref()?;
        if self.store.active.transcript.status != Status::Idle
            || self
                .store
                .notifications
                .get(session)
                .is_some_and(|state| state.cut_turn.is_some())
        {
            return None;
        }
        if [
            "Assistant error:",
            "Codex:",
            "Codex reported",
            "Claude Code exited",
            "Claude Code was force-stopped",
        ]
        .iter()
        .any(|prefix| row.text.starts_with(prefix))
        {
            let desktop = entity.downgrade();
            let session = session.clone();
            let error = row.id.clone();
            return Some(
                action("continue-after-error", "Continue")
                    .label(tr("Continue"))
                    .xsmall()
                    .rounded(gpui::px(6.))
                    .disabled(!self.recovery_available())
                    .on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            if app.is_selected(&session) && app.recovery_available()
                                && app.send_recovered_prompt(
                                    session.clone(),
                                    "Continue".into(),
                                    Vec::new(),
                                    Vec::new(),
                                    Vec::new(),
                                    window,
                                    cx,
                                )
                            {
                                app.mark_error_recovered(&error);
                                cx.notify();
                            }
                        });
                    }),
            );
        }
        let previous = self.store.active.transcript.rows[..index]
            .iter()
            .rev()
            .take(200)
            .find(|previous| matches!(previous.kind, Kind::User | Kind::Assistant | Kind::Tool))?;
        if previous.kind != Kind::User
            || !is_prompt_id(&previous.id)
            || previous
                .user
                .as_ref()
                .is_some_and(|user| user.state.is_some() || user.origin.is_some())
            || self.render_transcript_note(previous).is_some()
        {
            return None;
        }
        Some(self.recover_action(
            "retry-after-error",
            tr("Retry"),
            previous.id.clone(),
            true,
            Some(row.id.clone()),
            entity,
        ))
    }

    fn mark_error_recovered(&mut self, error: &str) {
        let transcript = &mut self.store.active.transcript;
        if let Some(index) = transcript.lookup(Kind::Error, error) {
            transcript.rows[index].open.insert("error-recovery-used".into());
        }
    }

    pub(super) fn quiet_action(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> Option<Button> {
        if row.summary.as_ref() != "quiet"
            || row.open.contains("asked")
            || self.store.active.transcript.rows[index + 1..]
                .iter()
                .take(200)
                .any(|later| matches!(later.kind, Kind::User | Kind::Assistant))
        {
            return None;
        }
        let message = "The background agents have reported. Please give me the result.";
        let id = row.id.clone();
        let session = self.store.current.clone()?;
        let desktop = entity.downgrade();
        Some(
            action("ask-for-result", "Ask for the result")
                .label(tr("Ask for the result"))
                .tooltip(message)
                .disabled(!self.recovery_available())
                .on_click(move |_, window, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        if app.is_selected(&session)
                            && app.recovery_available()
                            && app.send_recovered_prompt(
                                session.clone(),
                                message.into(),
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                window,
                                cx,
                            )
                            && let Some(index) =
                                app.store.active.transcript.lookup(Kind::Notice, &id)
                        {
                            app.store.active.transcript.rows[index]
                                .open
                                .insert("asked".into());
                        }
                    });
                }),
        )
    }

    fn recover_action(
        &self,
        id: &'static str,
        label: &'static str,
        prompt: SharedString,
        resend: bool,
        error: Option<SharedString>,
        entity: &Entity<Self>,
    ) -> Button {
        let desktop = entity.downgrade();
        let session = self.store.current.clone().unwrap_or_default();
        action(id, label)
            .xsmall()
            .rounded(gpui::px(6.))
            .child(div().text_size(self.text_scale.reading_size(TypeRole::Caption)).child(tr(label)))
            .tooltip(if resend {
                tr("Send the message again")
            } else {
                tr("Edit the message in the composer")
            })
            .disabled(!self.recovery_available())
            .on_click(move |_, window, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    if !app.is_selected(&session) || !app.recovery_available() {
                        return;
                    }
                    let transcript = &app.store.active.transcript;
                    let Some(index) = transcript.lookup(Kind::User, &prompt) else {
                        return;
                    };
                    let row = &transcript.rows[index];
                    let Some(user) = row.user.as_deref() else {
                        return;
                    };
                    app.recover_conversation_prompt(
                        row.text.clone(),
                        user.files.clone(),
                        user.pastes.clone(),
                        user.links.clone(),
                        resend,
                        window,
                        cx,
                    );
                    if let Some(error) = &error {
                        app.mark_error_recovered(error);
                        cx.notify();
                    }
                });
            })
    }
}
