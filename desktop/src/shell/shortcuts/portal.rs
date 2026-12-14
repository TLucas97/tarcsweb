use super::{Desktop, Status};
use crate::i18n::tr;
use ashpd::{
    desktop::{
        CreateSessionOptions, Session,
        global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut},
    },
    zbus::{Connection, zvariant::Value},
};
use futures_lite::{StreamExt, future::race, pin};
use gpui::{AsyncWindowContext, WeakEntity};
use std::collections::HashMap;

enum Event {
    Activate(ashpd::desktop::global_shortcuts::Activated),
    Change(ashpd::desktop::global_shortcuts::ShortcutsChanged),
}

pub(super) async fn run(
    desktop: &WeakEntity<Desktop>,
    cx: &mut AsyncWindowContext,
) -> Result<(), ashpd::Error> {
    let connection = Connection::session().await?;
    // Direct launches need the installed desktop entry's ID before the portal sees this connection.
    let _ = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.host.portal.Registry"),
            "Register",
            &(crate::APP_ID, HashMap::<&str, Value<'_>>::new()),
        )
        .await;
    let portal = GlobalShortcuts::with_connection(connection).await?;
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await?;
    let result = watch(desktop, cx, &portal, &session).await;
    let _ = session.close().await;
    result
}

async fn watch(
    desktop: &WeakEntity<Desktop>,
    cx: &mut AsyncWindowContext,
    portal: &GlobalShortcuts,
    session: &Session<GlobalShortcuts>,
) -> Result<(), ashpd::Error> {
    let path =
        serde_json::to_value(&session).map_err(|_| ashpd::Error::ParseError("shortcut session"))?;
    let path = path
        .as_str()
        .ok_or(ashpd::Error::ParseError("shortcut session path"))?;
    let shortcuts = [NewShortcut::new("dictate", tr("Dictate")).preferred_trigger("SHIFT+LOGO+d")];
    let active = portal.receive_activated().await?;
    let changed = portal.receive_shortcuts_changed().await?;
    let closed = session.receive_closed().await?;
    pin!(active, changed, closed);
    let request = portal
        .bind_shortcuts(session, &shortcuts, None, BindShortcutsOptions::default())
        .await?;
    if !update_status(desktop, cx, request.response()?.shortcuts()) {
        return Ok(());
    }
    while let Some(event) = race(
        async { active.next().await.map(Event::Activate) },
        race(async { changed.next().await.map(Event::Change) }, async {
            closed.next().await;
            None
        }),
    )
    .await
    {
        match event {
            Event::Activate(event)
                if event.session_handle().as_str() == path && event.shortcut_id() == "dictate" =>
            {
                let token = event
                    .options()
                    .get("activation_token")
                    .and_then(|value| value.downcast_ref::<&str>().ok());
                if desktop
                    .update_in(cx, |app, window, cx| {
                        super::super::attention::raise(window, cx, token.map(str::to_owned));
                        app.dictation_shortcut(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
            Event::Change(event) if event.session_handle().as_str() == path => {
                if !update_status(desktop, cx, event.shortcuts()) {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn update_status(
    desktop: &WeakEntity<Desktop>,
    cx: &mut AsyncWindowContext,
    shortcuts: &[Shortcut],
) -> bool {
    let status = if shortcuts
        .iter()
        .any(|shortcut| shortcut.id() == "dictate" && !shortcut.trigger_description().is_empty())
    {
        super::super::platform::record("hotkeys", Ok(()));
        Status::Active
    } else {
        super::super::platform::record("hotkeys", Err("dictate shortcut not bound".into()));
        Status::Denied
    };
    desktop
        .update_in(cx, |app, _, cx| {
            app.shortcut_status = status;
            cx.notify();
        })
        .is_ok()
}
