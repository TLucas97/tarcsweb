mod panel;

use std::time::{Duration, Instant};

use gpui::{Context, Window};

use crate::{
    i18n::tr,
    protocol::{
        CallLine, CallState, ClientMessage, HelperMedia, HelperMediaPlayback,
        RTCPeerConnectionState, ServerMessage,
    },
    shell::Desktop,
};

const MAX_LINES: usize = 2000;

pub(crate) struct NativeCall {
    pub session_id: String,
    pub call_id: String,
    pub state: CallState,
    pub lines: Vec<CallLine>,
    pub muted: bool,
    pub started: Instant,
    pub error: Option<String>,
    pub level: f32,
    pub file: Option<String>,
}

#[derive(Default)]
pub(crate) struct CallTransport {
    // None until the server's hello says whether the voice helper is there.
    available: Option<bool>,
    offer: f64,
    media: Option<HelperMedia>,
    was_live: bool,
    mute_seq: i64,
    mute_pending: bool,
}

impl Desktop {
    pub(crate) fn native_call_available(&self) -> bool {
        self.call_transport.available == Some(true)
    }

    pub(crate) fn call_capability_known(&self) -> bool {
        self.call_transport.available.is_some()
    }

    // The green dot means on air, as on the web; connecting and reconnecting do not count.
    pub(crate) fn call_live(&self) -> bool {
        self.call.as_ref().is_some_and(|call| call.state == CallState::Live)
    }

