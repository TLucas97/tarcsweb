use crate::live_frame::input::key_input;
pub use crate::protocol::BrowserStateSurface as BrowserSurface;
use gpui::{
    Bounds, Context, CursorStyle, ElementInputHandler, EntityInputHandler, InteractiveElement,
    IntoElement, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, RenderImage, ScrollEvent, Styled, Task,
    UTF16Selection, Window, canvas, div, point, px, size,
};
use image::{Frame, RgbaImage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    ops::Range,
    os::{
        fd::AsRawFd,
        unix::{fs::FileExt, net::UnixDatagram},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

gpui::actions!(browser_surface, [PageEnter, PageTab, PageShiftTab, PageEscape]);

// These keys are bound by the full-screen dialog and the window's focus cycle; a deeper context gives them to the page.
pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("enter", PageEnter, Some("BrowserSurface")),
        gpui::KeyBinding::new("tab", PageTab, Some("BrowserSurface")),
        gpui::KeyBinding::new("shift-tab", PageShiftTab, Some("BrowserSurface")),
        gpui::KeyBinding::new("escape", PageEscape, Some("BrowserSurface")),
    ]);
}

const HEADER_SIZE: usize = 512;
const TILE_SIZE: u32 = 256;
const MAX_DIMENSION: u32 = 8192;

#[derive(Deserialize)]
struct Header {
    seq: u64,
    #[serde(rename = "targetId", alias = "target")]
    target: String,
    width: u32,
    height: u32,
    stride: usize,
    #[serde(default)]
    cursor: String,
}

struct Tile {
    x: u32,
    y: u32,
    image: Arc<RenderImage>,
}

struct Framebuffer {
    seq: u64,
    width: u32,
    height: u32,
    cursor: CursorStyle,
    tiles: Vec<Tile>,
}

impl Framebuffer {
    fn read(
        file: &File,
        surface: &BrowserSurface,
        previous: Option<&Self>,
        pixels: &mut Vec<u8>,
    ) -> io::Result<Option<Self>> {
        let header = Self::read_pixels(file, surface, previous, pixels);
        file.unlock()?;
        let Some(header) = header? else {
            return Ok(None);
        };
        let Header {
            seq,
            width,
            height,
            stride,
            cursor,
            ..
        } = header;
        let previous = previous.filter(|frame| frame.width == width && frame.height == height);
        let mut tiles = Vec::new();
        for y in (0..height).step_by(TILE_SIZE as usize) {
            for x in (0..width).step_by(TILE_SIZE as usize) {
                let w = TILE_SIZE.min(width - x);
                let h = TILE_SIZE.min(height - y);
                let row_bytes = w as usize * 4;
                let start = y as usize * stride + x as usize * 4;
                let rows = pixels[start..]
                    .chunks(stride)
                    .take(h as usize)
                    .map(|row| &row[..row_bytes]);
                let old = previous.map(|frame| &frame.tiles[tiles.len()].image);
                // V1's dirty rect describes the last paint, so dropped notifications can hide other changes.
                let unchanged = old.filter(|image| {
                    rows.clone()
                        .eq(image.as_bytes(0).unwrap().chunks_exact(row_bytes))
                });
                let image = unchanged.cloned().unwrap_or_else(|| {
                    let bytes = rows.flatten().copied().collect();
                    let image = RgbaImage::from_raw(w, h, bytes).unwrap();
                    Arc::new(RenderImage::new([Frame::new(image)]))
                });
                tiles.push(Tile { x, y, image });
            }
        }
        let cursor = match cursor.as_str() {
            "hand" => CursorStyle::PointingHand,
            "text" => CursorStyle::IBeam,
            "crosshair" => CursorStyle::Crosshair,
            "grab" => CursorStyle::OpenHand,
            "grabbing" => CursorStyle::ClosedHand,
            "ew-resize" => CursorStyle::ResizeLeftRight,
            "ns-resize" => CursorStyle::ResizeUpDown,
            _ => CursorStyle::Arrow,
        };
        Ok(Some(Self {
            seq,
            width,
            height,
            cursor,
            tiles,
        }))
    }

