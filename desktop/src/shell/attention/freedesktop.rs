use super::Activation;
use futures_lite::{StreamExt, future::race};
use std::{collections::HashMap, sync::OnceLock};
use zbus::{Connection, MatchRule, Message, MessageStream, Variant, message};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

pub(super) async fn probe() -> zbus::Result<()> {
    Connection::session()
        .await?
        .call_method(Some(SERVICE), PATH, Some(SERVICE), "GetCapabilities", &())
        .await?;
    Ok(())
}

pub(super) async fn show(
    title: &str,
    body: &str,
    action: &str,
    cancelled: async_channel::Receiver<()>,
) -> zbus::Result<Option<Activation>> {
    if cancelled.is_closed() {
        return Ok(None);
    }
    static BUS: std::sync::Mutex<Option<Connection>> = std::sync::Mutex::new(None);
    let cached = BUS.lock().unwrap().clone().filter(|bus| !bus.is_closed());
    let connection = if let Some(bus) = cached {
        bus
    } else {
        let bus = Connection::session().await?;
        let mut slot = BUS.lock().unwrap();
        if slot.as_ref().is_none_or(Connection::is_closed) {
            *slot = Some(bus);
        }
        slot.as_ref().unwrap().clone()
    };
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
    static ICON: OnceLock<Option<image::RgbaImage>> = OnceLock::new();
    let mut hints = HashMap::from([("desktop-entry", Variant::from(crate::APP_ID))]);
    if let Some(icon) = ICON.get_or_init(|| {
        image::load_from_memory(super::ICON)
            .ok()
            .map(|i| i.into_rgba8())
    }) {
        let (width, height) = (icon.width() as i32, icon.height() as i32);
        hints.insert(
            "image-data",
            Variant::new((
                width,
                height,
                width * 4,
                true,
                8_i32,
                4_i32,
                icon.as_raw().as_slice(),
            )),
        );
    }
    let body = body
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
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
                &body,
                ["default", action].as_slice(),
                hints,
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
