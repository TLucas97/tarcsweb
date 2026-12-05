use super::*;
use crate::{
    protocol::{ClientMessage, ServerMessage},
    state::ConnectionState,
};
use gpui::{AsyncWindowContext, Window};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig};

pub(crate) fn local_request(
    window: &mut Window,
    cx: &mut App,
    context: &BlockContext<'_>,
    message: ClientMessage,
    callback: impl FnOnce(Result<ServerMessage, String>, &mut Window, &mut App) + 'static,
) {
    let session = context.session_id.to_owned();
    let desktop = context.desktop.clone();
    let endpoint = desktop.upgrade().and_then(|entity| {
        let app = entity.read(cx);
        if !app.is_selected(&session) {
            return None;
        }
        match app.store.connection {
            ConnectionState::Connected { port, web_port, .. } => Some((port, web_port)),
            _ => None,
        }
    });
    let Some((port, web_port)) = endpoint else {
        callback(Err("Not connected.".into()), window, cx);
        return;
    };
    let executor = cx.background_executor().clone();
    window
        .spawn(cx, async move |cx: &mut AsyncWindowContext| {
            let response =
                executor
                    .spawn(async move {
                        fetch(port, web_port, message).map_err(|error| error.to_string())
                    })
                    .await;
            let _ = cx.update(|window, cx| {
                if desktop
                    .upgrade()
                    .is_some_and(|entity| entity.read(cx).is_selected(&session))
                {
                    callback(response, window, cx);
                }
            });
        })
        .detach();
}

fn fetch(
    port: u16,
    web_port: u16,
    message: ClientMessage,
) -> Result<ServerMessage, Box<dyn std::error::Error>> {
    let timeout = Duration::from_secs(3);
    let tcp = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout)?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    let mut request = format!("ws://127.0.0.1:{port}/ws?embed=bubble").into_client_request()?;
    request
        .headers_mut()
        .insert("Origin", format!("http://127.0.0.1:{web_port}").parse()?);
    let config = WebSocketConfig::default()
        .max_frame_size(Some(40 << 20))
        .max_message_size(Some(40 << 20));
    let (mut socket, _) = tungstenite::client::client_with_config(request, tcp, Some(config))?;
    socket.send(Message::Text(serde_json::to_string(&message)?.into()))?;
    let until = Instant::now() + timeout;
    while Instant::now() < until {
        let Message::Text(frame) = socket.read()? else {
            continue;
        };
        let matches = match (&message, serde_json::from_str::<Value>(&frame)?) {
            (ClientMessage::ReplayLoad { session_id, id }, response) => {
                response["type"] == "replay"
                    && response["sessionId"] == *session_id
                    && response["id"] == *id
            }
            (ClientMessage::TreeRead { session_id, path, view_root }, response) => {
                response["type"] == "tree-file"
                    && response["sessionId"] == *session_id
                    && response["path"] == *path
                    && response["viewRoot"].as_str() == view_root.as_deref()
            }
            (ClientMessage::ToolOutputLoad { session_id, id }, response) => {
                response["type"] == "tool-output"
                    && response["sessionId"] == *session_id
                    && response["id"] == *id
            }
            _ => false,
        };
        if matches {
            return Ok(serde_json::from_str(&frame)?);
        }
    }
    Err("The local server did not answer.".into())
}