    fn read_pixels(
        file: &File,
        surface: &BrowserSurface,
        previous: Option<&Self>,
        pixels: &mut Vec<u8>,
    ) -> io::Result<Option<Header>> {
        let mut bytes = [0; HEADER_SIZE];
        file.read_exact_at(&mut bytes, 0)?;
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(HEADER_SIZE);
        let header: Header = serde_json::from_slice(&bytes[..end]).map_err(io::Error::other)?;
        if header.target != surface.target || previous.is_some_and(|frame| frame.seq == header.seq)
        {
            return Ok(None);
        }
        if !(1..=MAX_DIMENSION).contains(&header.width)
            || !(1..=MAX_DIMENSION).contains(&header.height)
            || !(header.width as usize * 4..=MAX_DIMENSION as usize * 4).contains(&header.stride)
        {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid surface dimensions",
            ));
        }
        let length = header.stride * header.height as usize;
        if file.metadata()?.len() < (HEADER_SIZE + length) as u64 {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "truncated surface",
            ));
        }
        pixels.resize(length, 0);
        file.read_exact_at(pixels, HEADER_SIZE as u64)?;
        Ok(Some(header))
    }
}

struct Connection {
    surface: BrowserSurface,
    socket: UnixDatagram,
    receiver_path: PathBuf,
    _updates: Task<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.send(json!({"op": "detach"}));
        let _ = fs::remove_file(&self.receiver_path);
    }
}

impl Connection {
    fn send(&self, mut message: Value) -> io::Result<()> {
        message["target"] = json!(self.surface.target);
        self.socket.send(message.to_string().as_bytes())?;
        Ok(())
    }
}

