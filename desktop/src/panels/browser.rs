use crate::{
    live_frame::input::{is_paste, key_input, modifiers},
    protocol::{
        BrowserButton, BrowserChoice, BrowserClientMessage as Command,
        BrowserClientMessageFeedbackAction as FeedbackAction,
        BrowserClientMessageKeyKind as KeyKind, BrowserClientMessageMouseKind as MouseKind,
        BrowserFeedback, BrowserRecording, BrowserServerMessage as Event, BrowserState,
        BrowserStatus, BrowserTool, ClientMessage,
    },
    shell::Desktop,
    state::ConnectionState,
};
use async_channel::{Receiver, Sender};
use gpui::{
    AppContext, Bounds, ClickEvent, Context, CursorStyle, Entity, FocusHandle, Focusable,
    FontWeight, Image, ImageFormat, InteractiveElement, IntoElement, Keystroke, Modifiers,
    MouseButton, ObjectFit, ParentElement, Pixels, Point, Render, RenderImage, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Task, WeakEntity, Window, canvas, div, img,
    point, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::{
    cell::Cell,
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tungstenite::{Error, Message, WebSocket, client::IntoClientRequest};

type Frame = Arc<RenderImage>;

#[derive(Default)]
struct Update {
    linked: Option<bool>,
    state: Option<BrowserState>,
    meta: Option<(f64, f64)>,
    frame: Option<Frame>,
    recordings: Option<Vec<BrowserRecording>>,
    feedback: Option<Result<BrowserFeedback, String>>,
}

struct BrowserSocket {
    outgoing: Sender<Command>,
    movement: Arc<Mutex<Option<Command>>>,
}

impl BrowserSocket {
    fn connect(
        port: u16,
        web_port: u16,
        key: String,
        renderer: gpui::SvgRenderer,
    ) -> (Self, Arc<Mutex<Update>>, Receiver<()>) {
        let (outgoing, input) = async_channel::bounded(128);
        let (notify, changes) = async_channel::bounded(1);
        let update = Arc::new(Mutex::new(Update::default()));
        let worker_update = update.clone();
        let movement = Arc::new(Mutex::new(None));
        let worker_movement = movement.clone();
        std::thread::spawn(move || {
            let mut size = None;
            let publish = |change: &dyn Fn(&mut Update)| {
                if let Ok(mut pending) = worker_update.lock() {
                    change(&mut pending);
                }
                let _ = notify.try_send(());
            };
            let mut delay = 400_u64;
            while !input.is_closed() {
                if let Some(mut ws) = connect_socket(port, web_port, &key) {
                    publish(&|update| update.linked = Some(true));
                    let _ = write(&mut ws, &Command::RecordList);
                    delay = 400;
                    if let Some(size) = &size {
                        let _ = write(&mut ws, size);
                    }
                    while !input.is_closed() {
                        let mut failed = false;
                        while let Ok(command) = input.try_recv() {
                            if matches!(command, Command::View { .. }) {
                                size = Some(command.clone());
                            }
                            if write(&mut ws, &command).is_err() {
                                failed = true;
                                break;
                            }
                        }
                        if failed {
                            break;
                        }
                        let movement = worker_movement
                            .lock()
                            .ok()
                            .and_then(|mut move_command| move_command.take());
                        if let Some(movement) = movement
                            && write(&mut ws, &movement).is_err()
                        {
                            break;
                        }
                        match ws.read() {
                            Ok(Message::Text(message)) => {
                                match serde_json::from_str::<Event>(&message) {
                                    Ok(Event::State { state }) => {
                                        publish(&|update| update.state = Some(state.clone()))
                                    }
                                    Ok(Event::Meta { w, h }) => {
                                        publish(&|update| update.meta = Some((w, h)))
                                    }
                                    Ok(Event::Recordings { list }) => {
                                        publish(&|update| update.recordings = Some(list.clone()))
                                    }
                                    Ok(Event::Feedback { item, error }) => publish(&|update| {
                                        update.feedback =
                                            item.clone().map(Ok).or_else(|| error.clone().map(Err));
                                    }),
                                    _ => {}
                                }
                            }
                            Ok(Message::Binary(bytes)) => {
                                if let Ok(frame) =
                                    Image::from_bytes(ImageFormat::Jpeg, bytes.to_vec())
                                        .to_image_data(renderer.clone())
                                {
                                    publish(&|update| update.frame = Some(frame.clone()));
                                }
                            }
                            Ok(Message::Close(_)) => break,
                            Ok(_) => {}
                            Err(Error::Io(error))
                                if matches!(
                                    error.kind(),
                                    ErrorKind::WouldBlock | ErrorKind::TimedOut
                                ) => {}
                            Err(_) => break,
                        }
                    }
                    let _ = ws.close(None);
                }
                publish(&|update| update.linked = Some(false));
                let timeout = Instant::now() + Duration::from_millis(delay);
                while !input.is_closed() && Instant::now() < timeout {
                    if let Ok(command @ Command::View { .. }) = input.try_recv() {
                        size = Some(command);
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                delay = (delay * 2).min(5000);
            }
        });
        (Self { outgoing, movement }, update, changes)
    }

    fn send(&self, command: Command) {
        let _ = self.outgoing.try_send(command);
    }
}

fn connect_socket(port: u16, web_port: u16, key: &str) -> Option<WebSocket<TcpStream>> {
    if key.is_empty()
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return None;
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let timeout = Some(Duration::from_secs(2));
    let tcp = TcpStream::connect_timeout(&address, timeout.unwrap_or_default()).ok()?;
    tcp.set_read_timeout(timeout).ok()?;
    tcp.set_write_timeout(timeout).ok()?;
    tcp.set_nodelay(true).ok()?;
    let mut request = format!("ws://127.0.0.1:{port}/ws/browser?key={key}")
        .into_client_request()
        .ok()?;
    request.headers_mut().insert(
        "Origin",
        format!("http://127.0.0.1:{web_port}").parse().ok()?,
    );
    let mut ws = tungstenite::client(request, tcp).ok()?.0;
    ws.get_mut()
        .set_read_timeout(Some(Duration::from_millis(16)))
        .ok()?;
    Some(ws)
}

fn write(ws: &mut WebSocket<TcpStream>, command: &Command) -> Result<(), Error> {
    if let Ok(wire) = serde_json::to_string(command) {
        ws.send(Message::Text(wire.into()))?;
    }
    Ok(())
}

pub(super) struct BrowserView {
    desktop: WeakEntity<Desktop>,
    socket: BrowserSocket,
    // Port, web port and key the socket was opened with; a new server instance changes them.
    endpoint: (u16, u16, String),
    _events: Task<()>,
    address: Entity<InputState>,
    focus: FocusHandle,
    state: Option<BrowserState>,
    frame: Option<Frame>,
    meta: (f64, f64),
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    size: Rc<Cell<(u32, u32, u32)>>,
    linked: bool,
    watch_only: bool,
    took_over: bool,
    clicked: usize,
    recordings: Vec<BrowserRecording>,
    library: bool,
    picking: bool,
    capture_owner: Option<String>,
    feedback: Option<String>,
    // A page a card asked for before Chrome was live; opened in a new tab once it is.
    pending_url: Option<String>,
}

impl Desktop {
    pub(super) fn open_browser_panel(
        &mut self,
        watch_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_ui.browser.take().is_some() {
            self.panel_ui.browser_full = false;
            cx.notify();
            return;
        }
        let ConnectionState::Connected { port, web_port, .. } = self.store.connection else {
            return;
        };
        let endpoint = (port, web_port, self.store.browser_key.clone().unwrap_or_default());
        let (socket, update, notify) = if watch_only {
            let (outgoing, _) = async_channel::bounded(1);
            let (_, notifications) = async_channel::bounded(1);
            (
                BrowserSocket {
                    outgoing,
                    movement: Arc::new(Mutex::new(None)),
                },
                Arc::new(Mutex::new(Update::default())),
                notifications,
            )
        } else {
            let Some(key) = self.store.browser_key.clone() else {
                return;
            };
            BrowserSocket::connect(port, web_port, key, cx.svg_renderer())
        };
        let owner = cx.entity();
        let desktop = cx.weak_entity();
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search or enter address"));
        let view = cx.new(|cx: &mut Context<BrowserView>| {
            cx.observe_in(&owner, window, |view: &mut BrowserView, owner, window, cx| {
                let app = owner.read(cx);
                if let ConnectionState::Connected { port, web_port, .. } = app.store.connection
                    && let Some(key) = app.store.browser_key.clone()
                    && !view.watch_only
                    && view.endpoint != (port, web_port, key.clone())
                {
                    view.reconnect((port, web_port, key), window, cx);
                }
                cx.notify();
            })
            .detach();
            cx.on_release_in(window, |view, window, cx| {
                view.socket.outgoing.close();
                if let Some(frame) = view.frame.take() {
                    cx.drop_image(frame, Some(window));
                }
            })
            .detach();
            cx.observe_window_visibility(window, |view, visibility, window, cx| {
                if !visibility.is_visible() && view.linked && !view.watch_only {
                    let (width, height, _) = view.size.get();
                    view.socket.send(Command::View {
                        open: true,
                        visible: false,
                        w: f64::from(width),
                        h: f64::from(height),
                        dpr: Some(f64::from(window.scale_factor())),
                        sw: None,
                        sh: None,
                    });
                }
                view.size.set((0, 0, 0));
                cx.notify();
            })
            .detach();
            let events = BrowserView::listen(update, notify, window, cx);
            cx.subscribe_in(&address, window, |view, input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && view.live() {
                    let url = input.read(cx).value();
                    if let Some(url) = address_url(&url) {
                        view.socket.send(Command::Navigate { url });
                        view.focus.focus(window, cx);
                    }
                }
                if matches!(event, InputEvent::Focus) {
                    input.update(cx, |state, cx| state.select_all(window, cx));
                }
                if matches!(event, InputEvent::Blur) {
                    let url = view.state.as_ref().and_then(active_url).unwrap_or("");
                    if input.read(cx).value().as_str() != url {
                        input.update(cx, |state, cx| state.set_value(url.to_owned(), window, cx));
                    }
                }
            })
            .detach();
            BrowserView {
                desktop,
                socket,
                endpoint,
                _events: events,
                address,
                focus: cx.focus_handle(),
                state: None,
                frame: None,
                meta: (0., 0.),
                bounds: Rc::new(Cell::new(None)),
                size: Rc::new(Cell::new((0, 0, 0))),
                linked: false,
                watch_only,
                took_over: false,
                clicked: 1,
                recordings: Vec::new(),
                library: false,
                picking: false,
                capture_owner: None,
                feedback: None,
                pending_url: None,
            }
        });
        self.panel_ui.browser = Some(view);
        self.panel_ui.browser_full = false;
        self.panel_ui.expanded = false;
        cx.notify();
    }

    /// Opens `url` in a new tab of the Browser panel, starting Chrome if needed.
    /// False when the panel cannot take it now (no browser key, watch-only or an agent holds it).
    pub(crate) fn open_in_browser_panel(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.store.browser_key.is_none()
            || !matches!(self.store.connection, ConnectionState::Connected { .. })
        {
            return false;
        }
        if self.panel_ui.browser.is_none() {
            self.open_browser_panel(false, window, cx);
        }
        let Some(view) = self.panel_ui.browser.clone() else {
            return false;
        };
        let accepted = view.update(cx, |view, cx| {
            if view.watch_only || view.locked() {
                return false;
            }
            if view.live() {
                view.socket.send(Command::TabOpen { url });
            } else {
                view.pending_url = Some(url);
                view.socket.send(Command::Start);
            }
            cx.notify();
            true
        });
        cx.notify();
        accepted
    }

    pub(crate) fn browser_open(&self) -> bool {
        self.panel_ui.browser.is_some()
    }

    pub(crate) fn render_browser(&self) -> Option<gpui::AnyElement> {
        self.panel_ui
            .browser
            .clone()
            .map(IntoElement::into_any_element)
    }
}

impl BrowserView {
    fn listen(
        update: Arc<Mutex<Update>>,
        notify: Receiver<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |view, cx| {
            while notify.recv().await.is_ok() {
                let update = update
                    .lock()
                    .map(|mut update| std::mem::take(&mut *update))
                    .unwrap_or_default();
                if view
                    .update_in(cx, |view, window, cx| view.receive(update, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    // The old worker keeps retrying its stale key, so close it and open one on the new endpoint.
    fn reconnect(&mut self, endpoint: (u16, u16, String), window: &mut Window, cx: &mut Context<Self>) {
        self.socket.outgoing.close();
        let (socket, update, notify) =
            BrowserSocket::connect(endpoint.0, endpoint.1, endpoint.2.clone(), cx.svg_renderer());
        self.socket = socket;
        self.endpoint = endpoint;
        self._events = Self::listen(update, notify, window, cx);
        self.receive(Update { linked: Some(false), ..Update::default() }, window, cx);
    }

    fn receive(&mut self, update: Update, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(linked) = update.linked {
            self.linked = linked;
            if linked {
                self.size.set((0, 0, 0));
            } else {
                self.state = None;
                self.capture_owner = None;
            }
        }
        if let Some(recordings) = update.recordings {
            self.recordings = recordings;
        }
        if let Some(result) = update.feedback {
            let owner = self.capture_owner.take();
            match result {
                Err(error) => self.feedback = Some(error),
                Ok(item) => self.attach_capture(item, owner, window, cx),
            }
        }
        if let Some(meta) = update.meta {
            self.meta = meta;
        }
        if let Some(state) = update.state {
            if !state.driving {
                self.took_over = false;
            }
            let tab_url = active_url(&state).unwrap_or("");
            if !self.address.read(cx).focus_handle(cx).is_focused(window)
                && self.address.read(cx).value().as_str() != tab_url
            {
                self.address.update(cx, |address, cx| {
                    address.set_value(tab_url.to_owned(), window, cx)
                });
            }
            self.state = Some(state);
            self.open_pending(cx);
        }
        if let Some(frame) = update.frame {
            if let Some(old) = self.frame.replace(frame) {
                cx.drop_image(old, Some(window));
            }
        } else if !self.linked
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.status != BrowserStatus::Live)
        {
            if let Some(old) = self.frame.take() {
                cx.drop_image(old, Some(window));
            }
        }
        cx.notify();
    }

    fn attach_capture(
        &mut self,
        item: BrowserFeedback,
        owner: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = owner else { return };
        let Some(app) = self.desktop.upgrade() else {
            return;
        };
        let ConnectionState::Connected { web_port, .. } = app.read(cx).store.connection else {
            return;
        };
        let path = item.src;
        let read = cx
            .background_spawn(async move { crate::server::read_browser_capture(web_port, &path) });
        cx.spawn_in(window, async move |view, cx| {
            let bytes = read.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(bytes) = bytes else {
                    view.feedback = Some("The screenshot could not be loaded.".into());
                    cx.notify();
                    return;
                };
                let added = view
                    .desktop
                    .update(cx, |app, cx| {
                        if app.store.current.as_deref() != Some(&owner) {
                            return false;
                        }
                        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes));
                        if !app.attach_downloaded_image(image, &item.name, window, cx) {
                            return false;
                        }
                        app.panel_ui.browser_full = false;
                        app.append_panel_draft(&item.text, window, cx);
                        true
                    })
                    .unwrap_or(false);
                view.feedback = Some(
                    if added {
                        "Capture added to your message."
                    } else {
                        "The capture could not be added to your message."
                    }
                    .into(),
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn capture(
        &mut self,
        action: FeedbackAction,
        point: Option<(f64, f64)>,
        cx: &mut Context<Self>,
    ) {
        if !self.live() || self.capture_owner.is_some() {
            return;
        }
        let Some(app) = self.desktop.upgrade() else {
            return;
        };
        let app = app.read(cx);
        self.capture_owner = app.store.current.clone().filter(|_| app.can_write());
        if self.capture_owner.is_some() {
            self.feedback = None;
            self.socket.send(Command::Feedback {
                action,
                x: point.map(|p| p.0),
                y: point.map(|p| p.1),
            });
        }
        cx.notify();
    }

    fn collapse(&mut self, cx: &mut Context<Self>) {
        let _ = self.desktop.update(cx, |app, cx| {
            app.panel_ui.browser.take();
            app.panel_ui.browser_full = false;
            cx.notify();
        });
    }

    fn open_pending(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.state.as_ref().map(|state| state.status.clone()) else {
            return;
        };
        if self.locked() || status == BrowserStatus::Error {
            if let Some(url) = self.pending_url.take() {
                cx.open_url(&url);
            }
        } else if self.live()
            && let Some(url) = self.pending_url.take()
        {
            self.socket.send(Command::TabOpen { url });
        }
    }

    fn live(&self) -> bool {
        self.linked
            && !self.watch_only
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.status == BrowserStatus::Live)
    }

    fn locked(&self) -> bool {
        !self.took_over && self.state.as_ref().is_some_and(|state| state.driving)
    }

    #[allow(clippy::too_many_arguments)]
    fn mouse(
        &self,
        kind: MouseKind,
        location: Point<Pixels>,
        button: Option<MouseButton>,
        clicks: usize,
        mods: Modifiers,
        wheel: Point<Pixels>,
    ) {
        if !self.live() || self.locked() || self.picking {
            return;
        }
        let Some((x, y)) = self.page_point(location) else {
            return;
        };
        let (w, h) = self.meta;
        if (x < 0. || y < 0. || x > w || y > h)
            && kind != MouseKind::Up
            && !(kind == MouseKind::Move && button.is_some())
        {
            return;
        }
        let (button, mask) = match button {
            Some(MouseButton::Left) => (BrowserButton::Left, 1.),
            Some(MouseButton::Right) => (BrowserButton::Right, 2.),
            Some(MouseButton::Middle) => (BrowserButton::Middle, 4.),
            _ => (BrowserButton::None, 0.),
        };
        let movement = kind == MouseKind::Move;
        let buttons = if kind == MouseKind::Up { 0. } else { mask };
        let command = Command::Mouse {
            kind,
            x: x.clamp(0., w),
            y: y.clamp(0., h),
            button,
            buttons,
            clicks: clicks.min(3) as f64,
            mods: modifiers(mods),
            dx: -f64::from(wheel.x),
            dy: -f64::from(wheel.y),
        };
        if let Ok(mut pending) = self.socket.movement.lock() {
            if movement {
                *pending = Some(command);
                return;
            }
            if let Some(last) = pending.take() {
                self.socket.send(last);
            }
        }
        self.socket.send(command);
    }

    fn page_point(&self, location: Point<Pixels>) -> Option<(f64, f64)> {
        self.frame.as_ref()?;
        let bounds = self.bounds.get()?;
        let (w, h) = self.meta;
        if w <= 0. || h <= 0. {
            return None;
        }
        let (width, height) = (f64::from(bounds.size.width), f64::from(bounds.size.height));
        let scale = (width / w).min(height / h);
        if scale <= 0. {
            return None;
        }
        let x = (f64::from(location.x - bounds.origin.x) - (width - w * scale) / 2.) / scale;
        let y = (f64::from(location.y - bounds.origin.y) - (height - h * scale) / 2.) / scale;
        Some((x, y))
    }

    fn key(&self, key: &Keystroke, down: bool, repeat: bool, cx: &mut Context<Self>) {
        if !self.live() || (down && self.locked()) {
            return;
        }
        if is_paste(key) {
            if down
                && let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                && text.len() <= 64 * 1024
            {
                self.socket.send(Command::Text { text });
            }
            return;
        }
        let input = key_input(key, down);
        self.socket.send(Command::Key {
            kind: if down { KeyKind::Down } else { KeyKind::Up },
            key: input.key,
            code: input.code,
            key_code: f64::from(input.key_code),
            text: input.text,
            mods: input.mods,
            location: 0.,
            repeat,
        });
    }

    fn button(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        disabled: bool,
        command: Command,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id).cursor_pointer()
            .ghost()
            .small()
            .size(px(26.))
            .icon(crate::dock::chrome_icon(icon))
            .tooltip(label)
            .accessibility_label(label)
            .disabled(disabled)
            .on_click(cx.listener(move |view, _, _, _| view.socket.send(command.clone())))
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = self
            .desktop
            .upgrade()
            .expect("browser belongs to the desktop");
        let app = desktop.read(cx);
        let p = app.palette;
        let web_url = app.web_url();
        let full = app.panel_ui.browser_full;
        let session = app.store.selected();
        let choice = session.and_then(|session| session.browser_choice.clone().flatten());
        let session_id = session.map(|session| session.id.clone());
        let choice_name = match choice {
            Some(BrowserChoice::Background) => "Background",
            Some(BrowserChoice::Chrome) => "My Chrome",
            _ => "Ask first",
        };
        let setting = self.desktop.clone();
        let can_write = app.can_write() && !self.watch_only;
        let state = self.state.as_ref();
        let live = self.live();
        let dpr = window.scale_factor();
        let viewport = window.viewport_size();
        let send_view = !self.watch_only && self.linked;
        let visible = window.visibility().is_visible();
        let bounds = self.bounds.clone();
        let size = self.size.clone();
        let sender = self.socket.outgoing.clone();
        let io = canvas(
            move |bounds_px, _, _| {
                bounds.set(Some(bounds_px));
                let (w, h) = (
                    f32::from(bounds_px.size.width) * dpr,
                    f32::from(bounds_px.size.height) * dpr,
                );
                let dims = (
                    w.round() as u32,
                    h.round() as u32,
                    (dpr * 100.).round() as u32,
                );
                if send_view && size.get() != dims {
                    let sent = sender.try_send(Command::View {
                        open: true,
                        visible,
                        w: f64::from(dims.0),
                        h: f64::from(dims.1),
                        dpr: Some(f64::from(dpr)),
                        sw: Some(f64::from(viewport.width)),
                        sh: Some(f64::from(viewport.height)),
                    });
                    if sent.is_ok() {
                        size.set(dims);
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();
        let mut stage = div()
            .id("browser-frame")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .rounded(px(9.))
            .bg(p.soft)
            .border_1()
            .border_color(p.line)
            .track_focus(&self.focus)
            .tab_stop(true)
            .aria_label("Type into the page")
            .when(self.picking, |stage| stage.cursor(CursorStyle::Crosshair))
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, _, cx| {
                if view.picking && event.keystroke.key == "escape" {
                    view.picking = false;
                    cx.notify();
                } else {
                    view.key(&event.keystroke, true, event.is_held, cx);
                }
                cx.stop_propagation();
            }))
            .on_key_up(cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| {
                view.key(&event.keystroke, false, false, cx);
                cx.stop_propagation();
            }))
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, _| {
                view.mouse(
                    MouseKind::Move,
                    event.position,
                    event.pressed_button,
                    0,
                    event.modifiers,
                    point(px(0.), px(0.)),
                );
            }))
            .on_scroll(cx.listener(|view, event: &gpui::ScrollEvent, _, cx| {
                view.mouse(
                    MouseKind::Wheel,
                    event.position,
                    None,
                    0,
                    event.modifiers,
                    event.delta.pixel_delta(px(40.)),
                );
                cx.stop_propagation();
            }))
            .child(io);
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            stage = stage
                .on_mouse_down(
                    button,
                    cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                        if view.picking {
                            if event.button == MouseButton::Left
                                && let Some((x, y)) = view.page_point(event.position)
                                && (0. ..=view.meta.0).contains(&x)
                                && (0. ..=view.meta.1).contains(&y)
                            {
                                view.picking = false;
                                view.capture(FeedbackAction::Pick, Some((x, y)), cx);
                            }
                            return;
                        }
                        if view.live() {
                            view.focus.focus(window, cx);
                            view.clicked = event.click_count;
                            view.mouse(
                                MouseKind::Down,
                                event.position,
                                Some(event.button),
                                view.clicked,
                                event.modifiers,
                                point(px(0.), px(0.)),
                            );
                        }
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(|view, event: &gpui::MouseUpEvent, _, _| {
                        if view.capture_owner.is_some() {
                            return;
                        }
                        view.mouse(
                            MouseKind::Up,
                            event.position,
                            Some(event.button),
                            view.clicked,
                            event.modifiers,
                            point(px(0.), px(0.)),
                        );
                    }),
                );
        }
        if let Some(frame) = &self.frame {
            stage = stage.child(
                img(frame.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        } else {
            let message = match state.map(|state| &state.status) {
                _ if self.watch_only => "The browser is stopped",
                _ if !self.linked => "Connecting…",
                Some(BrowserStatus::Starting) => "Starting Chrome…",
                Some(BrowserStatus::Error) => "Chrome could not start",
                Some(BrowserStatus::Stopped) if state.is_some_and(|state| state.held) => {
                    "The browser is stopped"
                }
                _ => "Loading…",
            };
            let error = state.and_then(|state| state.error.clone());
            stage = stage.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .items_center()
                    .justify_center()
                    .text_color(p.ink)
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(message),
                    )
                    .children(error)
                    .when(
                        self.watch_only
                            || state.is_some_and(|state| {
                                state.held || state.status == BrowserStatus::Error
                            }),
                        |status| {
                            status.child(
                                Button::new("browser-retry").cursor_pointer()
                                    .primary()
                                    .label("Start")
                                    .on_click(cx.listener(|view, _, _, _| {
                                        if !view.watch_only {
                                            view.socket.send(Command::Start);
                                        }
                                    })),
                            )
                        },
                    ),
            );
        }
        if live && self.locked() {
            stage = stage.child(
                div()
                    .absolute()
                    .bottom(px(12.))
                    .right(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(6.))
                    .rounded(px(8.))
                    .bg(p.surface)
                    .child("Claude is using this tab")
                    .child(
                        Button::new("browser-take-over").cursor_pointer()
                            .ghost()
                            .small()
                            .label("Take over")
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.took_over = true;
                                cx.notify();
                            })),
                    ),
            );
        }
        if self.library {
            let list = div()
                .id("browser-recordings-list")
                .absolute()
                .inset_0()
                .size_full()
                .occlude()
                .bg(p.bg)
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .overflow_y_scroll()
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Recordings"))
                .when(self.recordings.is_empty(), |list| {
                    list.child(div().text_color(p.muted).child("No recordings yet"))
                })
                .children(self.recordings.iter().map(|recording| {
                    let title = recording
                        .title
                        .as_ref()
                        .and_then(|title| title.as_deref())
                        .unwrap_or("Browser recording");
                    let url = web_url
                        .as_ref()
                        .map(|base| format!("{base}{}", recording.src));
                    Button::new(SharedString::from(recording.path.clone())).cursor_pointer()
                        .ghost()
                        .label(title.to_owned())
                        .icon(crate::dock::chrome_icon(IconName::Film))
                        .disabled(url.is_none())
                        .on_click(move |_, _, cx| {
                            if let Some(url) = &url {
                                cx.open_url(url);
                            }
                        })
                }));
            stage = stage.child(list);
        } else if self.picking || self.feedback.is_some() || self.capture_owner.is_some() {
            let text = if self.picking {
                "Click an element to capture it."
            } else if self.capture_owner.is_some() {
                "Capturing…"
            } else {
                self.feedback.as_deref().unwrap_or("")
            };
            stage = stage.child(
                div()
                    .absolute()
                    .top(px(9.))
                    .left(px(9.))
                    .rounded_full()
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.line)
                    .px(px(10.))
                    .py(px(5.))
                    .text_color(p.muted)
                    .child(text.to_owned()),
            );
        }
        let qa_desktop = self.desktop.clone();
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(6.))
            .py(px(5.))
            .child(self.button(
                "browser-back",
                IconName::ChevronLeft,
                "Back",
                !live || !state.is_some_and(|state| state.can_back),
                Command::Back,
                cx,
            ))
            .child(self.button(
                "browser-forward",
                IconName::ChevronRight,
                "Forward",
                !live || !state.is_some_and(|state| state.can_forward),
                Command::Forward,
                cx,
            ))
            .child(self.button(
                "browser-reload",
                IconName::RotateCw,
                "Reload",
                !live,
                Command::Reload,
                cx,
            ))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.address)
                        .xsmall()
                        .px(px(6.))
                        .disabled(!live),
                ),
            )
            .child(
                Button::new("browser-pick").cursor_pointer()
                    .ghost()
                    .small()
                    .icon(crate::dock::chrome_icon(IconName::Scan))
                    .selected(self.picking)
                    .accessibility_label("Pick elements")
                    .tooltip("Pick elements to attach")
                    .disabled(!live || !can_write || self.library || self.capture_owner.is_some())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.picking = !view.picking;
                        view.feedback = None;
                        if view.picking {
                            view.focus.focus(window, cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("browser-screenshot").cursor_pointer()
                    .small()
                    .ghost()
                    .icon(crate::dock::chrome_icon(IconName::Camera))
                    .accessibility_label("Screenshot the page")
                    .tooltip("Screenshot the whole page to attach")
                    .disabled(!live || !can_write || self.capture_owner.is_some())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.picking = false;
                        view.capture(FeedbackAction::Screenshot, None, cx);
                    })),
            )
            .child(
                Button::new("browser-qa").cursor_pointer()
                    .small()
                    .ghost()
                    .icon(IconName::Settings)
                    .accessibility_label("Test this app with Claude")
                    .tooltip("Test this app with Claude")
                    .dropdown_menu(move |menu, _, cx| {
                        let enabled = qa_desktop.upgrade().is_some_and(|app| {
                            let app = app.read(cx);
                            app.can_write()
                                && app
                                    .store
                                    .selected()
                                    .is_some_and(|session| session.caps.slash)
                        });
                        let mut menu = menu.label("Fills in the composer");
                        for (label, command) in [
                            ("Learn this app", "/tarcsweb:learn-app"),
                            ("Validate PR", "/tarcsweb:validate-pr"),
                        ] {
                            let desktop = qa_desktop.clone();
                            menu =
                                menu.item(PopupMenuItem::new(label).disabled(!enabled).on_click(
                                    move |_, window, cx| {
                                        let _ = desktop.update(cx, |app, cx| {
                                            app.panel_ui.browser_full = false;
                                            app.append_panel_draft(command, window, cx);
                                        });
                                    },
                                ));
                        }
                        let desktop = qa_desktop.clone();
                        menu.separator().item(
                            PopupMenuItem::new("Open browser tools in web").on_click(
                                move |_, _, cx| {
                                    if let Some(url) =
                                        desktop.upgrade().and_then(|app| app.read(cx).web_url())
                                    {
                                        cx.open_url(&url);
                                    }
                                },
                            ),
                        )
                    }),
            );
        let tabs = div()
            .id("browser-tabs")
            .flex()
            .items_center()
            .gap(px(3.))
            .px(px(6.))
            .overflow_x_scroll()
            .children(
                state
                    .into_iter()
                    .flat_map(|state| state.tabs.iter().map(move |tab| (state, tab)))
                    .map(|(state, tab)| {
                        let id = tab.id.clone();
                        let close = id.clone();
                        let title = if !tab.title.is_empty() && tab.title != tab.url {
                            tab.title.clone()
                        } else if blank_url(&tab.url) {
                            "New tab".to_owned()
                        } else {
                            tab.url.clone()
                        };
                        let selected = state.active.as_ref() == Some(&id);
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .rounded(px(7.))
                            .when(selected, |tab| tab.bg(p.soft))
                            .child(
                                Button::new(SharedString::from(format!("browser-tab-{id}"))).cursor_pointer()
                                    .ghost()
                                    .small()
                                    .max_w(px(190.))
                                    .label(title)
                                    .selected(selected)
                                    .disabled(!live)
                                    .on_click(cx.listener(move |view, _, _, _| {
                                        view.socket.send(Command::TabSelect { id: id.clone() })
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("browser-close-{close}"))).cursor_pointer()
                                    .ghost()
                                    .small()
                                    .icon(IconName::Close)
                                    .accessibility_label("Close browser tab")
                                    .tooltip("Close tab")
                                    .disabled(!live)
                                    .on_click(cx.listener(move |view, _, _, _| {
                                        view.socket.send(Command::TabClose { id: close.clone() })
                                    })),
                            )
                    }),
            )
            .when(live, |tabs| {
                tabs.child(self.button(
                    "browser-new",
                    IconName::Plus,
                    "New tab",
                    false,
                    Command::TabNew,
                    cx,
                ))
            });
        let engine = if self.watch_only
            || state.is_some_and(|state| state.status == BrowserStatus::Stopped)
        {
            "Stopped"
        } else {
            state
                .and_then(|state| state.engine.as_deref())
                .unwrap_or("")
        };
        let running = state.is_some_and(|state| {
            matches!(state.status, BrowserStatus::Live | BrowserStatus::Starting)
        });
        let recording = state.and_then(|state| state.rec.as_ref());
        let count = self.recordings.len();
        div()
            .id("browser")
            .flex()
            .flex_col()
            .occlude()
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(px(if full { 16. } else { 12. }))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.muted)
            .text_size(px(13.))
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape" || view.focus.is_focused(window) {
                    return;
                }
                if view.address.read(cx).focus_handle(cx).is_focused(window) {
                    if let Some(url) = view.state.as_ref().and_then(active_url) {
                        view.address.update(cx, |address, cx| {
                            address.set_value(url.to_owned(), window, cx)
                        });
                    }
                    window.blur(cx);
                } else if view.library || view.picking {
                    view.library = false;
                    view.picking = false;
                    cx.notify();
                } else {
                    view.collapse(cx);
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(52.))
                    .flex_none()
                    .pl(px(14.))
                    .pr(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .text_size(px(16.))
                            .child("Browser"),
                    )
                    .when(full, |header| {
                        header.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .child(engine.to_owned()),
                        )
                    })
                    .child(div().flex_1())
                    .when(full && viewport.width >= px(620.), |header| {
                        header.children(
                            [
                                (BrowserTool::Claude, "Claude"),
                                (BrowserTool::Playwright, "Playwright"),
                                (BrowserTool::Devtools, "DevTools"),
                            ]
                            .map(|(tool, name)| {
                                let on = state.is_some_and(|state| state.tools.contains(&tool));
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .px(px(8.))
                                    .h(px(22.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(p.line)
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .child(div().size(px(6.)).rounded_full().bg(if on {
                                        p.appearance.color("--green").unwrap_or(p.muted)
                                    } else {
                                        p.line2
                                    }))
                                    .child(name)
                            }),
                        )
                    })
                    .child(
                        Button::new("browser-choice").cursor_pointer()
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .h(px(24.))
                            .px(px(6.))
                            .label(choice_name)
                            .dropdown_caret(true)
                            .accessibility_label(format!(
                                "Browser for this session's agents: {choice_name}"
                            ))
                            .disabled(session_id.is_none())
                            .dropdown_menu(move |menu, _, _| {
                                [
                                    (None, "Ask first"),
                                    (Some(BrowserChoice::Background), "Background"),
                                    (Some(BrowserChoice::Chrome), "My Chrome"),
                                ]
                                .into_iter()
                                .fold(
                                    menu.label("Where this session's agents browse"),
                                    |menu, (next, label)| {
                                        let desktop = setting.clone();
                                        let id = session_id.clone();
                                        menu.item(
                                            PopupMenuItem::new(label)
                                                .checked(next == choice)
                                                .disabled(!can_write)
                                                .on_click(move |_, _, cx| {
                                                    if let Some(session_id) = &id {
                                                        let _ = desktop.update(cx, |app, _| {
                                                            app.request(ClientMessage::SetBrowser {
                                                                session_id: session_id.clone(),
                                                                choice: next.clone(),
                                                            })
                                                        });
                                                    }
                                                }),
                                        )
                                    },
                                )
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .child(
                                Button::new("browser-recordings").cursor_pointer()
                                    .small()
                                    .ghost()
                                    .size(px(26.))
                                    .icon(crate::dock::chrome_icon(IconName::Film))
                                    .selected(self.library)
                                    .accessibility_label(if count == 0 {
                                        "Recordings".into()
                                    } else {
                                        format!("Recordings ({count})")
                                    })
                                    .tooltip("Recordings")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.library = !view.library;
                                        view.picking = false;
                                        cx.notify();
                                    })),
                            )
                            .when(count > 0, |button| {
                                button.child(
                                    div()
                                        .absolute()
                                        .top(px(-3.))
                                        .right(px(-3.))
                                        .rounded_full()
                                        .px(px(4.))
                                        .bg(p.line)
                                        .text_size(px(10.))
                                        .child(if count > 99 {
                                            "99+".to_owned()
                                        } else {
                                            count.to_string()
                                        }),
                                )
                            }),
                    )
                    .child(
                        self.button(
                            "browser-record",
                            if recording.is_some() {
                                IconName::Square
                            } else {
                                IconName::CircleDot
                            },
                            if recording.is_some_and(|rec| rec.saving == Some(true)) {
                                "Saving the recording"
                            } else if recording.is_some() {
                                "Stop recording"
                            } else {
                                "Record a video of this tab"
                            },
                            !live || recording.is_some_and(|rec| rec.saving == Some(true)),
                            Command::Record {
                                on: recording.is_none(),
                            },
                            cx,
                        )
                        .when(recording.is_some(), |button| button.text_color(p.red)),
                    )
                    .child(self.button(
                        "browser-power",
                        IconName::Power,
                        if running {
                            "Stop the browser"
                        } else {
                            "Start the browser"
                        },
                        !self.linked || self.watch_only,
                        if running {
                            Command::Stop
                        } else {
                            Command::Start
                        },
                        cx,
                    ))
                    .child(
                        Button::new("browser-full").cursor_pointer()
                            .small()
                            .ghost()
                            .size(px(26.))
                            .icon(if full {
                                IconName::Minimize
                            } else {
                                IconName::Maximize
                            })
                            .accessibility_label(if full { "Dock browser" } else { "Full screen" })
                            .tooltip(if full { "Dock browser" } else { "Full screen" })
                            .on_click(cx.listener(|view, _, _, cx| {
                                let _ = view.desktop.update(cx, |app, cx| {
                                    app.panel_ui.browser_full = !app.panel_ui.browser_full;
                                    cx.notify();
                                });
                            })),
                    )
                    .child(
                        Button::new("browser-close").cursor_pointer()
                            .ghost()
                            .small()
                            .size(px(26.))
                            .icon(IconName::Minus)
                            .accessibility_label("Collapse browser")
                            .tooltip("Collapse")
                            .on_click(cx.listener(|view, _, _, cx| view.collapse(cx))),
                    ),
            )
            // A stopped browser has no page to drive, so its address and tab rows stay hidden.
            .when(running, |browser| browser.child(toolbar).child(tabs))
            .child(stage)
    }
}

