use crate::i18n::{tr, trf};
use crate::{
    dock::led::{Led, LedPattern},
    live_frame::input::{is_paste, key_input, modifiers},
    protocol::{
        BrowserButton, BrowserChoice, BrowserClientMessage as Command,
        BrowserClientMessageFeedback as FeedbackMessage,
        BrowserClientMessageFeedbackCase1Action as AreaAction,
        BrowserClientMessageFeedbackCase2Action as MarksAction,
        BrowserClientMessageFeedbackCase3Action as FeedbackAction,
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
    point, prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::ScrollableElement as _,
};
use gpui_kit_assets::IconName;
use std::{
    cell::{Cell, RefCell},
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tungstenite::{Bytes, Error, Message, WebSocket, client::IntoClientRequest};

#[cfg(target_os = "linux")]
mod surface;

type Frame = Arc<RenderImage>;
const MAX_CAPTURES: usize = 9;

#[derive(Default)]
pub(super) struct CaptureTray {
    owner: Option<String>,
    issued: u64,
    loading: usize,
    items: Vec<Capture>,
    // The dock's note, kept with the marks while the panel is closed.
    note: String,
}

struct Capture {
    id: u64,
    // The server's feedback id, which numbers this mark's pin in the page.
    mark: String,
    label: String,
    upload: Upload,
    preview: Frame,
    details: String,
    marked: bool,
    // What the user wants changed on this element; sent next to its details.
    comment: Option<Entity<TextareaState>>,
}

impl CaptureTray {
    fn release_owner_if_empty(&mut self) {
        if self.items.is_empty() && self.loading == 0 {
            self.owner = None;
            self.note.clear();
        }
    }
}

// The tray's mark ids in order; the page pins them in `color` (the panel's accent).
fn marks(ids: Vec<String>, color: Option<String>) -> Command {
    Command::Feedback(FeedbackMessage::Case2 { action: MarksAction::Marks, ids, color })
}

// `color` tints the page's highlight for hover and pick (the panel's accent).
fn feedback(action: FeedbackAction, point: Option<(f64, f64)>, color: Option<String>) -> Command {
    Command::Feedback(FeedbackMessage::Case3 { action, x: point.map(|p| p.0), y: point.map(|p| p.1), color })
}

fn hex(color: gpui::Hsla) -> String {
    let rgb = color.to_rgb();
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", channel(rgb.r), channel(rgb.g), channel(rgb.b))
}

// What a capture request asks the page for: an element, the whole page, or a dragged area in CSS px.
#[derive(Clone, Copy)]
enum Grab {
    Pick(f64, f64),
    Screenshot,
    Area(f64, f64, f64, f64),
}

impl Grab {
    fn command(self, color: String) -> Command {
        match self {
            Self::Pick(x, y) => feedback(FeedbackAction::Pick, Some((x, y)), Some(color)),
            Self::Screenshot => feedback(FeedbackAction::Screenshot, None, None),
            Self::Area(x, y, w, h) => Command::Feedback(FeedbackMessage::Case1 { action: AreaAction::Area, x, y, w, h }),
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
        let (frames, latest) = async_channel::bounded::<(u64, Bytes)>(1);
        let generation = Arc::new(AtomicU64::new(0));
        let decode_generation = generation.clone();
        let decode_update = update.clone();
        let decode_notify = notify.clone();
        std::thread::spawn(move || {
            while let Ok(queued) = latest.recv_blocking() {
                let (epoch, bytes) = latest.try_recv().unwrap_or(queued);
                if epoch != decode_generation.load(Ordering::Relaxed) {
                    continue;
                }
                let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    ImageFormat::Png
                } else if bytes.starts_with(b"\xff\xd8") {
                    ImageFormat::Jpeg
                } else {
                    continue;
                };
                if let Ok(frame) = Image::from_bytes(format, bytes.to_vec()).to_image_data(renderer.clone())
                    && let Ok(mut pending) = decode_update.lock()
                    && epoch == decode_generation.load(Ordering::Relaxed)
                {
                    pending.frame = Some(frame);
                    let _ = decode_notify.try_send(());
                }
            }
        });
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
                                let _ = frames.force_send((generation.load(Ordering::Relaxed), bytes));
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
                    // A closed panel still delivers what it queued last (pick off, empty marks).
                    if input.is_closed() {
                        while let Ok(command) = input.try_recv() {
                            let _ = write(&mut ws, &command);
                        }
                    }
                    let _ = ws.close(None);
                }
                publish(&|update| {
                    generation.fetch_add(1, Ordering::Relaxed);
                    update.frame = None;
                    update.linked = Some(false);
                });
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
    // Recordings sent for deletion, and whether Delete all waits for its confirm or the server.
    deleting: Vec<String>,
    clear_ask: bool,
    clearing: bool,
    // The saved recording last seen in the state, and when a new one arrived (its status shows for 8 s).
    saved_seen: Option<Option<String>>,
    saved_at: Option<Instant>,
    // The server notice on show, by its time stamp, and when it reached this panel.
    notice_shown: Option<(f64, Instant)>,
    status_timer: Option<Task<()>>,
    hovered_tab: Option<String>,
    // The blank tab whose address field already took focus.
    blank_focused: Option<String>,
    library: bool,
    dismissed_setup_step: Option<usize>,
    picking: bool,
    // The theme's accent, which colors the page's mark pins.
    accent: gpui::Hsla,
    // Area mode, and the drag's start and current point in window px.
    area: bool,
    area_drag: Option<(Point<Pixels>, Point<Pixels>)>,
    captures: Rc<RefCell<CaptureTray>>,
    marks_scroll: gpui::ScrollHandle,
    capture_owner: Option<u64>,
    feedback: Option<String>,
    // The dock's note to the agent, sent with the marks.
    message: Entity<InputState>,
    // CEF's shared-memory view; JPEG frames stay the fallback when it is absent or fails.
    #[cfg(target_os = "linux")]
    surface: Option<Entity<surface::SurfaceView>>,
    // The memfd that last failed and when, so a broken surface retries only after a pause.
    #[cfg(target_os = "linux")]
    surface_failed: Option<(String, Instant)>,
    #[cfg(target_os = "linux")]
    surface_watch: Option<gpui::Subscription>,
    // Last point sent as a pick hover, so a still pointer sends nothing.
    hovered: Cell<(i32, i32)>,
}

impl Desktop {
    pub(super) fn open_browser_panel(
        &mut self,
        watch_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_ui.browser.take().is_some() {
            if std::mem::take(&mut self.panel_ui.browser_full) {
                close_focus(window, cx);
            }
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
        let accent = self.palette.accent;
        let note = captures.borrow().note.clone();
        let message = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(tr("Anything else for the agent?"));
            input.set_value(note, window, cx);
            input
        });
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
                // Queued before the close, so the page's pick highlight clears.
                if view.picking && view.live() {
                    view.socket.send(feedback(FeedbackAction::Off, None, None));
                }
                // Agents never see the pins: they leave with the panel and come back when it reopens.
                if view.live() {
                    view.socket.send(marks(Vec::new(), None));
                }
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
                        view.focus_page(window, cx);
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
            // Enter in the note sends the marks, like the Send button.
            cx.subscribe_in(&message, window, |view, input, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => view.attach_captures(window, cx),
                    InputEvent::Change => view.captures.borrow_mut().note = input.read(cx).value().to_string(),
                    _ => {}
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
                deleting: Vec::new(),
                clear_ask: false,
                clearing: false,
                saved_seen: None,
                saved_at: None,
                notice_shown: None,
                status_timer: None,
                hovered_tab: None,
                blank_focused: None,
                library: false,
                dismissed_setup_step: None,
                picking: false,
                accent,
                area: false,
                area_drag: None,
                captures,
                marks_scroll: gpui::ScrollHandle::new(),
                capture_owner: None,
                feedback: None,
                message,
                #[cfg(target_os = "linux")]
                surface: None,
                #[cfg(target_os = "linux")]
                surface_failed: None,
                #[cfg(target_os = "linux")]
                surface_watch: None,
                hovered: Cell::new((-1, -1)),
            }
        });
        self.panel_ui.browser = Some(view);
        self.panel_ui.browser_full = false;
        self.panel_ui.expanded = false;
        // The panel has no small mode: it always opens full screen.
        self.open_browser_focus(window, cx);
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
        #[cfg(target_os = "linux")]
        {
            static BOUND: std::sync::Once = std::sync::Once::new();
            BOUND.call_once(|| surface::bind_keys(cx));
        }
        // Focus starts inside the panel so Ctrl+Shift+D works before the first click.
        let panel_focus = view.read(cx).panel_focus.clone();
        let escape = view.downgrade();
        let body = view;
        let desktop = cx.weak_entity();
        // work(): the panel draws its own bar, close button included.
        let overlay = FocusOverlay::new(tr("Browser"), self.palette, FocusMode::Fill, move |_, _, _| {
            body.clone()
        })
        .work()
        // Escape leaves picking or the recordings list first; only a plain Escape closes the panel.
        .on_cancel(move |window, cx| {
            escape.update(cx, |view, cx| {
                // Escape in a mark's comment or the note only hands the keys back, as the web's blur does.
                if view.dock_field_focused(window, cx) {
                    view.panel_focus.focus(window, cx);
                    cx.notify();
                    return false;
                }
                // The Delete all question closes first, like the web's own Escape on it.
                if view.library && view.clear_ask {
                    view.clear_ask = false;
                    cx.notify();
                    return false;
                }
                let busy = view.picking || view.library || view.area;
                view.library = false;
                view.clear_ask = false;
                view.end_area();
                if view.picking {
                    view.end_pick();
                }
                if busy {
                    view.panel_focus.focus(window, cx);
                    cx.notify();
                }
                !busy
            }).unwrap_or(true)
        })
        .on_close(move |_, cx| {
            let _ = desktop.update(cx, |app, cx| {
                app.panel_ui.browser_full = false;
                app.panel_ui.browser = None;
                cx.notify();
            });
        });
        self.panel_ui.browser_full = true;
        open_focus(overlay, window, cx);
        window.defer(cx, move |window, cx| panel_focus.focus(window, cx));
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
                self.saved_seen = None;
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
            self.deleting.retain(|path| recordings.iter().any(|recording| &recording.path == path));
            self.clearing = false;
            self.recordings = recordings;
            self.recordings_loaded = true;
        }
        if let Some(meta) = update.meta {
            self.meta = meta;
        }
        let was_live = self.live();
        if let Some(state) = update.state {
            let saved = state.saved.as_ref().map(|video| video.path.clone());
            match &self.saved_seen {
                None => self.saved_seen = Some(saved),
                Some(seen) if *seen != saved => {
                    if saved.is_some() {
                        self.saved_at = Some(Instant::now());
                        self.wake_in(FLASH, window, cx);
                    }
                    self.saved_seen = Some(saved);
                }
                _ => {}
            }
            // A notice shows once, from when it reaches this panel, unless it is already a minute old.
            if let Some(notice) = state.notice.as_ref().and_then(Option::as_ref)
                && self.notice_shown.is_none_or(|(at, _)| at != notice.at)
                && now_ms() - notice.at < 60_000.
            {
                self.notice_shown = Some((notice.at, Instant::now()));
                self.wake_in(FLASH, window, cx);
            }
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
            // A blank tab has nothing to show, so the address takes the keys once per tab.
            if self.live() {
                let blank = self.blank_tab().map(|tab| tab.id.clone());
                if blank.is_some() && blank != self.blank_focused {
                    self.address.update(cx, |address, cx| address.focus(window, cx));
                }
                self.blank_focused = blank;
            }
        }
        if self.live() && !was_live {
            self.sync_marks();
        } else if !self.live() {
            self.end_area();
        }
        #[cfg(target_os = "linux")]
        self.sync_surface(window, cx);
        // An agent taking the tab pulls focus off the surface, so keys and IME stop reaching the page.
        if self.surface_active() && self.locked() && self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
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
        // The file name carries the mark's place in this tray, matching its badge.
        let number = { let tray = captures.borrow(); (tray.items.len() + tray.loading) as u64 };
        let svg = cx.svg_renderer();
        let read = cx.background_spawn(async move {
            let bytes = crate::server::read_browser_capture(web_port, &item.src)
                .ok_or_else(|| tr("The screenshot could not be loaded.").to_owned())?;
            let (upload, preview) = Desktop::prepare_browser_capture(bytes, number, &item.name, &svg)?;
            Ok(Capture {
                id, mark: item.id, label: item.name, upload, preview, details: item.text, marked: false, comment: None,
            })
        });
        cx.spawn_in(window, async move |view, cx| {
            let mut result: Option<Result<Capture, String>> = Some(read.await);
            let insert = |item: Capture| {
                let mut tray = captures.borrow_mut();
                let index = tray.items.partition_point(|other| other.id < item.id);
                tray.items.insert(index, item);
                index
            };
            let shown = view.update_in(cx, |view, window, cx| {
                captures.borrow_mut().loading -= 1;
                match result.take() {
                    Some(Ok(mut item)) => {
                        let comment = cx.new(|cx| TextareaState::new(window, cx)
                            .placeholder(tr("What should change here?")).auto_grow(1, 3).submit_on_enter(true));
                        // Enter moves on to the next field; Shift+Enter stays a new line.
                        let id = item.id;
                        cx.subscribe_in(&comment, window, move |view, _, event, window, cx| {
                            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                                view.focus_after(id, window, cx);
                            }
                        })
                        .detach();
                        comment.read(cx).focus_handle(cx).focus(window, cx);
                        item.comment = Some(comment);
                        view.marks_scroll.scroll_to_item(insert(item));
                        view.sync_marks();
                    }
                    Some(Err(error)) => view.feedback = Some(error),
                    None => {}
                }
                cx.notify();
            });
            // The panel closed while the capture loaded: keep it in the shared tray without a comment field.
            if shown.is_err() {
                captures.borrow_mut().loading -= 1;
                if let Some(Ok(item)) = result.take() {
                    insert(item);
                }
                let _ = desktop.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }

    fn capture(&mut self, grab: Grab, cx: &mut Context<Self>) {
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
            self.socket.send(grab.command(hex(self.accent)));
        }
        cx.notify();
    }

    // The page numbers a pin for each mark still in the tray, in this order.
    fn sync_marks(&self) {
        if !self.live() {
            return;
        }
        let ids = self.captures.borrow().items.iter().map(|item| item.mark.clone()).collect();
        self.socket.send(marks(ids, Some(hex(self.accent))));
    }

    // Enter in a mark's comment: the next mark's comment, or the note after the last one.
    fn focus_after(&self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let next = {
            let tray = self.captures.borrow();
            let index = tray.items.iter().position(|item| item.id == id);
            index.and_then(|i| tray.items.get(i + 1)?.comment.clone().map(|field| (i + 1, field)))
        };
        match next {
            Some((index, comment)) => {
                self.marks_scroll.scroll_to_item(index);
                comment.read(cx).focus_handle(cx).focus(window, cx);
            }
            None => self.message.read(cx).focus_handle(cx).focus(window, cx),
        }
    }

    fn dock_field_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.message.read(cx).focus_handle(cx).is_focused(window)
            || self.captures.borrow().items.iter().filter_map(|item| item.comment.as_ref())
                .any(|comment| comment.read(cx).focus_handle(cx).is_focused(window))
    }

    fn remove_capture(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut tray = self.captures.borrow_mut();
        if let Some(index) = tray.items.iter().position(|item| item.id == id) {
            cx.drop_image(tray.items.remove(index).preview, Some(window));
        }
        if self.capture_owner.is_none() {
            tray.release_owner_if_empty();
        }
        let cleared = tray.owner.is_none();
        drop(tray);
        if cleared {
            self.message.update(cx, |message, cx| message.set_value("", window, cx));
        }
        self.feedback = None;
        self.sync_marks();
        cx.notify();
    }

    // Re-renders once a timed dock status (a saved recording, a notice) runs out.
    fn wake_in(&mut self, delay: Duration, window: &mut Window, cx: &mut Context<Self>) {
        self.status_timer = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(delay).await;
            let _ = view.update_in(cx, |_, _, cx| cx.notify());
        }));
    }

    fn blank_tab(&self) -> Option<&crate::protocol::BrowserTab> {
        let state = self.state.as_ref()?;
        let id = state.active.as_ref()?;
        state.tabs.iter().find(|tab| &tab.id == id).filter(|tab| blank_url(&tab.url))
    }

    fn toggle_area(&mut self, cx: &mut Context<Self>) {
        if self.area {
            self.end_area();
        } else if self.live() && !self.library && self.capture_owner.is_none() {
            if self.picking {
                self.end_pick();
            }
            self.area = true;
            self.feedback = None;
        }
        cx.notify();
    }

    fn end_area(&mut self) {
        self.area = false;
        self.area_drag = None;
    }

    // Ends a drag: the rectangle in page CSS px goes out as an `area` capture when it is big enough.
    fn finish_area(&mut self, cx: &mut Context<Self>) {
        let Some((start, end)) = self.area_drag.take() else { return };
        let (Some(a), Some(b)) = (self.clamped_point(start, cx), self.clamped_point(end, cx)) else { return };
        let (x, y) = (a.0.min(b.0), a.1.min(b.1));
        let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        if w >= 4. && h >= 4. {
            self.area = false;
            self.capture(Grab::Area(x.round(), y.round(), w.round(), h.round()), cx);
        }
        cx.notify();
    }

    // Like pick_point, but a pointer past the page's edge counts as the edge.
    fn clamped_point(&self, location: Point<Pixels>, cx: &gpui::App) -> Option<(f64, f64)> {
        let bounds = self.bounds.get()?;
        let inset = px(1.5);
        let x = location.x.clamp(bounds.origin.x + inset, bounds.origin.x + bounds.size.width - inset);
        let y = location.y.clamp(bounds.origin.y + inset, bounds.origin.y + bounds.size.height - inset);
        if let Some(hit) = self.pick_point(point(x, y), cx) {
            return Some(hit);
        }
        let (page_x, page_y) = self.page_point(point(x, y))?;
        Some((page_x.clamp(0., self.meta.0), page_y.clamp(0., self.meta.1)))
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
        use std::fmt::Write as _;
        let mut details = String::from("Browser feedback\n");
        let note = self.message.read(cx).value();
        if !note.trim().is_empty() {
            let _ = writeln!(details, "\nNote: {}", note.trim());
        }
        for (index, item) in tray.items.iter().enumerate() {
            let comment = item.comment.as_ref().map(|input| input.read(cx).value()).unwrap_or_default();
            let _ = write!(details, "\n[{}] {}\n", index + 1, item.upload.name);
            if !comment.trim().is_empty() {
                let _ = writeln!(details, "Requested change: {}", comment.trim());
            }
            let _ = writeln!(details, "{}", item.details);
        }
        let images = tray.items.iter().map(|item| (item.upload.clone(), item.preview.clone()));
        let result = self.desktop.update(cx, |app, cx| app.attach_browser_captures(&owner, images, details, window, cx));
        match result {
            Ok(Ok(())) => {
                tray.items.clear();
                tray.owner = None;
                tray.note.clear();
                drop(tray);
                self.sync_marks();
                self.feedback = None;
                self.message.update(cx, |message, cx| message.set_value("", window, cx));
                // The composer already cleared browser_full, so close the overlay unconditionally.
                close_focus(window, cx);
                let _ = self.desktop.update(cx, |app, cx| {
                    if app.is_selected(&owner) {
                        app.focus_composer(window, cx);
                    }
                });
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

    fn record_button(&self, p: crate::theme::Palette, cx: &Context<Self>) -> Button {
        let recording = self.state.as_ref().and_then(|state| state.rec.as_ref());
        if let Some(rec) = recording {
            let saving = rec.saving == Some(true);
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0., |time| time.as_secs_f64() * 1000.) - rec.since;
            let label = if saving { tr("Saving…").to_owned() } else { recording_clock(since) };
            if !saving {
                crate::display_time::elapsed(rec.since, rec.since + since, 1000.);
            }
            Button::new("browser-record")
                .ghost().xsmall().h(px(26.)).px(px(9.)).mx(px(2.)).rounded_full()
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
            .size(px(30.))
        }
    }

    // The saved recordings over the stage, newest first, like the web's list. Deletes wait for the server's new list.
    fn render_library(&self, p: crate::theme::Palette, web_url: Option<String>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let count = self.recordings.len();
        let asking = self.clear_ask && count > 0 && !self.clearing;
        let small = |id: &'static str, label: &'static str| Button::new(id).cursor_pointer().ghost().small()
            .h(px(24.)).px(px(9.)).rounded(px(6.)).text_color(p.muted).label(label);
        let header = div().flex().flex_none().items_center().gap(px(8.)).h(px(44.)).px(px(10.))
            .border_b_1().border_color(p.line).text_size(px(13.))
            .child(Button::new("browser-recordings-back").cursor_pointer().ghost().small().h(px(28.)).pl(px(6.)).pr(px(10.))
                .rounded(px(7.)).text_color(p.muted).icon(IconName::ChevronLeft).label(tr("Back")).tooltip(tr("Back (esc)"))
                .on_click(cx.listener(|view, _, window, cx| {
                    view.library = false;
                    view.clear_ask = false;
                    view.panel_focus.focus(window, cx);
                    cx.notify();
                })))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(tr("Recordings")))
            .when(asking, |bar| bar.child(div().id("browser-recordings-confirm").flex().items_center().gap(px(6.)).role(Role::Group)
                .aria_label(tr("Confirm delete all")).text_color(p.ink)
                .child(div().mr(px(2.)).child(if count == 1 {
                    trf("Delete {n} recording?", &[("n", &count)])
                } else {
                    trf("Delete {n} recordings?", &[("n", &count)])
                }))
                .child(Button::new("browser-recordings-clear").cursor_pointer().small().h(px(24.)).px(px(9.)).rounded(px(6.))
                    .custom(ButtonCustomVariant::new(cx).color(p.red.opacity(0.14)).foreground(p.red)
                        .hover(p.red.opacity(0.22)).active(p.red.opacity(0.22)))
                    .bg(p.red.opacity(0.14)).text_color(p.red).font_weight(FontWeight::MEDIUM).label(tr("Delete"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.clear_ask = false;
                        view.clearing = true;
                        view.socket.send(Command::RecordClear);
                        cx.notify();
                    })))
                .child(small("browser-recordings-cancel", tr("Cancel")).on_click(cx.listener(|view, _, _, cx| {
                    view.clear_ask = false;
                    cx.notify();
                })))))
            .when(!asking && count > 0, |bar| bar.child(
                small("browser-recordings-ask", if self.clearing { tr("Deleting…") } else { tr("Delete all") })
                    .disabled(self.clearing)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.clear_ask = true;
                        cx.notify();
                    }))));
        let rows = self.recordings.iter().enumerate().map(|(index, recording)| {
            let title: SharedString = recording.title.clone().flatten().unwrap_or_else(|| tr("Recording").into()).into();
            let gone = self.clearing || self.deleting.contains(&recording.path);
            let url = web_url.as_ref().map(|base| format!("{base}{}", recording.src));
            let poster = recording.poster.as_ref().zip(web_url.as_ref())
                .map(|(poster, base)| crate::conversation::images::ConversationImage::Remote(format!("{base}{poster}").into()).thumbnail());
            let date = crate::conversation::local_time::month_day(recording.at)
                .zip(crate::conversation::local_time::clock(recording.at))
                .map(|(day, time)| format!("{day}, {time}"));
            let meta = date.into_iter().chain((recording.ms > 0.).then(|| recording_clock(recording.ms))).collect::<Vec<_>>().join(" · ");
            let shown = recording_title(recording.title.clone().flatten(), recording.at, recording.ms);
            let (delete_path, desktop) = (recording.path.clone(), self.desktop.clone());
            div().id(("browser-recording", index)).flex().items_center().rounded(px(8.))
                .when(gone, |row| row.opacity(0.45))
                .when(!gone, |row| row.hover(|row| row.bg(p.soft)))
                .child(div().id(("browser-recording-open", index)).flex_1().min_w_0().flex().items_center().gap(px(12.))
                    .p(px(6.)).rounded(px(8.)).when(!gone && url.is_some(), |row| row.cursor_pointer())
                    .role(Role::Button).aria_label(title.clone())
                    .on_click(move |_, window, cx| {
                        if let Some(url) = url.as_ref().filter(|_| !gone) {
                            open_video(url.clone(), shown.clone(), desktop.clone(), p, window, cx);
                        }
                    })
                    .child(div().relative().flex_none().w(px(96.)).h(px(60.)).rounded(px(6.)).overflow_hidden()
                        .bg(p.soft).border_1().border_color(p.line)
                        .children(poster.map(|poster| img(poster).size_full().object_fit(ObjectFit::Cover))))
                    .child(div().min_w_0().flex().flex_col().gap(px(2.))
                        .child(div().truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(title.clone()))
                        .child(div().truncate().text_size(px(12.)).text_color(p.faint).child(meta))))
                .child(Button::new(("browser-recording-delete", index)).cursor_pointer().ghost().small().size(px(26.)).mr(px(6.))
                    .icon(crate::dock::chrome_icon(IconName::Trash))
                    .accessibility_label(trf("Delete {name}", &[("name", &title)])).tooltip(tr("Delete from disk"))
                    .disabled(gone)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.socket.send(Command::RecordDelete { path: delete_path.clone() });
                        view.deleting.push(delete_path.clone());
                        cx.notify();
                    })))
        });
        let empty = (!self.recordings_loaded || count == 0).then(|| {
            div().flex_1().flex().items_center().justify_center().p(px(24.)).text_size(px(13.)).text_color(p.faint)
                .child(if self.recordings_loaded { tr("No recordings yet") } else { tr("Loading…") })
        });
        div().id("browser-recordings").absolute().inset_0().occlude().bg(p.bg).flex().flex_col()
            .role(Role::Dialog).aria_label(tr("Recordings"))
            .child(header)
            .children(empty)
            .when(count > 0, |list| list.child(div().id("browser-recordings-list").flex_1().min_h_0().overflow_y_scroll()
                .flex().flex_col().gap(px(2.)).px(px(6.)).pt(px(4.)).pb(px(8.)).children(rows)))
    }

    // Floating dock: the marks to send, a note, and the tools that make marks.
    fn render_dock(&self, app: &Desktop, window: &Window, cx: &Context<Self>) -> gpui::AnyElement {
        let p = app.palette;
        let live = self.live();
        let can_write = app.can_write() && !self.watch_only;
        let tray = self.captures.borrow();
        let busy = tray.loading > 0 || self.capture_owner.is_some();
        let owner_name = tray.owner.as_ref()
            .and_then(|owner| app.store.roster.iter().find(|session| &session.id == owner))
            .map(|session| session.name.clone());
        let has_marks = !tray.items.is_empty();
        let marks = div().id("browser-marks").role(Role::Group).aria_label(tr("Captures"))
            .flex().flex_col().gap(px(8.)).px(px(12.)).pt(px(10.)).min_h_0().overflow_y_scroll()
            .track_scroll(&self.marks_scroll)
            .children(tray.items.iter().enumerate().map(|(index, item)| {
                let id = item.id;
                div().flex().flex_none().items_start().gap(px(10.))
                    .child(div().flex_none().mt(px(5.)).size(px(20.)).rounded_full().bg(p.accent).text_color(p.on_fill)
                        .text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).flex().items_center().justify_center()
                        .child((index + 1).to_string()))
                    .child(Button::new(("edit-capture", index)).ghost().p(px(0.)).flex_none().w(px(44.)).h(px(30.))
                        .rounded(px(5.)).border_1().border_color(p.line)
                        .accessibility_label(trf("Annotate capture {n}", &[("n", &(index + 1))])).tooltip(tr("Annotate capture"))
                        .child(div().relative().size_full().rounded(px(5.)).overflow_hidden()
                            .child(img(item.preview.clone()).size_full().object_fit(ObjectFit::Contain))
                            .when(item.marked, |tile| tile.child(div().absolute().right(px(3.)).bottom(px(3.))
                                .size(px(6.)).rounded_full().bg(p.red))))
                        .on_click(cx.listener(move |view, _, window, cx| view.edit_capture(id, window, cx))))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                        .children(item.comment.as_ref().map(|comment| {
                            let focused = comment.read(cx).focus_handle(cx).is_focused(window);
                            // Its text lines up with the label below, like the web's -6 px margin and 6 px padding.
                            div().ml(px(-6.)).px(px(1.)).py(px(3.)).rounded(px(6.)).border_1()
                                .border_color(if focused { p.accent.opacity(0.6) } else { gpui::transparent_black() })
                                .when(focused, |field| field.bg(p.bg))
                                .child(Textarea::new(comment).xsmall().appearance(false).p_0().w_full()
                                    .text_size(px(13.)).line_height(px(19.)).text_color(p.ink)
                                    .aria_label(tr("What should change here?")))
                        }))
                        .child(div().truncate().text_size(px(11.)).text_color(p.muted).child(item.label.clone())))
                    .child(Button::new(("remove-capture", index)).ghost().xsmall().flex_none().size(px(24.)).icon(IconName::Close)
                        .tooltip(tr("Remove capture")).accessibility_label(trf("Remove capture {n}", &[("n", &(index + 1))]))
                        .on_click(cx.listener(move |view, _, window, cx| view.remove_capture(id, window, cx))))
            }));
        let marks = div().relative().flex().flex_col().min_h_0().child(marks).vertical_scrollbar(&self.marks_scroll);
        let note_focused = self.message.read(cx).focus_handle(cx).is_focused(window);
        let send = div().flex().flex_none().items_center().gap(px(8.)).mx(px(12.)).mt(px(8.)).mb(px(10.))
            .pl(px(10.)).pr(px(4.)).py(px(4.)).rounded(px(9.)).bg(p.bg).border_1()
            .border_color(if note_focused { p.accent.opacity(0.6) } else { p.line })
            .child(div().flex_1().min_w_0().child(Input::new(&self.message).appearance(false).p_0()
                .text_size(px(13.)).aria_label(tr("Anything else for the agent?"))))
            .child(accent_button(Button::new("browser-attach-captures").cursor_pointer().small().h(px(30.)).px(px(14.))
                .rounded(px(7.)).label(tr("Send")), busy || owner_name.is_none() || !can_write, p, cx)
                .tooltip(owner_name.as_deref().map_or_else(|| tr("Session closed").into(),
                    |name| trf("Add to {name}'s message", &[("name", &name)])))
                .on_click(cx.listener(|view, _, window, cx| view.attach_captures(window, cx))));
        let state = self.state.as_ref();
        let dismiss = |id: &'static str| Button::new(id).ghost().xsmall().flex_none().size(px(22.)).icon(IconName::Close)
            .accessibility_label(tr("Dismiss")).tooltip(tr("Dismiss"));
        let line = |text: SharedString, color: gpui::Hsla| div().min_w_0().truncate().text_color(color).child(text);
        // One status line, most urgent first, in the web's order: the agent's action, the mode's hint, a capture in
        // flight, a server notice, an error, then a recording that was just saved.
        let rec_error = state.filter(|state| state.rec.is_none()).and_then(|state| state.rec_error.clone())
            .filter(|error| self.recording_notice_dismissed.as_deref() != Some(error.as_str()));
        let saved = state.filter(|state| state.rec.is_none()).and_then(|state| state.saved.clone())
            .filter(|_| self.saved_at.is_some_and(|at| at.elapsed() < FLASH));
        let activity = state.filter(|state| live && state.driving)
            .and_then(|state| state.activity.clone().flatten());
        let notice = state.and_then(|state| state.notice.clone().flatten()).filter(|notice| {
            self.notice_shown.is_some_and(|(at, shown)| at == notice.at && shown.elapsed() < FLASH)
        });
        let status: Option<gpui::AnyElement> = if let Some(activity) = activity {
            Some(div().flex().items_center().gap(px(7.)).min_w_0()
                .child(div().flex_none().size(px(6.)).rounded_full().bg(p.accent))
                .child(line(activity.text.into(), p.ink)).into_any_element())
        } else if self.picking {
            Some(line(tr("Click an element to capture it.").into(), p.muted).into_any_element())
        } else if self.area {
            Some(line(tr("Drag over the area to capture").into(), p.muted).into_any_element())
        } else if busy {
            Some(line(tr("Capturing…").into(), p.muted).into_any_element())
        } else if let Some(notice) = notice {
            Some(line(notice.text.into(), p.muted).into_any_element())
        } else if let Some(error) = self.feedback.clone() {
            Some(div().flex().items_center().gap(px(4.)).min_w_0().child(line(error.into(), p.red))
                .child(dismiss("browser-status-dismiss").on_click(cx.listener(|view, _, _, cx| {
                    view.feedback = None;
                    cx.notify();
                }))).into_any_element())
        } else if let Some(error) = rec_error {
            let key = error.clone();
            Some(div().flex().items_center().gap(px(4.)).min_w_0()
                .child(line(trf("Recording failed: {error}", &[("error", &error)]).into(), p.red))
                .child(dismiss("browser-status-dismiss").on_click(cx.listener(move |view, _, _, cx| {
                    view.recording_notice_dismissed = Some(key.clone());
                    cx.notify();
                }))).into_any_element())
        } else if let Some(video) = saved {
            let (url, desktop) = (app.web_url().map(|base| format!("{base}{}", video.src)), self.desktop.clone());
            // The saved state carries no time stamp; the recording landed when its status appeared.
            let at = now_ms() - self.saved_at.map_or(0., |saved| saved.elapsed().as_secs_f64() * 1000.);
            let shown = recording_title(None, at, video.ms);
            Some(div().flex().items_center().gap(px(6.)).min_w_0()
                .child(line(trf("Recording saved · {duration}", &[("duration", &recording_clock(video.ms))]).into(), p.ink))
                .child(Button::new("browser-saved-open").cursor_pointer().ghost().small().h(px(28.)).px(px(9.))
                    .text_color(p.accent_text).font_weight(FontWeight::MEDIUM).label(tr("Open##verb")).disabled(url.is_none())
                    .on_click(move |_, window, cx| {
                        if let Some(url) = &url {
                            open_video(url.clone(), shown.clone(), desktop.clone(), p, window, cx);
                        }
                    }))
                .into_any_element())
        } else {
            None
        };
        let blank = self.blank_tab().is_some();
        let tools_on = live && can_write && !self.library && self.capture_owner.is_none() && !blank;
        // Mark and Area: muted ghost buttons, accent-filled while their mode is on.
        let mode = |id: &'static str, icon: gpui_component::Icon, label: &'static str, on: bool| {
            let button = Button::new(id).cursor_pointer().small().h(px(30.)).px(px(10.)).rounded(px(8.))
                .icon(icon).label(label);
            if on {
                accent_button(button, false, p, cx)
            } else {
                button.ghost().text_color(p.muted).disabled(!tools_on).when(!tools_on, |button| button.opacity(0.4))
            }
        };
        let pick = mode("browser-pick", crate::dock::path_icon(14, "M2.6 1.8 11.4 6l-3.7 1.2L6.4 11z"), tr("Mark"), self.picking)
            .tooltip(tr("Mark an element (Ctrl+Shift+D)")).accessibility_label(tr("Pick elements"))
            .on_click(cx.listener(|view, _, window, cx| view.toggle_picking(window, cx)));
        // The web's dashed square; the icon set has no dashed glyph in the app's assets.
        let area_icon = gpui_component::Icon::empty().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><rect x="2" y="2.5" width="10" height="9" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-dasharray="2.2 2.2"/></svg>"#);
        let area = mode("browser-area", area_icon, tr("Area"), self.area)
            .tooltip(tr("Capture an area of the page")).accessibility_label(tr("Capture an area of the page"))
            .on_click(cx.listener(|view, _, _, cx| view.toggle_area(cx)));
        let tools = div().flex().flex_none().items_center().gap(px(4.)).p(px(6.))
            .when(has_marks, |row| row.border_t_1().border_color(p.line))
            .child(pick)
            .child(area)
            .child(Button::new("browser-screenshot").cursor_pointer().ghost().small().size(px(30.)).rounded(px(8.))
                .icon(crate::dock::chrome_icon(IconName::Camera))
                .accessibility_label(tr("Screenshot the page")).tooltip(tr("Capture the whole page"))
                .disabled(!tools_on)
                .on_click(cx.listener(|view, _, _, cx| {
                    if view.picking {
                        view.end_pick();
                    }
                    view.end_area();
                    view.capture(Grab::Screenshot, cx);
                })))
            .child(self.record_button(p, cx))
            .children(status.map(|status| div().flex_1().min_w_0().flex().items_center().justify_end().pl(px(6.)).pr(px(4.))
                .text_size(px(12.)).whitespace_nowrap().child(status)));
        // Anchor the empty tray by the tools, leaving room for hints on their right.
        div().absolute().right_0().bottom(px(16.)).flex()
            .when(has_marks, |row| row.left_0().justify_center())
            .when(!has_marks, |row| row.left(relative(0.5)).ml(px(-116.)))
            .child(div().id("browser-dock").occlude().when(has_marks, |dock| dock.w(px(560.))).max_w(relative(0.92))
                .max_h((self.bounds.get().map_or(window.viewport_size().height, |b| b.size.height) * 0.35).max(px(142.)))
                .flex().flex_col()
                .rounded(px(14.)).border_1().border_color(p.line).bg(p.surface).shadow_lg().text_color(p.ink)
                .text_size(px(13.)).overflow_hidden()
                .when(has_marks, |dock| dock.child(marks).child(send))
                .child(tools))
            .into_any_element()
    }

    #[cfg(target_os = "linux")]
    fn sync_surface(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.state.as_ref()
            .filter(|_| self.live())
            .and_then(|state| state.surface.clone().flatten())
            .filter(|info| !self.surface_failed.as_ref().is_some_and(|(memfd, at)| {
                *memfd == info.memfd && at.elapsed() < Duration::from_secs(5)
            }));
        let Some(info) = wanted else {
            self.surface_watch = None;
            if let Some(view) = self.surface.take() {
                view.update(cx, |view, cx| view.disconnect(window, cx));
            }
            return;
        };
        let view = self.surface.get_or_insert_with(|| cx.new(surface::SurfaceView::new)).clone();
        if view.update(cx, |view, cx| view.connect(&info, window, cx)).is_err() {
            self.surface = None;
            self.surface_watch = None;
            self.surface_failed = Some((info.memfd, Instant::now()));
            return;
        }
        // A reader that drops later hands the page back to JPEG frames until the retry.
        let memfd = info.memfd.clone();
        self.surface_watch = Some(cx.observe(&view, move |this, view, cx| {
            if !view.read(cx).connected() && this.surface.as_ref() == Some(&view) {
                this.surface = None;
                this.surface_watch = None;
                this.surface_failed = Some((memfd.clone(), Instant::now()));
                cx.notify();
            }
        }));
    }

    fn surface_active(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.surface.is_some();
        #[cfg(not(target_os = "linux"))]
        false
    }

    // Page CSS pixels under the pointer, or None outside the painted page.
    fn pick_point(&self, location: Point<Pixels>, cx: &gpui::App) -> Option<(f64, f64)> {
        #[cfg(target_os = "linux")]
        if let Some(view) = &self.surface {
            return view.read(cx).page_point(location);
        }
        let _ = cx;
        self.page_point(location).filter(|(x, y)| (0. ..=self.meta.0).contains(x) && (0. ..=self.meta.1).contains(y))
    }

    // Puts keys into the page: the surface's own focus when it is up, else the stage's.
    fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if let Some(view) = &self.surface {
            view.read(cx).focus_handle().focus(window, cx);
            return;
        }
        self.focus.focus(window, cx);
    }

    fn toggle_picking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.live() || self.library || self.capture_owner.is_some() || !self.picking && self.blank_tab().is_some() {
            return;
        }
        self.picking = !self.picking;
        self.feedback = None;
        if self.picking {
            self.end_area();
            self.focus.focus(window, cx);
        } else {
            self.end_pick();
        }
        cx.notify();
    }

    // Clears the page's hover highlight once picking stops without a pick.
    fn end_pick(&mut self) {
        self.picking = false;
        self.hovered.set((-1, -1));
        if self.live() {
            self.socket.send(feedback(FeedbackAction::Off, None, None));
        }
    }

    fn hover(&self, location: Point<Pixels>, cx: &gpui::App) {
        if !self.picking || !self.live() {
            return;
        }
        let Some((x, y)) = self.pick_point(location, cx) else { return };
        let point = (x.round() as i32, y.round() as i32);
        let last = self.hovered.get();
        if (point.0 - last.0).abs() + (point.1 - last.1).abs() < 4 {
            return;
        }
        self.hovered.set(point);
        self.socket.send(feedback(FeedbackAction::Hover, Some((x, y)), Some(hex(self.accent))));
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
        if !self.live() || self.locked() || self.picking || self.area || self.surface_active() {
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
        if !self.live() || self.picking || (down && self.locked()) {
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
        // A theme switch recolors the pins already in the page.
        if self.accent != p.accent {
            self.accent = p.accent;
            self.sync_marks();
        }
        let web_url = app.web_url();
        let full = app.panel_ui.browser_full;
        let session = app.store.selected();
        let choice = session.and_then(|session| session.browser_choice.clone().flatten());
        let session_id = session.map(|session| session.id.clone());
        let setting = self.desktop.clone();
        let can_write = app.can_write() && !self.watch_only;
        let state = self.state.as_ref();
        let live = self.live();
        let blank = live && self.blank_tab().is_some();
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
            .bg(if blank { p.surface } else { p.soft })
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
                if (view.picking || view.area) && event.keystroke.key == "escape" {
                    if view.picking {
                        view.end_pick();
                    }
                    view.end_area();
                    cx.notify();
                } else if view.surface_active() {
                    // The CEF surface below takes its own keys and IME.
                    return;
                } else {
                    view.key(&event.keystroke, true, event.is_held, cx);
                }
                cx.stop_propagation();
            }))
            .on_key_up(cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| {
                if view.surface_active() {
                    return;
                }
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
                                view.capture(Grab::Pick(x, y), cx);
                            }
                            return;
                        }
                        if view.live() && !view.surface_active() {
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
        #[cfg(target_os = "linux")]
        let surface_view = self.surface.clone().filter(|_| live);
        #[cfg(not(target_os = "linux"))]
        let surface_view: Option<gpui::AnyView> = None;
        if blank {
            // A blank tab shows the panel itself; the address field already holds the keys.
        } else if let Some(view) = surface_view {
            stage = stage
                .child(div().absolute().inset_0().child(view))
                .children(self.agent_pointer.clone().map(|cursor| cursor.overlay(self.meta, p.accent, animate)));
        } else if let Some(frame) = self.frame.as_ref().filter(|_| live) {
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
                Some(BrowserStatus::Starting | BrowserStatus::Stopped) => tr("Starting the browser…"),
                Some(BrowserStatus::Error) => tr("The browser could not start"),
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
                                    .label(if failed { tr("Try again") } else { tr("Start the browser") })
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
        // Picking, dragging an area, or an agent driving the tab puts a layer over the page that keeps clicks from it.
        if live && !blank && (self.picking || self.area || self.surface_active() && self.locked()) {
            let finish = |view: &mut Self, cx: &mut Context<Self>| {
                if view.area_drag.is_some() {
                    view.finish_area(cx);
                }
            };
            let drag = self.area_drag.zip(self.bounds.get()).map(|((start, end), bounds)| {
                let (left, top) = (start.x.min(end.x) - bounds.origin.x, start.y.min(end.y) - bounds.origin.y);
                div().absolute().left(left).top(top).w((start.x - end.x).abs()).h((start.y - end.y).abs())
                    .rounded(px(4.)).border_2().border_color(p.accent).bg(p.accent.opacity(0.12))
            });
            stage = stage.child(
                div().id("browser-pick-layer").absolute().inset_0().occlude()
                    .when(self.picking || self.area, |layer| layer.cursor(CursorStyle::Crosshair))
                    .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                        if let Some((_, end)) = view.area_drag.as_mut() {
                            *end = event.position;
                            cx.notify();
                        } else {
                            view.hover(event.position, cx);
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if view.area {
                            view.area_drag = Some((event.position, event.position));
                            cx.notify();
                        } else if view.picking && let Some(point) = view.pick_point(event.position, cx) {
                            view.picking = false;
                            view.capture(Grab::Pick(point.0, point.1), cx);
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(move |view, _: &gpui::MouseUpEvent, _, cx| finish(view, cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(move |view, _: &gpui::MouseUpEvent, _, cx| finish(view, cx)))
                    .children(drag),
            );
        }
        // An agent driving the tab: a ring around the page and a pill to take it back.
        if live && !blank && self.locked() {
            stage = stage
                .child(div().absolute().inset_0().rounded(px(9.)).border_2().border_color(p.accent))
                .child(div().absolute().top(px(12.)).left_0().right_0().flex().justify_center()
                    .child(div().id("browser-driving").occlude().role(Role::Status).flex().items_center().gap(px(10.))
                        .pl(px(14.)).pr(px(4.)).py(px(4.)).rounded_full().bg(p.surface).border_1().border_color(p.line)
                        .shadow_lg().text_size(px(13.)).text_color(p.ink)
                        .child(div().flex_none().size(px(7.)).rounded_full().bg(p.accent))
                        .child(tr("Claude is using this tab"))
                        .child(accent_button(Button::new("browser-take-over").cursor_pointer().small().h(px(32.)).px(px(14.))
                            .rounded_full().label(tr("Take over")), false, p, cx)
                            .tooltip(tr("Use the page yourself while Claude works"))
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.took_over = true;
                                cx.notify();
                            })))));
        }
        if self.library {
            stage = stage.child(self.render_library(p, web_url.clone(), cx));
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
            ;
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
                        // A dot marks the tabs an agent last acted in.
                        let owned = tab.owner.as_ref().is_some_and(Option::is_some);
                        // The close button shows on the active tab and the one under the pointer.
                        let hovered = self.hovered_tab.as_ref() == Some(&id);
                        let hover_id = id.clone();
                        div()
                            .id(SharedString::from(format!("browser-tab-box-{id}")))
                            .flex()
                            .flex_none()
                            .items_center()
                            .rounded(px(7.))
                            .when(selected || hovered, |tab| tab.bg(p.soft))
                            .on_hover(cx.listener(move |view, over: &bool, _, cx| {
                                if *over {
                                    view.hovered_tab = Some(hover_id.clone());
                                } else if view.hovered_tab.as_ref() == Some(&hover_id) {
                                    view.hovered_tab = None;
                                }
                                cx.notify();
                            }))
                            .when(owned, |tab| tab.pl(px(8.)).child(div().size(px(6.)).rounded_full().bg(p.accent)))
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
                                    .when(!selected && !hovered, |close| close.opacity(0.))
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
        let running = state.is_some_and(|state| {
            matches!(state.status, BrowserStatus::Live | BrowserStatus::Starting)
        });
        let has_marks = !self.captures.borrow().items.is_empty();
        let count = self.recordings.len();
        let recordings_label: SharedString = if count == 0 {
            tr("Recordings").into()
        } else {
            trf("Recordings ({n})", &[("n", &count)]).into()
        };
        let me = cx.weak_entity();
        let power = self.socket.outgoing.clone();
        let power_enabled = self.linked && !self.watch_only;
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
                let keys = &event.keystroke;
                if keys.key == "d" && keys.modifiers.control && keys.modifiers.shift {
                    view.toggle_picking(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key != "escape"
                    || view.focus.is_focused(window) && (!full || view.live()) && !view.library && !view.picking && !view.area
                {
                    return;
                }
                // Escape in a mark's comment or the note hands the keys back to the panel, as the web's blur does.
                if view.dock_field_focused(window, cx) {
                    view.panel_focus.focus(window, cx);
                    cx.notify();
                } else if view.clear_ask {
                    view.clear_ask = false;
                    cx.notify();
                } else if view.address.read(cx).focus_handle(cx).is_focused(window) {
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
                } else if view.library || view.picking || view.area {
                    view.library = false;
                    if view.picking {
                        view.end_pick();
                    }
                    view.end_area();
                    cx.notify();
                } else if full {
                    return;
                } else {
                    view.collapse(cx);
                }
                cx.stop_propagation();
            }))
            // One thin bar; a stopped browser keeps only the menu and the close button.
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .h(px(44.))
                    .pr(px(8.))
                    .border_b_1()
                    .border_color(p.line)
                    .when(running, |bar| {
                        bar.child(toolbar)
                            .child(tabs.flex_shrink(1.).min_w_0())
                            .child(
                                div().flex_none().w(px(460.)).max_w(relative(0.4)).min_w(px(160.)).child(
                                    Input::new(&self.address).xsmall().appearance(false)
                                        .px(px(7.)).py(px(1.)).disabled(!live),
                                ),
                            )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("browser-more").cursor_pointer()
                            .ghost()
                            .small()
                            .size(px(28.))
                            .icon(IconName::Ellipsis)
                            .accessibility_label(tr("More"))
                            .tooltip(tr("More"))
                            .dropdown_menu(move |menu, _, cx| {
                                let qa = qa_desktop.upgrade().is_some_and(|app| {
                                    let app = app.read(cx);
                                    app.can_write() && app.store.selected().is_some_and(|session| session.caps.slash)
                                });
                                let mut menu = [
                                    (None, tr("Ask first")),
                                    (Some(BrowserChoice::Background), tr("Background##browser")),
                                    (Some(BrowserChoice::Chrome), tr("My Chrome")),
                                ]
                                .into_iter()
                                .fold(menu.label(tr("Where this session's agents browse")), |menu, (next, label)| {
                                    let desktop = setting.clone();
                                    let id = session_id.clone();
                                    menu.item(PopupMenuItem::new(label).checked(next == choice)
                                        .disabled(!can_write || id.is_none())
                                        .on_click(move |_, _, cx| {
                                            if let Some(session_id) = &id {
                                                let _ = desktop.update(cx, |app, _| {
                                                    app.request(ClientMessage::SetBrowser {
                                                        session_id: session_id.clone(),
                                                        choice: next.clone(),
                                                    })
                                                });
                                            }
                                        }))
                                });
                                let me = me.clone();
                                menu = menu.separator().item(PopupMenuItem::new(recordings_label.clone()).on_click(move |_, window, cx| {
                                    let _ = me.update(cx, |view, cx| {
                                        view.library = !view.library;
                                        view.clear_ask = false;
                                        if view.picking {
                                            view.end_pick();
                                        }
                                        view.end_area();
                                        // The menu hands focus back when it closes; take it after, so Escape reaches the list.
                                        let focus = view.panel_focus.clone();
                                        window.defer(cx, move |window, cx| focus.focus(window, cx));
                                        cx.notify();
                                    });
                                }));
                                menu = menu.separator().label(tr("Fills in the composer"));
                                for (label, command) in [
                                    (tr("Learn this app"), "/tarcsweb:learn-app"),
                                    (tr("Validate PR"), "/tarcsweb:validate-pr"),
                                ] {
                                    let desktop = qa_desktop.clone();
                                    menu = menu.item(PopupMenuItem::new(label).disabled(!qa).on_click(move |_, window, cx| {
                                        close_focus(window, cx);
                                        let _ = desktop.update(cx, |app, cx| app.append_panel_draft(command, window, cx));
                                    }));
                                }
                                let power = power.clone();
                                menu.separator().item(
                                    PopupMenuItem::new(if running { tr("Stop the browser") } else { tr("Start the browser") })
                                        .disabled(!power_enabled)
                                        .on_click(move |_, _, _| {
                                            let _ = power.try_send(if running { Command::Stop } else { Command::Start });
                                        }),
                                )
                            }),
                    )
                    .child(
                        Button::new("browser-close").cursor_pointer()
                            .ghost()
                            .small()
                            .size(px(28.))
                            .icon(IconName::Close)
                            .accessibility_label(tr("Close"))
                            .tooltip(tr("Close"))
                            .on_click(|_, window, cx| close_focus(window, cx)),
                    ),
            )
            .children(self.claude_setup(p, viewport.height, cx))
            .child(div().flex().flex_col().flex_1().min_h_0().p(px(8.)).child(stage))
            // Pending marks keep the dock up when the browser stops, so they can still be sent.
            .when((running || has_marks) && !self.library, |browser| browser.child(self.render_dock(app, window, cx)))
    }
}

