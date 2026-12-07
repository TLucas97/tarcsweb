use crate::i18n::{tr, trf};
use crate::{
    dock::led::{Led, LedPattern},
    live_frame::input::{is_paste, key_input, modifiers},
    protocol::{
        BrowserButton, BrowserChoice, BrowserClientMessage as Command,
        BrowserClientMessageFeedbackAction as FeedbackAction,
        BrowserClientMessageKeyKind as KeyKind, BrowserClientMessageMouseKind as MouseKind,
        BrowserFeedback, BrowserRecording, BrowserServerMessage as Event,
        BrowserServerMessageCursorKind, BrowserState, BrowserStatus, BrowserTool, ClientMessage,
        CursorShape, Upload,
    },
    shell::Desktop,
    state::ConnectionState,
    theme::focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
};
use async_channel::{Receiver, Sender};
use gpui::{
    AppContext, Bounds, ClickEvent, Context, CursorStyle, Entity, FocusHandle, Focusable,
    FontWeight, Image, ImageFormat, InteractiveElement, IntoElement, Keystroke, Modifiers,
    MouseButton, ObjectFit, ParentElement, Pixels, Point, Render, RenderImage, Role, SharedString,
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
    cell::{Cell, RefCell},
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tungstenite::{Error, Message, WebSocket, client::IntoClientRequest};

type Frame = Arc<RenderImage>;
const MAX_CAPTURES: usize = 9;

#[derive(Default)]
pub(super) struct CaptureTray {
    owner: Option<String>,
    issued: u64,
    loading: usize,
    items: Vec<Capture>,
}

struct Capture {
    id: u64,
    upload: Upload,
    preview: Frame,
    details: String,
    marked: bool,
}

impl CaptureTray {
    fn release_owner_if_empty(&mut self) {
        if self.items.is_empty() && self.loading == 0 {
            self.owner = None;
        }
    }
}

#[derive(Default)]
struct Update {
    linked: Option<bool>,
    state: Option<BrowserState>,
    meta: Option<(f64, f64)>,
    frame: Option<Frame>,
    recordings: Option<Vec<BrowserRecording>>,
    feedback: Option<Result<BrowserFeedback, String>>,
    cursor: Option<AgentPointer>,
}

#[derive(Clone)]
struct AgentPointer {
    x: f64,
    y: f64,
    shape: CursorShape,
    seen: Instant,
    entered: Instant,
    from: Option<(f64, f64)>,
    press: Option<(f64, f64, Instant)>,
}

impl AgentPointer {
    fn position(&self) -> (f64, f64) {
        if let Some((x, y)) = self.from {
            let t = crate::dock::css_out((self.seen.elapsed().as_secs_f32() / 0.2).min(1.));
            (x + (self.x - x) * f64::from(t), y + (self.y - y) * f64::from(t))
        } else {
            (self.x, self.y)
        }
    }

    fn overlay(self, meta: (f64, f64), accent: gpui::Hsla, animate: bool) -> impl IntoElement {
        canvas(|_, _, _| (), move |bounds, _, window, _| {
            let age = self.seen.elapsed().as_secs_f32();
            let enter = self.entered.elapsed().as_secs_f32();
            let opacity = if !animate {
                if age < 1.5 { 1. } else { 0. }
            } else {
                (enter / 0.12).min(1.) * (1. - ((age - 1.5) / 0.3).clamp(0., 1.))
            };
            if age >= 1.8 || meta.0 <= 0. || meta.1 <= 0.
                || !window.is_visible() || !bounds.intersects(&window.content_mask().bounds)
            {
                return;
            }
            let width = f64::from(bounds.size.width);
            let height = f64::from(bounds.size.height);
            let scale = (width / meta.0).min(height / meta.1);
            let map = |x, y| {
                bounds.origin + point(
                    px(((width - meta.0 * scale) * 0.5 + x * scale) as f32),
                    px(((height - meta.1 * scale) * 0.5 + y * scale) as f32),
                )
            };
            if let Some((x, y, start)) = self.press {
                let t = (start.elapsed().as_secs_f32() / if animate { 0.45 } else { 0.3 }).min(1.);
                if t < 1. {
                    let radius = px(14. * if animate { 0.9 + crate::dock::css_out(t) } else { 1. });
                    let ring = gpui::Bounds::new(map(x, y) - point(radius, radius), gpui::size(radius * 2., radius * 2.));
                    window.paint_quad(gpui::quad(
                        ring, radius, accent.opacity(0.16 * (1. - t)), px(2.),
                        accent.opacity(0.7 * (1. - t)), gpui::BorderStyle::Solid,
                    ));
                    window.request_animation_frame();
                }
            }
            let (x, y) = if animate { self.position() } else { (self.x, self.y) };
            let at = map(x, y);
            let ink = gpui::Hsla::from(gpui::rgb(0x1e1d1a)).opacity(opacity);
            let white = gpui::white().opacity(opacity);
            let shape: &[(f32, f32)] = match self.shape {
                CursorShape::Hand => &[(0., 0.), (2.5, 0.), (2.5, 7.), (5., 6.), (8., 7.), (10., 9.), (10., 14.), (7., 18.), (2., 18.), (-4., 11.), (-3., 9.), (0., 11.)],
                CursorShape::Text => &[(-3., -7.), (0., -6.), (3., -7.), (0., -6.), (0., 6.), (-3., 7.), (0., 6.), (3., 7.)],
                _ => &[(0., 0.), (0., 14.6), (3.7, 11.1), (6.2, 16.9), (8.8, 15.8), (6.3, 10.1), (11.5, 10.1)],
            };
            let text = matches!(self.shape, CursorShape::Text);
            for (mut path, color) in [
                (if text { gpui::PathBuilder::stroke(px(3.2)) } else { gpui::PathBuilder::fill() }, if text { ink } else { white }),
                (gpui::PathBuilder::stroke(px(if text { 1.4 } else { 1.2 })), if text { white } else { ink }),
            ] {
                let (x, y) = shape[0];
                path.move_to(at + point(px(x), px(y)));
                for &(x, y) in &shape[1..] {
                    path.line_to(at + point(px(x), px(y)));
                }
                if !text {
                    path.close();
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
            let dot = gpui::Bounds::new(at + point(px(if text { 5. } else { 12. }), px(if text { 6. } else { 13. })),
                gpui::size(px(8.), px(8.)));
            window.paint_quad(gpui::quad(dot, px(4.), accent.opacity(opacity), px(1.), white, gpui::BorderStyle::Solid));
            if animate && (enter < 0.12 || self.from.is_some() && age < 0.2 || age >= 1.5) {
                window.request_animation_frame();
            }
        }).absolute().inset_0()
    }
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
                    let mut active_tab = None;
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
                                        let changed_tab = active_tab != state.active;
                                        active_tab.clone_from(&state.active);
                                        publish(&|update| {
                                            if changed_tab {
                                                update.cursor = None;
                                            }
                                            update.state = Some(state.clone());
                                        })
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
                                    Ok(Event::Cursor { kind, x, y, shape })
                                        if active_tab.is_some() && x.is_finite() && y.is_finite() =>
                                    {
                                        publish(&|update| {
                                            let seen = Instant::now();
                                            let press = if matches!(kind, BrowserServerMessageCursorKind::Down) {
                                                Some((x, y, seen))
                                            } else {
                                                update.cursor.as_ref().and_then(|cursor| cursor.press)
                                            };
                                            let entered = update.cursor.as_ref().map_or(seen, |prior| prior.entered);
                                            update.cursor = Some(AgentPointer {
                                                x, y, shape: shape.clone(), seen, entered, from: None, press,
                                            });
                                        });
                                    }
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
    panel_focus: FocusHandle,
    focus: FocusHandle,
    state: Option<BrowserState>,
    frame: Option<Frame>,
    first_frame: Option<Instant>,
    agent_pointer: Option<AgentPointer>,
    cursor_idle: Option<Task<()>>,
    meta: (f64, f64),
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    size: Rc<Cell<(u32, u32, u32)>>,
    linked: bool,
    watch_only: bool,
    took_over: bool,
    clicked: usize,
    recordings: Vec<BrowserRecording>,
    recordings_loaded: bool,
    recording_notice_dismissed: Option<String>,
    library: bool,
    dismissed_setup_step: Option<usize>,
    picking: bool,
    captures: Rc<RefCell<CaptureTray>>,
    capture_owner: Option<u64>,
    feedback: Option<String>,
    // A page a card asked for before Chrome was live; opened in a new tab once it is.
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
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search or enter address")));
        let captures = self.panel_ui.browser_captures.clone();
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
                view.captures.borrow_mut().release_owner_if_empty();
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
                panel_focus: cx.focus_handle(),
                focus: cx.focus_handle(),
                state: None,
                frame: None,
                first_frame: None,
                agent_pointer: None,
                cursor_idle: None,
                meta: (0., 0.),
                bounds: Rc::new(Cell::new(None)),
                size: Rc::new(Cell::new((0, 0, 0))),
                linked: false,
                watch_only,
                took_over: false,
                clicked: 1,
                recordings: Vec::new(),
                recordings_loaded: watch_only,
                recording_notice_dismissed: None,
                library: false,
                dismissed_setup_step: None,
                picking: false,
                captures,
                capture_owner: None,
                feedback: None,
            }
        });
        self.panel_ui.browser = Some(view);
        self.panel_ui.browser_full = false;
        self.panel_ui.expanded = false;
        cx.notify();
    }

    pub(crate) fn browser_open(&self) -> bool {
        self.panel_ui.browser.is_some()
    }

    pub(crate) fn render_browser(&self) -> Option<gpui::AnyElement> {
        if self.panel_ui.browser_full {
            return None;
        }
        self.panel_ui
            .browser
            .clone()
            .map(IntoElement::into_any_element)
    }

    pub(crate) fn open_browser_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.panel_ui.browser.clone().filter(|_| !self.panel_ui.browser_full) else {
            return;
        };
        let body = view.clone();
        let desktop = cx.weak_entity();
        let overlay = FocusOverlay::new(tr("Browser"), self.palette, FocusMode::Fill, move |_, _, _| {
            body.clone()
        })
        .actions({
            let p = self.palette;
            move |_, cx| {
                view.read(cx);
                view.update(cx, |view, cx| view.power_controls(p, cx))
            }
        })
        .on_close(move |_, cx| {
            let _ = desktop.update(cx, |app, cx| {
                app.panel_ui.browser_full = false;
                cx.notify();
            });
        });
        self.panel_ui.browser_full = true;
        open_focus(overlay, window, cx);
        cx.notify();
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
        if let Some(result) = update.feedback
            && let Some(id) = self.capture_owner.take()
        {
            match result {
                Err(error) => {
                    self.captures.borrow_mut().release_owner_if_empty();
                    self.feedback = Some(error);
                }
                Ok(item) => self.load_capture(item, id, window, cx),
            }
        }
        if let Some(linked) = update.linked {
            self.linked = linked;
            if linked {
                self.size.set((0, 0, 0));
            } else {
                self.state = None;
                self.agent_pointer = None;
                self.cursor_idle = None;
                self.recordings_loaded = false;
                if self.capture_owner.take().is_some() {
                    self.captures.borrow_mut().release_owner_if_empty();
                    self.feedback = Some(tr("The screenshot could not be loaded.").into());
                }
            }
        }
        if let Some(recordings) = update.recordings {
            self.recordings = recordings;
            self.recordings_loaded = true;
        }
        if let Some(meta) = update.meta {
            self.meta = meta;
        }
        if let Some(state) = update.state {
            if self.state.as_ref().and_then(|previous| previous.active.as_ref()) != state.active.as_ref()
                || state.status != BrowserStatus::Live
            {
                self.agent_pointer = None;
                self.cursor_idle = None;
            }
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
        }
        if let Some(mut cursor) = update.cursor.filter(|_| self.live()) {
            if let Some(previous) = self.agent_pointer.as_ref().filter(|previous| previous.seen.elapsed().as_secs_f32() < 1.8) {
                cursor.entered = previous.entered;
                cursor.from = Some(previous.position());
                cursor.press = cursor.press.or(previous.press);
            }
            self.agent_pointer = Some(cursor);
            self.cursor_idle = Some(cx.spawn_in(window, async |view, cx| {
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                let _ = view.update_in(cx, |_, _, cx| cx.notify());
            }));
        }
        if let Some(frame) = update.frame {
            if let Some(old) = self.frame.replace(frame) {
                cx.drop_image(old, Some(window));
            } else {
                self.first_frame = Some(Instant::now());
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
            self.first_frame = None;
        }
        cx.notify();
    }

    fn load_capture(
        &mut self,
        item: BrowserFeedback,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let web_port = self.endpoint.1;
        let captures = self.captures.clone();
        let desktop = self.desktop.clone();
        captures.borrow_mut().loading += 1;
        let svg = cx.svg_renderer();
        let read = cx.background_spawn(async move {
            let bytes = crate::server::read_browser_capture(web_port, &item.src)
                .ok_or_else(|| tr("The screenshot could not be loaded.").to_owned())?;
            let (upload, preview) = Desktop::prepare_browser_capture(bytes, id, &item.name, &svg)?;
            Ok(Capture { id, upload, preview, details: item.text, marked: false })
        });
        cx.spawn_in(window, async move |view, cx| {
            let result: Result<Capture, String> = read.await;
            let error = {
                let mut tray = captures.borrow_mut();
                tray.loading -= 1;
                match result {
                    Ok(item) => {
                        let index = tray.items.partition_point(|other| other.id < item.id);
                        tray.items.insert(index, item);
                        None
                    }
                    Err(error) => Some(error),
                }
            };
            if view.update_in(cx, |view, _, cx| {
                if error.is_some() { view.feedback = error; }
                cx.notify();
            }).is_err() {
                let _ = desktop.update(cx, |_, cx| cx.notify());
            }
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
        let Some(session) = app.store.current.as_ref().filter(|_| app.can_write()) else { return };
        let mut tray = self.captures.borrow_mut();
        if tray.items.len() + tray.loading >= MAX_CAPTURES {
            self.feedback = Some(tr("The tray is full. Attach or remove captures first.").into());
        } else if (tray.loading > 0 || !tray.items.is_empty()) && tray.owner.as_ref() != Some(session) {
            self.feedback = Some(tr("Attach or clear the captures before starting another tray.").into());
        } else {
            tray.owner = Some(session.clone());
            tray.issued += 1;
            self.capture_owner = Some(tray.issued);
            self.feedback = None;
            self.socket.send(Command::Feedback { action, x: point.map(|p| p.0), y: point.map(|p| p.1) });
        }
        cx.notify();
    }

    fn render_capture_tray(&self, app: &Desktop, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        let tray = self.captures.borrow();
        let owner = tray.owner.as_ref()?;
        if tray.items.is_empty() {
            return None;
        }
        let p = app.palette;
        let owner_name = app.store.roster.iter().find(|session| &session.id == owner)
            .map(|session| session.name.as_str());
        let busy = tray.loading > 0 || self.capture_owner.is_some();
        let count = tray.items.len();
        Some(div().id("browser-captures").role(Role::Group).aria_label(tr("Captures"))
            .flex().flex_col().flex_none().gap(px(6.)).mt(px(8.)).px(px(12.)).py(px(8.))
            .border_1().border_color(p.line).rounded(px(10.)).bg(p.surface).text_size(px(12.))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().flex_none().font_weight(FontWeight::MEDIUM)
                    .child(trf(if count == 1 { "{n} capture" } else { "{n} captures" }, &[("n", &count)])))
                .child(div().flex_1().min_w_0().truncate().text_color(p.muted)
                    .child(owner_name.map_or_else(|| tr("Session closed").into(), |name| trf("for {name}", &[("name", &name)]))))
                .child(Button::new("browser-clear-captures").ghost().xsmall().label(tr("Clear")).disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        let mut tray = view.captures.borrow_mut();
                        for item in tray.items.drain(..) {
                            cx.drop_image(item.preview, Some(window));
                        }
                        tray.release_owner_if_empty();
                        view.feedback = None;
                        cx.notify();
                    }))))
            .child(div().flex().items_end().gap(px(8.))
                .child(div().id("browser-capture-tiles").min_w_0().max_h(px(96.)).flex_1().pt(px(6.)).pr(px(6.))
                    .flex().flex_wrap().gap(px(8.)).overflow_y_scroll()
                    .children(tray.items.iter().enumerate().map(|(index, item)| {
                        let id = item.id;
                        div().relative().flex_none().w(px(48.)).h(px(36.))
                            .child(Button::new(("edit-capture", index)).ghost().p(px(0.)).size_full().rounded(px(6.))
                                .border_1().border_color(p.line)
                                .accessibility_label(trf("Annotate capture {n}", &[("n", &(index + 1))])).tooltip(tr("Annotate capture"))
                                .child(div().relative().size_full().rounded(px(6.)).overflow_hidden()
                                    .child(img(item.preview.clone()).size_full().object_fit(ObjectFit::Contain))
                                    .when(item.marked, |tile| tile.child(div().absolute().right(px(3.)).bottom(px(3.))
                                        .size(px(7.)).rounded_full().bg(p.red)))
                                    .child(div().absolute().left(px(2.)).top(px(2.)).px(px(3.)).rounded(px(4.))
                                        .bg(p.surface).text_color(p.ink).text_size(px(10.)).child((index + 1).to_string())))
                                .on_click(cx.listener(move |view, _, window, cx| view.edit_capture(id, window, cx))))
                            .child(div().absolute().top(px(-5.)).right(px(-5.))
                                .child(Button::new(("remove-capture", index)).ghost().size(px(18.)).p(px(0.))
                                    .rounded_full().bg(p.surface).border_1().border_color(p.line).icon(IconName::Close)
                                    .tooltip(tr("Remove capture")).accessibility_label(trf("Remove capture {n}", &[("n", &(index + 1))]))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        let mut tray = view.captures.borrow_mut();
                                        if let Some(index) = tray.items.iter().position(|item| item.id == id) {
                                            cx.drop_image(tray.items.remove(index).preview, Some(window));
                                        }
                                        if view.capture_owner.is_none() {
                                            tray.release_owner_if_empty();
                                        }
                                        view.feedback = None;
                                        cx.notify();
                                    }))))
                    })))
                .child(Button::new("browser-attach-captures").primary().small().h(px(28.)).label(tr("Attach"))
                    .disabled(busy || owner_name.is_none() || !app.can_write() || self.watch_only)
                    .on_click(cx.listener(|view, _, window, cx| view.attach_captures(window, cx)))))
            .into_any_element())
    }

    fn edit_capture(&self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let tray = self.captures.borrow();
        let Some(item) = tray.items.iter().find(|item| item.id == id) else { return };
        let view = cx.weak_entity();
        let _ = self.desktop.update(cx, |app, cx| app.open_capture_annotator(&item.upload, move |upload, preview, window, cx| {
            view.update(cx, |view, cx| {
                let mut tray = view.captures.borrow_mut();
                let Some(item) = tray.items.iter_mut().find(|item| item.id == id) else { return false };
                item.upload = upload;
                item.marked = true;
                cx.drop_image(std::mem::replace(&mut item.preview, preview), Some(window));
                cx.notify();
                true
            }).unwrap_or(false)
        }, window, cx));
    }

    fn attach_captures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut tray = self.captures.borrow_mut();
        let Some(owner) = tray.owner.clone().filter(|_| tray.loading == 0 && self.capture_owner.is_none()
            && !tray.items.is_empty()) else { return };
        let mut details = String::from("Browser feedback\n");
        for item in &tray.items {
            use std::fmt::Write as _;
            let _ = writeln!(details, "\n[{}]\n{}", item.upload.name, item.details);
        }
        let images = tray.items.iter().map(|item| (item.upload.clone(), item.preview.clone()));
        let result = self.desktop.update(cx, |app, cx| app.attach_browser_captures(&owner, images, details, window, cx));
        match result {
            Ok(Ok(())) => {
                tray.items.clear();
                tray.owner = None;
                self.feedback = None;
                if self.desktop.upgrade().is_some_and(|app| app.read(cx).panel_ui.browser_full) {
                    close_focus(window, cx);
                }
            }
            Ok(Err(error)) => self.feedback = Some(error.into()),
            Err(_) => self.feedback = Some(tr("The captures could not be added to their session.").into()),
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

    fn power_controls(&self, p: crate::theme::Palette, cx: &Context<Self>) -> gpui::Div {
        let recording = self.state.as_ref().and_then(|state| state.rec.as_ref());
        let record = if let Some(rec) = recording {
            let saving = rec.saving == Some(true);
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0., |time| time.as_secs_f64() * 1000.) - rec.since;
            let label = if saving { tr("Saving…").to_owned() } else { recording_clock(since) };
            if !saving {
                crate::display_time::elapsed(rec.since, rec.since + since, 1000.);
            }
            Button::new("browser-record")
                .ghost().xsmall().h(px(22.)).px(px(9.)).rounded_full()
                .border_1().border_color(p.line2)
                .accessibility_label(if saving { tr("Saving the recording") } else { tr("Stop recording") })
                .tooltip(if saving { tr("Saving the recording") } else { tr("Stop recording") })
                .disabled(saving || !self.live())
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().size(px(7.)).rounded_full().bg(if saving { p.faint } else { p.red }))
                    .child(label))
                .on_click(cx.listener(|view, _, _, _| view.socket.send(Command::Record { on: false })))
        } else {
            self.button(
                "browser-record", IconName::CircleDot, tr("Record a video of this tab"),
                !self.live(), Command::Record { on: true }, cx,
            )
        };
        let running = self.state.as_ref().is_some_and(|state| {
            matches!(state.status, BrowserStatus::Live | BrowserStatus::Starting)
        });
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(record)
            .child(self.button(
                "browser-power",
                IconName::Power,
                if running { tr("Stop the browser") } else { tr("Start the browser") },
                !self.linked || self.watch_only,
                if running { Command::Stop } else { Command::Start },
                cx,
            ))
    }

    fn recording_notice(&self, p: crate::theme::Palette, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let state = self.state.as_ref().filter(|state| state.rec.is_none())?;
        let error = state.rec_error.as_deref();
        let saved = state.saved.as_ref();
        let key = error.or_else(|| saved.map(|video| video.path.as_str()))?;
        if self.recording_notice_dismissed.as_deref() == Some(key) {
            return None;
        }
        let label = error.map(|error| trf("Recording failed: {error}", &[("error", &error)]))
            .or_else(|| saved.map(|video| trf("Recording saved · {duration}", &[("duration", &recording_clock(video.ms))])))?;
        let key = key.to_owned();
        Some(div().id("browser-recording-notice")
            .role(Role::Status)
            .flex().items_center().gap(px(8.)).px(px(12.)).pb(px(8.))
            .text_color(if error.is_some() { p.red } else { p.muted })
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(Button::new("browser-recording-dismiss")
                .ghost().xsmall().icon(IconName::Close).accessibility_label(tr("Dismiss"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.recording_notice_dismissed = Some(key.clone());
                    cx.notify();
                }))))
    }

    fn claude_setup(
        &self, p: crate::theme::Palette, viewport: Pixels, cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let state = self.state.as_ref().filter(|state| {
            !self.watch_only && self.linked && !state.unavailable.contains_key(&BrowserTool::Claude)
        })?;
        let setup = state.claude.as_ref()?;
        let steps = [
            (tr("Add the Claude extension"), setup.extension),
            (tr("Connect Claude Code"), setup.host),
            (tr("Sign in"), setup.signed_in),
        ];
        let step = steps.iter().position(|(_, done)| !done)?;
        let dismissed = self.dismissed_setup_step == Some(step);
        let action = if state.setup_window {
            self.button("browser-setup-close", IconName::Close, tr("Close the setup window"), false,
                Command::SetupWindow { open: false }, cx).label(tr("Close the setup window"))
        } else if setup.desktop && step != 1 {
            self.button("browser-setup-open", IconName::ExternalLink, tr("Open setup window"), false,
                Command::SetupWindow { open: true }, cx).label(tr("Open setup window"))
        } else if step == 1 {
            self.button("browser-setup-check", IconName::RotateCw, tr("Check again"), false,
                Command::ClaudeCheck, cx).label(tr("Check again"))
        } else {
            let (label, url) = if step == 0 {
                (tr("Open Web Store"), "https://chromewebstore.google.com/detail/claude/fcoeoabgfenejglbffodgkkbkcdhcgfn")
            } else {
                (tr("Open sign-in"), "chrome-extension://fcoeoabgfenejglbffodgkkbkcdhcgfn/sidepanel.html")
            };
            self.button("browser-setup-tab", IconName::ExternalLink, label, !self.live(),
                Command::TabOpen { url: url.into() }, cx).label(label)
        }
        .w_auto().px(px(10.)).h(px(28.));

        Some(div().id("browser-claude-setup").role(Role::Group)
            .aria_label(tr("Set up Claude in Chrome"))
            .flex().flex_col().flex_none()
            .max_h(viewport * 0.5).overflow_y_scroll()
            .mx(px(8.)).mb(px(8.)).px(px(10.)).py(px(8.))
            .border_1().border_color(p.line).rounded(px(8.))
            .child(div().flex().items_center().justify_between().gap(px(8.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(tr("Set up Claude in Chrome")))
                .child(Button::new("browser-setup-toggle").ghost().xsmall()
                    .icon(if dismissed { IconName::ChevronDown } else { IconName::Close })
                    .accessibility_label(if dismissed { tr("Show setup") } else { tr("Dismiss setup") })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.dismissed_setup_step = (!dismissed).then_some(step);
                        cx.notify();
                    }))))
            .when(!dismissed, |card| {
                card.children(steps.into_iter().enumerate().map(|(index, (label, done))| {
                    let current = index == step;
                    div().flex().items_center().gap(px(10.)).p(px(6.)).rounded(px(7.))
                        .when(current, |row| row.bg(p.soft).text_color(p.ink))
                        .child(div().size(px(20.)).flex_none().rounded_full().border_1()
                            .border_color(if current { p.accent } else { p.line })
                            .text_color(if current { p.accent_text } else { p.faint })
                            .when(current, |circle| circle.bg(p.selection))
                            .flex().items_center().justify_center()
                            .text_size(px(11.))
                            .child(if done { "✓".into() } else { (index + 1).to_string() }))
                        .child(label)
                }))
                .child(div().flex().justify_end().child(action))
                .children(state.setup_error.as_deref().filter(|_| !state.setup_window).map(|error| {
                    div().id("browser-setup-error").role(Role::Alert).text_color(p.red).child(error.to_owned())
                }))
            }))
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
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl BrowserView {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
            Some(BrowserChoice::Background) => tr("Background##browser"),
            Some(BrowserChoice::Chrome) => tr("My Chrome"),
            _ => tr("Ask first"),
        };
        let setting = self.desktop.clone();
        let can_write = app.can_write() && !self.watch_only;
        let state = self.state.as_ref();
        let live = self.live();
        let animate = !app.lite_mode() && !cx.reduce_motion() && window.is_visible();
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
            .aria_label(tr("Type into the page"))
            .when(self.picking, |stage| stage.cursor(CursorStyle::Crosshair))
            .capture_key_down(cx.listener(move |view, event: &gpui::KeyDownEvent, _, cx| {
                if full && event.keystroke.key == "escape" && !view.live() {
                    return;
                }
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
        if let Some(frame) = self.frame.as_ref().filter(|_| live) {
            let age = self.first_frame.map_or(1., |start| start.elapsed().as_secs_f32() / 0.15);
            let opacity = if animate && age < 1. {
                window.request_animation_frame();
                crate::dock::css_out(age)
            } else {
                1.
            };
            stage = stage.child(
                div().size_full().opacity(opacity)
                    .child(img(frame.clone()).size_full().object_fit(ObjectFit::Contain)),
            ).children(self.agent_pointer.clone().map(|cursor| cursor.overlay(self.meta, p.accent, animate)));
        } else {
            let failed = state.is_some_and(|state| state.status == BrowserStatus::Error);
            let stopped = self.watch_only || state.is_some_and(|state| state.status == BrowserStatus::Stopped && state.held);
            let setup_window = state.is_some_and(|state| state.setup_window);
            let message = match state.map(|state| &state.status) {
                _ if setup_window => tr("Setup window open"),
                _ if stopped => tr("The browser is stopped"),
                _ if !self.linked => tr("Connecting…"),
                Some(BrowserStatus::Starting | BrowserStatus::Stopped) => tr("Starting Chrome…"),
                Some(BrowserStatus::Error) => tr("Chrome could not start"),
                _ => tr("Loading…"),
            };
            let error = state.and_then(|state| state.error.clone());
            stage = stage.child(
                div()
                    .id("browser-status")
                    .role(Role::Status)
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(24.))
                    .items_center()
                    .justify_center()
                    .text_center()
                    .text_color(p.muted)
                    .children((!setup_window && !failed && !stopped).then(|| {
                        Led::new("browser-wait-led", LedPattern::Calm, p.accent, p.line, animate).in_slot(10.)
                    }))
                    .child(
                        div().when(failed || stopped, |title| {
                            title.text_size(px(15.)).text_color(p.ink).font_weight(FontWeight::SEMIBOLD)
                        }).child(message),
                    )
                    .children(error.map(|error| div().max_w(px(440.)).child(error)))
                    .when(
                        !setup_window && (failed || stopped),
                        |status| {
                            status.child(
                                Button::new("browser-retry").cursor_pointer()
                                    .primary()
                                    .label(if failed { tr("Try again") } else { tr("Start") })
                                    .disabled(!self.linked || self.watch_only)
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
                    .child(tr("Claude is using this tab"))
                    .child(
                        Button::new("browser-take-over").cursor_pointer()
                            .ghost()
                            .small()
                            .label(tr("Take over"))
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
                .child(div().font_weight(FontWeight::SEMIBOLD).child(tr("Recordings")))
                .when(!self.recordings_loaded || self.recordings.is_empty(), |list| {
                    list.child(div().text_color(p.muted).child(if self.recordings_loaded {
                        tr("No recordings yet")
                    } else {
                        tr("Loading…")
                    }))
                })
                .children(self.recordings.iter().map(|recording| {
                    let title = recording
                        .title
                        .as_ref()
                        .and_then(|title| title.as_deref())
                        .unwrap_or(tr("Browser recording"));
                    let url = web_url
                        .as_ref()
                        .map(|base| format!("{base}{}", recording.src));
                    Button::new(SharedString::from(recording.path.clone())).cursor_pointer()
                        .ghost()
                        .label(format!("{title} · {}", recording_clock(recording.ms)))
                        .icon(crate::dock::chrome_icon(IconName::Film))
                        .disabled(url.is_none())
                        .on_click(move |_, _, cx| {
                            if let Some(url) = &url {
                                cx.open_url(url);
                            }
                        })
                }));
            stage = stage.child(list);
        } else if self.picking || self.feedback.is_some() || self.capture_owner.is_some() || self.captures.borrow().loading > 0 {
            let text = if self.picking {
                tr("Click an element to capture it.")
            } else if self.capture_owner.is_some() || self.captures.borrow().loading > 0 {
                tr("Capturing…")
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
                tr("Back"),
                !live || !state.is_some_and(|state| state.can_back),
                Command::Back,
                cx,
            ))
            .child(self.button(
                "browser-forward",
                IconName::ChevronRight,
                tr("Forward"),
                !live || !state.is_some_and(|state| state.can_forward),
                Command::Forward,
                cx,
            ))
            .child(self.button(
                "browser-reload",
                IconName::RotateCw,
                tr("Reload"),
                !live,
                Command::Reload,
                cx,
            ).when(state.is_some_and(|state| state.loading), |reload| reload.text_color(p.accent_text)))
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
                    .accessibility_label(tr("Pick elements"))
                    .tooltip(tr("Capture an element"))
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
                    .accessibility_label(tr("Screenshot the page"))
                    .tooltip(tr("Capture the whole page"))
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
                    .accessibility_label(tr("Test this app with Claude"))
                    .tooltip(tr("Test this app with Claude"))
                    .dropdown_menu(move |menu, _, cx| {
                        let enabled = qa_desktop.upgrade().is_some_and(|app| {
                            let app = app.read(cx);
                            app.can_write()
                                && app
                                    .store
                                    .selected()
                                    .is_some_and(|session| session.caps.slash)
                        });
                        let mut menu = menu.label(tr("Fills in the composer"));
                        for (label, command) in [
                            (tr("Learn this app"), "/tarcsweb:learn-app"),
                            (tr("Validate PR"), "/tarcsweb:validate-pr"),
                        ] {
                            let desktop = qa_desktop.clone();
                            menu =
                                menu.item(PopupMenuItem::new(label).disabled(!enabled).on_click(
                                    move |_, window, cx| {
                                        if desktop.upgrade().is_some_and(|app| app.read(cx).panel_ui.browser_full) {
                                            close_focus(window, cx);
                                        }
                                        let _ = desktop.update(cx, |app, cx| {
                                            app.append_panel_draft(command, window, cx);
                                        });
                                    },
                                ));
                        }
                        menu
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
                            tr("New tab").to_owned()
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
                                    .accessibility_label(tr("Close browser tab"))
                                    .tooltip(tr("Close tab"))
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
                    tr("New tab"),
                    false,
                    Command::TabNew,
                    cx,
                ))
            });
        let engine = if self.watch_only
            || state.is_some_and(|state| state.status == BrowserStatus::Stopped)
        {
            tr("Stopped")
        } else {
            state
                .and_then(|state| state.engine.as_deref())
                .unwrap_or("")
        };
        let running = state.is_some_and(|state| {
            matches!(state.status, BrowserStatus::Live | BrowserStatus::Starting)
        });
        let count = self.recordings.len();
        div()
            .id("browser")
            .when(full, |panel| panel.track_focus(&self.panel_focus))
            .flex()
            .flex_col()
            .occlude()
            .relative()
            .size_full()
            .overflow_hidden()
            .when(!full, |panel| panel.rounded(px(12.)).border_1().border_color(p.line))
            .bg(p.surface)
            .text_color(p.muted)
            .text_size(px(13.))
            .capture_key_down(cx.listener(move |view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape"
                    || view.focus.is_focused(window) && (!full || view.live()) && !view.library && !view.picking
                {
                    return;
                }
                if view.address.read(cx).focus_handle(cx).is_focused(window) {
                    if let Some(url) = view.state.as_ref().and_then(active_url) {
                        view.address.update(cx, |address, cx| {
                            address.set_value(url.to_owned(), window, cx)
                        });
                    }
                    if full {
                        view.panel_focus.focus(window, cx);
                    } else {
                        window.blur(cx);
                    }
                } else if view.library || view.picking {
                    view.library = false;
                    view.picking = false;
                    cx.notify();
                } else if full {
                    return;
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
                    .when(!full, |header| header.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .text_size(px(16.))
                            .child(tr("Browser")),
                    ))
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
                            .accessibility_label(trf(
                                "Browser for this session's agents: {name}", &[("name", &choice_name)],
                            ))
                            .disabled(session_id.is_none())
                            .dropdown_menu(move |menu, _, _| {
                                [
                                    (None, tr("Ask first")),
                                    (Some(BrowserChoice::Background), tr("Background##browser")),
                                    (Some(BrowserChoice::Chrome), tr("My Chrome")),
                                ]
                                .into_iter()
                                .fold(
                                    menu.label(tr("Where this session's agents browse")),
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
                                        tr("Recordings").into()
                                    } else {
                                        trf("Recordings ({n})", &[("n", &count)])
                                    })
                                    .tooltip(tr("Recordings"))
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
                    .when(!full, |header| header.child(self.power_controls(p, cx)))
                    .when(!full, |header| header.child(
                        Button::new("browser-full").cursor_pointer()
                            .small()
                            .ghost()
                            .size(px(26.))
                            .icon(IconName::Maximize)
                            .accessibility_label(tr("Full screen"))
                            .tooltip(tr("Full screen"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                let _ = view.desktop.update(cx, |app, cx| {
                                    app.open_browser_focus(window, cx);
                                });
                            })),
                    ))
                    .when(!full, |header| header.child(
                        Button::new("browser-close").cursor_pointer()
                            .ghost()
                            .small()
                            .size(px(26.))
                            .icon(IconName::Minus)
                            .accessibility_label(tr("Collapse browser"))
                            .tooltip(tr("Collapse"))
                            .on_click(cx.listener(|view, _, _, cx| view.collapse(cx))),
                    )),
            )
            // A stopped browser has no page to drive, so its address and tab rows stay hidden.
            .when(running, |browser| browser.child(toolbar).child(tabs))
            .children(self.recording_notice(p, cx))
            .children(self.claude_setup(p, viewport.height, cx))
            .child(stage)
            .children(self.render_capture_tray(app, cx).filter(|_| !self.picking && !self.library))
    }
}

fn recording_clock(ms: f64) -> String {
    let seconds = (ms / 1000.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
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