fn read_frames(
    surface: BrowserSurface,
    socket: UnixDatagram,
    latest: Arc<Mutex<Option<Arc<Framebuffer>>>>,
    changed: async_channel::Sender<()>,
) -> io::Result<()> {
    let file = File::open(&surface.memfd)?;
    let mut previous = None;
    let mut pixels = Vec::new();
    let mut poll = libc::pollfd {
        fd: socket.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let mut message = [0; 64];
    while !changed.is_closed() {
        // The timeout checks liveness without scheduling an idle GPUI repaint.
        let ready = unsafe { libc::poll(&mut poll, 1, 100) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if ready == 0 {
            fs::metadata(&surface.socket)?;
            fs::metadata(&surface.memfd)?;
            continue;
        }
        let mut notified = false;
        for _ in 0..64 {
            match socket.recv_from(&mut message) {
                Ok((len, _)) => {
                    notified |= &message[..len] == b"frame";
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }
        if !notified {
            continue;
        }
        loop {
            match file.try_lock_shared() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if !changed.is_closed() => {
                    fs::metadata(&surface.memfd)?;
                    thread::sleep(Duration::from_millis(1));
                }
                Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
        if let Some(frame) = Framebuffer::read(&file, &surface, previous.as_deref(), &mut pixels)? {
            let frame = Arc::new(frame);
            previous = Some(frame.clone());
            let superseded = latest.lock().unwrap().replace(frame);
            drop(superseded);
            let _ = changed.try_send(());
        }
    }
    Ok(())
}

/// A local CEF view. Mount the entity as a child and give it the browser viewport's size.
pub struct SurfaceView {
    focus: gpui::FocusHandle,
    connection: Option<Connection>,
    frame: Option<Arc<Framebuffer>>,
    bounds: Bounds<Pixels>,
    viewport: Option<(u32, u32, f32)>,
    buttons: u32,
    wheel_remainder: Point<f32>,
    marked: Option<String>,
}

impl SurfaceView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            if let Some(frame) = this.frame.take() {
                for tile in &frame.tiles {
                    cx.drop_image(tile.image.clone(), None);
                }
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            connection: None,
            frame: None,
            bounds: Bounds::default(),
            viewport: None,
            buttons: 0,
            wheel_remainder: Point::default(),
            marked: None,
        }
    }

    pub fn connect(
        &mut self,
        surface: &BrowserSurface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        if self.connection.as_ref().is_some_and(|connection| {
            connection.surface.memfd == surface.memfd
                && connection.surface.socket == surface.socket
                && connection.surface.target == surface.target
        }) {
            return Ok(());
        }
        self.disconnect(window, cx);
        let receiver_path = Path::new(&surface.socket).with_file_name("viewer");
        let socket = UnixDatagram::bind(&receiver_path)?;
        let (changed, updates) = async_channel::bounded(1);
        let latest = Arc::new(Mutex::new(None::<Arc<Framebuffer>>));
        let task = cx.spawn_in(window, {
            let latest = latest.clone();
            async move |view, cx| {
                while updates.recv().await.is_ok() {
                    let frame = latest.lock().unwrap().take();
                    if let Some(frame) = frame {
                        let _ = cx.update(|window, cx| {
                            let _ =
                                view.update(cx, |this, cx| this.set_frame(Some(frame), window, cx));
                        });
                    }
                }
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |this, cx| this.disconnect(window, cx));
                });
            }
        });
        let connection = Connection {
            surface: surface.clone(),
            socket,
            receiver_path,
            _updates: task,
        };
        connection.socket.set_nonblocking(true)?;
        connection.socket.connect(&surface.socket)?;
        let reader = connection.socket.try_clone()?;
        connection.send(json!({"op": "attach"}))?;
        let surface = surface.clone();
        thread::Builder::new()
            .name("browser-surface".into())
            .spawn(move || {
                let _ = read_frames(surface, reader, latest, changed);
            })?;
        self.connection = Some(connection);
        self.resize(window.scale_factor());
        Ok(())
    }

    pub fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connection = None;
        self.viewport = None;
        self.buttons = 0;
        self.wheel_remainder = Point::default();
        self.marked = None;
        if self.frame.is_some() {
            self.set_frame(None, window, cx);
        }
    }

    // One key the page gets as down, char (for Enter/Tab) and up; mods use CEF's flags.
    fn press(&self, code: u32, mods: u32) {
        self.send(json!({"op": "key", "code": code, "mods": mods}));
    }

    pub fn connected(&self) -> bool {
        self.connection.is_some()
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    /// Page CSS pixels under a window point, following the stretch the frame is painted with.
    pub fn page_point(&self, position: Point<Pixels>) -> Option<(f64, f64)> {
        let frame = self.frame.as_ref()?;
        let scale = self.viewport?.2;
        let (bw, bh) = (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        if bw <= 0. || bh <= 0. || scale <= 0. {
            return None;
        }
        let local = position - self.bounds.origin;
        let (pw, ph) = (frame.width as f32 / scale, frame.height as f32 / scale);
        let (x, y) = (f32::from(local.x) / bw * pw, f32::from(local.y) / bh * ph);
        ((0. ..=pw).contains(&x) && (0. ..=ph).contains(&y)).then_some((f64::from(x), f64::from(y)))
    }

    fn set_frame(
        &mut self,
        frame: Option<Arc<Framebuffer>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = &self.frame {
            for (index, tile) in old.tiles.iter().enumerate() {
                let current = frame.as_ref().and_then(|frame| frame.tiles.get(index));
                if !current.is_some_and(|current| Arc::ptr_eq(&current.image, &tile.image)) {
                    let _ = window.drop_image(tile.image.clone());
                }
            }
        }
        self.frame = frame;
        cx.notify();
    }

    fn send(&self, message: Value) {
        if let Some(connection) = &self.connection {
            let _ = connection.send(message);
        }
    }

    fn resize(&mut self, scale: f32) {
        let Some(connection) = &self.connection else {
            return;
        };
        let width = f32::from(self.bounds.size.width).round() as u32;
        let height = f32::from(self.bounds.size.height).round() as u32;
        let viewport = (width, height, scale);
        if width != 0
            && height != 0
            && self.viewport != Some(viewport)
            && connection
                .send(json!({"op": "resize", "width": width, "height": height, "scale": scale}))
                .is_ok()
        {
            self.viewport = Some(viewport);
        }
    }

    fn pointer(&self, position: Point<Pixels>, modifiers: Modifiers) -> (i32, i32, u32) {
        let local = position - self.bounds.origin;
        (
            f32::from(local.x).floor() as i32,
            f32::from(local.y).floor() as i32,
            cef_modifiers(modifiers) | self.buttons,
        )
    }

    fn mouse_up(&mut self, event: &MouseUpEvent) {
        let (button, flag) = mouse_button(event.button);
        if self.buttons & flag != 0 {
            self.buttons &= !flag;
            let (x, y, mods) = self.pointer(event.position, event.modifiers);
            self.send(
                json!({"op": "up", "x": x, "y": y, "mods": mods, "button": button,
                "right": event.button == MouseButton::Right, "clickCount": event.click_count}),
            );
        }
    }
}

fn mouse_button(button: MouseButton) -> (&'static str, u32) {
    match button {
        MouseButton::Left => ("left", 16),
        MouseButton::Middle => ("middle", 32),
        MouseButton::Right => ("right", 64),
        MouseButton::Navigate(_) => unreachable!(),
    }
}

fn cef_modifiers(modifiers: Modifiers) -> u32 {
    u32::from(modifiers.shift) << 1
        | u32::from(modifiers.control) << 2
        | u32::from(modifiers.alt) << 3
        | u32::from(modifiers.platform) << 7
}

impl Render for SurfaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focus = self.focus.clone();
        let frame = self.frame.clone();
        let cursor = frame
            .as_ref()
            .map_or(CursorStyle::Arrow, |frame| frame.cursor);
        let old_bounds = self.bounds;
        let old_viewport = self.viewport;
        let connected = self.connection.is_some();
        let scale = window.scale_factor();
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(cursor)
            .track_focus(&self.focus)
            .key_context("BrowserSurface")
            .on_action(cx.listener(|this, _: &PageEnter, _, _| this.press(13, 0)))
            .on_action(cx.listener(|this, _: &PageTab, _, _| this.press(9, 0)))
            .on_action(cx.listener(|this, _: &PageShiftTab, _, _| this.press(9, 2)))
            .on_action(cx.listener(|this, _: &PageEscape, _, _| this.press(27, 0)))
            .child(canvas(
                move |bounds, window, cx| {
                    if old_bounds != bounds || (connected && old_viewport.map(|v| v.2) != Some(scale)) {
                        let entity = entity.downgrade();
                        window.defer(cx, move |window, cx| {
                            let _ = entity.update(cx, |this, _| {
                                this.bounds = bounds;
                                this.resize(window.scale_factor());
                            });
                        });
                    }
                },
                {
                    let entity = cx.entity();
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        if let Some(frame) = frame {
                            let sx = bounds.size.width / frame.width as f32;
                            let sy = bounds.size.height / frame.height as f32;
                            for tile in &frame.tiles {
                                let w = TILE_SIZE.min(frame.width - tile.x);
                                let h = TILE_SIZE.min(frame.height - tile.y);
                                let tile_bounds = Bounds::new(
                                    bounds.origin + point(sx * tile.x as f32, sy * tile.y as f32),
                                    size(sx * w as f32, sy * h as f32),
                                );
                                let _ = window.paint_image(
                                    tile_bounds, tile_bounds, Default::default(),
                                    tile.image.clone(), 0, false,
                                );
                            }
                        }
                    }
                },
            ).absolute().size_full())
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                let (x, y, mods) = this.pointer(event.position, event.modifiers);
                this.send(json!({"op": "move", "x": x, "y": y, "mods": mods}));
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if this.connection.is_none() {
                    return;
                }
                let (x, y, mods) = this.pointer(event.position, event.modifiers);
                let delta = event.delta.pixel_delta(px(30.));
                let dx = f32::from(delta.x) + this.wheel_remainder.x;
                let dy = f32::from(delta.y) + this.wheel_remainder.y;
                this.wheel_remainder = point(dx.fract(), dy.fract());
                if dx.trunc() != 0. || dy.trunc() != 0. {
                    this.send(json!({"op": "wheel", "x": x, "y": y, "mods": mods,
                        "dx": dx as i32, "dy": dy as i32}));
                }
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let keystroke = &event.keystroke;
                let key = key_input(keystroke, true);
                if this.connection.is_some() && key.key_code != 0
                    && (keystroke.key_char.is_none() || keystroke.modifiers.control
                        || keystroke.modifiers.alt || keystroke.modifiers.platform)
                {
                    let code = if keystroke.key.len() == 1 { keystroke.key.as_bytes()[0] } else { key.key_code };
                    this.send(json!({"op": "key", "code": code, "mods": cef_modifiers(keystroke.modifiers)}));
                    cx.stop_propagation();
                }
            }));
        for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            root = root
                .on_mouse_down(button, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.connection.is_none() {
                        return;
                    }
                    window.focus(&this.focus, cx);
                    let (button, flag) = mouse_button(event.button);
                    this.buttons |= flag;
                    let (x, y, mods) = this.pointer(event.position, event.modifiers);
                    this.send(json!({"op": "down", "x": x, "y": y, "mods": mods, "button": button,
                        "right": event.button == MouseButton::Right, "clickCount": event.click_count}));
                    cx.stop_propagation();
                }))
                .on_mouse_up(button, cx.listener(|this, event, _, _| this.mouse_up(event)))
                .on_mouse_up_out(button, cx.listener(|this, event, _, _| this.mouse_up(event)));
        }
        root
    }
}

impl EntityInputHandler for SurfaceView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let utf16 = self.marked.as_ref()?.encode_utf16().collect::<Vec<_>>();
        let range = range.start.min(utf16.len())..range.end.min(utf16.len());
        let text = String::from_utf16_lossy(utf16.get(range.clone())?);
        *actual = Some(range);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self
            .marked
            .as_ref()
            .map_or(0, |text| text.encode_utf16().count());
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        Some(0..self.marked.as_ref()?.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if self.marked.take().is_some() {
            self.send(json!({"op": "compose", "text": ""}));
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.marked = None;
        self.send(json!({"op": "commit", "text": text}));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.marked = Some(text.to_owned());
        self.send(json!({"op": "compose", "text": text,
            "selectionStart": selected.as_ref().map(|r| r.start), "selectionEnd": selected.map(|r| r.end)}));
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