// How long a saved recording or a server notice stays in the dock's status.
const FLASH: Duration = Duration::from_secs(8);

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0., |time| time.as_secs_f64() * 1000.)
}

// The accent fill the web uses for Mark when on, Send and Take over. The custom variant paints only 20% of its
// color at rest, so the fill is set on the button itself; disabled dims it as the web's `.brw-send:disabled`.
fn accent_button(button: Button, disabled: bool, p: crate::theme::Palette, cx: &gpui::App) -> Button {
    button.custom(ButtonCustomVariant::new(cx).color(p.accent).foreground(p.on_fill)
        .hover(p.accent.opacity(0.88)).active(p.accent.opacity(0.8)))
        .bg(p.accent).text_color(p.on_fill).font_weight(FontWeight::SEMIBOLD)
        .disabled(disabled).when(disabled, |button| button.opacity(0.45))
}

fn open_video(
    url: String,
    title: String,
    desktop: WeakEntity<Desktop>,
    p: crate::theme::Palette,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    #[cfg(target_os = "linux")]
    crate::media::video::open_recording(url, title, desktop, p, window, cx);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (title, desktop, p, window);
        cx.open_url(&url);
    }
}

// What a recording is called on screen: its title or "Recording", then the date and the length; never its path.
fn recording_title(title: Option<String>, at: f64, ms: f64) -> String {
    let date = crate::conversation::local_time::month_day(at)
        .zip(crate::conversation::local_time::clock(at))
        .map(|(day, time)| format!("{day}, {time}"));
    std::iter::once(title.unwrap_or_else(|| tr("Recording").to_owned()))
        .chain(date)
        .chain((ms > 0.).then(|| recording_clock(ms)))
        .collect::<Vec<_>>()
        .join(" · ")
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