fn blank_url(url: &str) -> bool {
    url.is_empty()
        || url == "about:blank"
        || url.starts_with("chrome://newtab")
        || url.starts_with("chrome://new-tab-page")
}

fn active_url(state: &BrowserState) -> Option<&str> {
    let id = state.active.as_ref()?;
    let tab = state.tabs.iter().find(|tab| &tab.id == id)?;
    (!blank_url(&tab.url)).then_some(tab.url.as_str())
}

pub(super) fn address_url(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let host = input.split('/').next().unwrap_or("");
    let bare = host.split(':').next().unwrap_or("");
    if matches!(bare, "localhost" | "127.0.0.1") || host.starts_with('[') {
        return Some(format!("http://{input}"));
    }
    if let Some((scheme, _)) = input.split_once(':')
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        && !scheme.contains('.')
    {
        return Some(input.to_owned());
    }
    if !input.contains(char::is_whitespace)
        && bare.rsplit_once('.').is_some_and(|(_, suffix)| {
            suffix.len() >= 2 && suffix.bytes().all(|b| b.is_ascii_alphabetic())
        })
    {
        return Some(format!("https://{input}"));
    }
    let mut query = String::new();
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            query.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(query, "%{byte:02X}");
        }
    }
    Some(format!("https://www.google.com/search?q={query}"))
}
