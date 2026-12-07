use super::Activation;
use futures_lite::{StreamExt, future::race};
use std::collections::HashMap;
use zbus::{Connection, MatchRule, Message, MessageStream, Variant, message};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

pub(super) async fn show(
    title: &str,
    body: &str,
    cancelled: async_channel::Receiver<()>,
) -> zbus::Result<Option<Activation>> {
    if cancelled.is_closed() {
        return Ok(None);
    }
    let connection = Connection::session().await?;
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(SERVICE)
        .interface(SERVICE)
        .path(PATH)
        .build()?;
    // Watch both signals on the sending connection so the token arrives before its action.
    let mut signals = MessageStream::for_match_rule(rule, &connection, None).await?;
    if cancelled.is_closed() {
        return Ok(None);
    }
    let reply = connection
        .call_method(
            Some(SERVICE),
            PATH,
            Some(SERVICE),
            "Notify",
            &(
                "tarcsweb",
                0_u32,
                "tarcsweb",
                title,
                body,
                ["default", crate::i18n::tr("Open session")].as_slice(),
                HashMap::from([("desktop-entry", Variant::from(crate::APP_ID))]),
                6000_i32,
            ),
        )
        .await?;
    let id = reply.body().deserialize::<u32>()?;
    let header = reply.header();
    let Some(sender) = header.sender() else {
        return Ok(None);
    };
    let (activation, closed) = race(
        async {
            let mut token = None;
            while let Ok(Some(signal)) = signals.try_next().await {
                let header = signal.header();
                if header.sender() != Some(sender) {
                    continue;
                }
                match header.member().map(|name| name.as_str()) {
                    Some("ActivationToken") => {
                        if let Ok((notice, value)) = signal.body().deserialize::<(u32, String)>()
                            && notice == id
                            && !value.is_empty()
                        {
                            token = Some(value);
                        }
                    }
                    Some("ActionInvoked") => {
                        if let Ok((notice, action)) = signal.body().deserialize::<(u32, &str)>()
                            && notice == id
                            && action == "default"
                        {
                            return (
                                Some(token.map_or(Activation::Default, Activation::WithToken)),
                                false,
                            );
                        }
                    }
                    Some("NotificationClosed") => {
                        if let Ok((notice, _)) = signal.body().deserialize::<(u32, u32)>()
                            && notice == id
                        {
                            return (None, true);
                        }
                    }
                    _ => {}
                }
            }
            (None, false)
        },
        async {
            let _ = cancelled.recv().await;
            (None, false)
        },
    )
    .await;
    if !closed {
        let close = Message::method_call(PATH, "CloseNotification")
            .destination(sender.clone())
            .interface(SERVICE)
            .with_flags(message::Flags::NO_REPLY_EXPECTED)
            .build(&(id,))?;
        let _ = connection.send(&close).await;
    }
    Ok(activation)
}
