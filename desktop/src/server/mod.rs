mod lifecycle;
mod socket;

use crate::protocol::{ClientMessage, ServerMessage};
use async_channel::{Receiver, Sender};
use socket::{QueueWake, Socket};
use std::{
    future::Future,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    pin::pin,
    sync::{Arc, PoisonError},
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, http::Uri, protocol::WebSocketConfig,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const PING_EVERY: Duration = Duration::from_secs(15);
const PONG_LIMIT: Duration = Duration::from_secs(10);
const PONG_TIMEOUT: &str = "The server did not answer the heartbeat";

pub use lifecycle::ServerRuntime;

#[derive(Clone, Copy)]
pub struct Endpoint {
    pub port: u16,
    pub web_port: u16,
    pub owned: bool,
}

pub enum Incoming {
    Connected(Endpoint),
    Message(Box<ServerMessage>),
    Closed,
}

pub fn start(runtime: Arc<ServerRuntime>) -> (Sender<ClientMessage>, Receiver<Incoming>) {
    let (send, outgoing) = async_channel::bounded(32);
    let (incoming, receive) = async_channel::bounded(128);
    std::thread::Builder::new()
        .name("ws-io".into())
        .spawn(move || {
            let result = run(&runtime, &outgoing, &incoming);
            outgoing.close();
            if let Err(error) = result {
                eprintln!("Connection ended: {error}");
            }
            let _ = incoming.send_blocking(Incoming::Closed);
        })
        .expect("failed to spawn the server connection thread");
    (send, receive)
}

fn run(
    runtime: &ServerRuntime,
    outgoing: &Receiver<ClientMessage>,
    incoming: &Sender<Incoming>,
) -> Result<(), ServerError> {
    let (endpoint, mut socket) = runtime.connect(outgoing)?;
    let result = run_socket(runtime, &mut socket, outgoing, incoming, endpoint);
    outgoing.close();
    result
}

fn run_socket(
    runtime: &ServerRuntime,
    socket: &mut WebSocket<Socket>,
    outgoing: &Receiver<ClientMessage>,
    incoming: &Sender<Incoming>,
    endpoint: Endpoint,
) -> Result<(), ServerError> {
    socket.get_ref().tcp.set_nonblocking(true)?;
    let wake = QueueWake::new()?;
    let waker = Waker::from(wake.clone());
    let mut cx = Context::from_waker(&waker);
    let mut closed = pin!(incoming.closed());
    incoming.send_blocking(Incoming::Connected(endpoint))?;
    let mut last_ping = Instant::now();
    let mut first_request = None;
    let mut flush_pong = false;
    socket.get_mut().read_until = Some(last_ping + PING_EVERY);
    loop {
        while let Some(request) = first_request.take().or_else(|| outgoing.try_recv().ok()) {
            socket.send(Message::Text(serde_json::to_string(&request)?.into()))?;
        }
        if outgoing.is_closed() || incoming.is_closed() {
            return Ok(());
        }
        let pong_due = socket.get_ref().pong_due;
        if pong_due.is_some_and(|due| Instant::now() >= due) {
            return Err(PONG_TIMEOUT.into());
        }
        if pong_due.is_none() && last_ping.elapsed() >= PING_EVERY {
            socket.send(Message::Text(r#"{"type":"ping"}"#.into()))?;
            last_ping = Instant::now();
            socket.get_mut().pong_due = Some(last_ping + PONG_LIMIT);
        }
        if flush_pong {
            socket.flush()?;
            flush_pong = false;
        }
        let deadline = socket.get_ref().pong_due.unwrap_or(last_ping + PING_EVERY);
        socket.get_mut().read_until = Some(deadline);
        socket.get_mut().read_once = false;
        let message = {
            // Keep UI requests out between checking the queue and accepting a peer Close.
            let _admission = runtime
                .admission
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !outgoing.is_empty() {
                continue;
            }
            match socket.read() {
                Ok(Message::Close(_)) => {
                    outgoing.close();
                    return Ok(());
                }
                Ok(message) => Some(message),
                Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => None,
                Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::Interrupted => {
                    continue;
                }
                Err(error) => {
                    outgoing.close();
                    return Err(error.into());
                }
            }
        };
        if let Some(message) = message {
            match message {
                Message::Text(text) => {
                    if socket
                        .get_ref()
                        .pong_due
                        .is_some_and(|due| Instant::now() >= due)
                    {
                        return Err(PONG_TIMEOUT.into());
                    }
                    socket.get_mut().pong_due = None;
                    match serde_json::from_str::<ServerMessage>(&text) {
                        Ok(ServerMessage::Pong) => {}
                        Ok(message) => {
                            incoming.send_blocking(Incoming::Message(Box::new(message)))?
                        }
                        Err(_) => eprintln!("Skipped invalid server JSON"),
                    }
                }
                Message::Ping(_) => flush_pong = true,
                _ => {}
            }
            continue;
        }
        if socket.get_ref().read_once {
            continue;
        }

        // Arm both channels before sleeping so a request or receiver drop also wakes poll.
        while wake.0.recv(&mut [0]).is_ok() {}
        let mut recv = pin!(outgoing.recv());
        if let Poll::Ready(request) = recv.as_mut().poll(&mut cx) {
            first_request = request.ok();
        } else if closed.as_mut().poll(&mut cx).is_pending() {
            socket::wait(&socket.get_ref().tcp, Some(&wake.0), false, deadline)?;
        }
    }
}

type ServerError = Box<dyn std::error::Error>;

fn explicit_port(url: &str) -> Result<u16, ServerError> {
    let uri: Uri = url.parse()?;
    let port = uri.port_u16().ok_or("The WebSocket URL needs a port")?;
    if uri.scheme_str() != Some("ws")
        || !matches!(uri.host(), Some("127.0.0.1" | "localhost"))
        || uri.path_and_query().map(|value| value.as_str()) != Some("/ws")
    {
        return Err("Expected ws://127.0.0.1:PORT/ws or ws://localhost:PORT/ws".into());
    }
    Ok(port)
}

fn http_socket(port: u16, method: &str, path: &str) -> Result<TcpStream, ServerError> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut socket = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
    socket.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    socket.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    write!(
        socket,
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    Ok(socket)
}

pub(crate) fn read_voice_clip(port: u16, path: &str) -> Option<Vec<u8>> {
    let id = path.strip_prefix("/files/voice/")?.strip_suffix(".wav")?;
    if id.len() != 36 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    read_http_file(port, path, 2_000_000)
}

pub(crate) fn read_browser_capture(port: u16, path: &str) -> Option<Vec<u8>> {
    if !path.starts_with("/files/local/")
        || !path.ends_with(".png")
        || path
            .bytes()
            .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    {
        return None;
    }
    read_http_file(port, path, 24_000_000)
}

fn read_http_file(port: u16, path: &str, limit: u64) -> Option<Vec<u8>> {
    let mut response = Vec::new();
    http_socket(port, "GET", path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut response)
        .ok()?;
    if response.len() as u64 > limit {
        return None;
    }
    let end = response.windows(4).position(|part| part == b"\r\n\r\n")?;
    let headers = std::str::from_utf8(&response[..end]).ok()?;
    (headers.split_whitespace().nth(1) == Some("200")).then(|| response.split_off(end + 4))
}

fn identifies(port: u16) -> Result<(), ServerError> {
    let mut response = String::new();
    http_socket(port, "GET", "/api/identity")?
        .take(4096)
        .read_to_string(&mut response)?;
    let (headers, body) = response
        .split_once("\r\n\r\n")
        .ok_or("Invalid identity response")?;
    if !headers
        .split_whitespace()
        .nth(1)
        .is_some_and(|status| status == "200")
        || serde_json::from_str::<serde_json::Value>(body)?["app"] != "tarcsweb"
    {
        return Err("The listener is not tarcsweb".into());
    }
    Ok(())
}

fn serves_web(port: u16) -> bool {
    (|| -> Result<bool, ServerError> {
        let response = BufReader::new(http_socket(port, "HEAD", "/")?.take(8192));
        let mut lines = response.lines();
        let status = lines.next().transpose()?.unwrap_or_default();
        Ok(status.split_whitespace().nth(1) == Some("200")
            && lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .any(|line| {
                    line.to_ascii_lowercase()
                        .starts_with("content-type: text/html")
                }))
    })()
    .unwrap_or(false)
}

fn websocket(port: u16, origin_port: u16) -> Result<WebSocket<Socket>, ServerError> {
    open_websocket(port, origin_port, "/ws")
}

// tarcsweb can send a single frame larger than tungstenite's 16 MiB default.
fn socket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_frame_size(Some(40 << 20))
        .max_message_size(Some(40 << 20))
}

fn open_websocket(
    port: u16,
    origin_port: u16,
    path: &str,
) -> Result<WebSocket<Socket>, ServerError> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let tcp = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
    tcp.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    tcp.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    tcp.set_nodelay(true)?;
    let mut request = format!("ws://127.0.0.1:{port}{path}").into_client_request()?;
    request
        .headers_mut()
        .insert("Origin", format!("http://127.0.0.1:{origin_port}").parse()?);
    if cfg!(target_os = "linux") {
        request
            .headers_mut()
            .insert("x-tarcsweb-client", "gpui".parse()?);
    }
    let tcp = Socket {
        tcp,
        read_until: None,
        read_once: false,
        pong_due: None,
    };
    let (socket, _) = tungstenite::client::client_with_config(request, tcp, Some(socket_config()))?;
    Ok(socket)
}