    pub(crate) fn start_call(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.call_active {
            self.show_call_full(cx);
            return;
        }
        if !self.native_call_available() {
            // Same route the web's "call in Chrome" uses, so the browser lands on this session.
            if let (true, Some(url), Some(session)) = (self.call_capability_known(), self.web_url(), self.store.current.as_ref()) {
                let session: String = session.bytes().map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                    _ => format!("%{b:02X}"),
                }).collect();
                cx.open_url(&format!("{url}/?resume={session}"));
            }
            return;
        }
        let Some(session_id) = self.store.current.clone() else {
            return;
        };
        let call_id = format!("gpui-{:016x}", rand::random::<u64>());
        let mut call = NativeCall {
            session_id: session_id.clone(),
            call_id: call_id.clone(),
            state: CallState::Connecting,
            lines: Vec::new(),
            muted: false,
            started: Instant::now(),
            error: None,
            level: 0.,
            file: None,
        };
        let available = self.call_transport.available;
        self.call_transport = CallTransport {
            available,
            ..Default::default()
        };
        call.error = if !self.store.connected() {
            Some(tr("Disconnected from the local server.").into())
        } else if !self.request(ClientMessage::CallHelperStart {
            session_id,
            call_id: call_id.clone(),
        }) {
            Some(tr("The call could not be started.").into())
        } else {
            self.request(ClientMessage::CallMeter { call_id, on: true });
            None
        };
        if call.error.is_some() {
            call.state = CallState::Error;
        }
        self.call_active = call.state == CallState::Connecting;
        self.call = Some(call);
        cx.notify();
    }

    pub(crate) fn stop_call(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = self.call.as_ref().filter(|_| self.call_active) {
            let call_id = call.call_id.clone();
            if !self.request(ClientMessage::CallStop { call_id }) {
                self.store.notice = Some(tr("The call could not be stopped. Try again.").into());
            }
            cx.notify();
        }
    }

    pub(crate) fn toggle_call_mute(&mut self, cx: &mut Context<Self>) {
        let Some(call) = self.call.as_ref().filter(|_| self.call_active) else {
            return;
        };
        if self.call_transport.mute_pending || self.call_transport.media.is_none() {
            return;
        }
        let call_id = call.call_id.clone();
        let muted = !call.muted;
        let seq = self.call_transport.mute_seq + 1;
        if !self.request(ClientMessage::CallMute {
            call_id: call_id.clone(),
            muted,
            seq,
        }) {
            self.store.notice = Some(tr("The microphone setting could not be sent. Try again.").into());
            cx.notify();
            return;
        }
        self.call_transport.mute_seq = seq;
        self.call_transport.mute_pending = true;
        let timer = cx.background_executor().timer(Duration::from_secs(5));
        cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |app, cx| {
                if app
                    .call
                    .as_ref()
                    .is_some_and(|call| call.call_id == call_id)
                    && app.call_transport.mute_seq == seq
                    && app.call_transport.mute_pending
                {
                    app.call_transport.mute_pending = false;
                    app.store.notice = Some(tr("The microphone setting was not confirmed.").into());
                    app.stop_call(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn report_call(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = self
            .call
            .as_ref()
            .filter(|call| !self.call_active && !call.lines.is_empty())
        {
            let call_id = call.call_id.clone();
            if !self.request(ClientMessage::CallReport { call_id }) {
                self.store.notice = Some(tr("The report could not be requested. Try again.").into());
            }
            cx.notify();
        }
    }

    pub(crate) fn dismiss_call(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = self.call.as_ref() {
            let call_id = call.call_id.clone();
            if self.store.connected()
                && !self.request(ClientMessage::CallDismiss { call_id })
                && self.call_active
            {
                self.store.notice = Some(tr("The call could not be closed. Try again.").into());
            } else {
                self.call = None;
                self.call_active = false;
                self.call_transport.mute_pending = false;
            }
            cx.notify();
        }
    }

    pub(crate) fn call_disconnected(&mut self, cx: &mut Context<Self>) {
        self.call_transport = CallTransport::default();
        if let Some(call) = self.call.as_mut().filter(|_| self.call_active) {
            call.state = CallState::Error;
            call.error = Some(tr("The connection dropped, so the call ended.").into());
            call.level = 0.;
            cx.notify();
        }
        self.call_active = false;
    }

    pub(crate) fn observe_call(&mut self, message: &ServerMessage, cx: &mut Context<Self>) {
        if let ServerMessage::Hello { native_call, .. } = message {
            self.call_transport.available = Some(native_call.is_some());
            return;
        }
        let Some(call) = self.call.as_mut() else {
            return;
        };
        match message {
            ServerMessage::Call {
                session_id,
                call_id,
                state,
                helper_offer,
                media,
                line,
                error,
                file,
                ..
            } if &call.call_id == call_id && &call.session_id == session_id => {
                let transport = &mut self.call_transport;
                if let Some(offer) = helper_offer {
                    transport.offer = transport.offer.max(*offer);
                }
                if let Some(media) = media {
                    if media.seq == transport.mute_seq {
                        call.muted = media.muted;
                        transport.mute_pending = false;
                    }
                    transport.media = Some(media.clone());
                }
                let playable = transport.media.as_ref().is_some_and(|media| {
                    transport.offer > 0.
                        && (media.offer - transport.offer).abs() < f64::EPSILON
                        && matches!(media.peer, RTCPeerConnectionState::Connected)
                        && media.playback == HelperMediaPlayback::Playing
                });
                call.state = match state {
                    CallState::Live if !playable && transport.was_live => CallState::Reconnecting,
                    CallState::Live if !playable => CallState::Connecting,
                    state => state.clone(),
                };
                transport.was_live |= call.state == CallState::Live;
                self.call_active = matches!(
                    call.state,
                    CallState::Connecting | CallState::Live | CallState::Reconnecting
                );
                if let Some(line) = line {
                    if call.lines.len() == MAX_LINES {
                        call.lines.remove(0);
                    }
                    call.lines.push(line.clone());
                }
                if error.is_some() {
                    call.error.clone_from(error);
                }
                if file.is_some() {
                    call.file.clone_from(file);
                }
                if !self.call_active {
                    transport.mute_pending = false;
                }
                if call.state != CallState::Live || call.muted {
                    call.level = 0.;
                }
                cx.notify();
            }
            ServerMessage::CallLevels { call_id, mic, .. }
                if &call.call_id == call_id && call.state == CallState::Live && !call.muted =>
            {
                call.level = mic.clamp(0., 1.) as f32;
                cx.notify();
            }
            _ => {}
        }
    }
}
