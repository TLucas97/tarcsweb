use cef::*;
use serde_json::{Value, json};
use std::time::SystemTime;
use std::{cell::RefCell, io::BufRead, rc::Rc, sync::mpsc, time::Duration};
#[cfg(target_os = "linux")]
use std::{
    fs,
    os::{
        fd::FromRawFd,
        unix::{fs::FileExt, net::UnixDatagram},
    },
    path::PathBuf,
};

#[derive(Clone, Copy)]
struct View {
    width: i32,
    height: i32,
    scale: f32,
}

thread_local! {
    static VIEW: std::cell::Cell<View> = std::cell::Cell::new(View { width: 1280, height: 860, scale: 1.0 });
}

#[derive(Default)]
struct Surface {
    closed: bool,
    cursor: &'static str,
    pending: bool,
    pixels: Vec<u8>,
    w: i32,
    h: i32,
    dirty: Rect,
    popup: Rect,
    id: String,
    paint: u64,
}
type Shared = Rc<RefCell<Surface>>;
wrap_render_handler! {
    struct Paint { surface: Shared }
    impl RenderHandler {
        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> i32 {
            let i = info.unwrap();
            let v = VIEW.get();
            i.device_scale_factor = v.scale;
            i.rect = Rect {
                x: 0,
                y: 0,
                width: v.width,
                height: v.height,
            };
            i.available_rect = i.rect.clone();
            1
        }
        fn view_rect(&self, _browser: Option<&mut Browser>, r: Option<&mut Rect>) {
            let r = r.unwrap();
            r.width = VIEW.get().width;
            r.height = VIEW.get().height;
        }
        fn on_popup_size(&self, _browser: Option<&mut Browser>, r: Option<&Rect>) {
            self.surface.borrow_mut().popup = r.unwrap().clone();
        }
        fn on_popup_show(&self, b: Option<&mut Browser>, show: i32) {
            if show == 0 {
                b.unwrap()
                    .host()
                    .unwrap()
                    .invalidate(PaintElementType::VIEW);
            }
        }
        fn on_paint(
            &self,
            _b: Option<&mut Browser>,
            kind: PaintElementType,
            dirty: Option<&[Rect]>,
            data: *const u8,
            w: i32,
            h: i32,
        ) {
            if cfg!(windows) {
                return;
            }
            let mut s = self.surface.borrow_mut();
            let buf = unsafe { std::slice::from_raw_parts(data, (w * h * 4) as usize) };
            if kind == PaintElementType::VIEW {
                s.pixels.clear();
                s.pixels.extend_from_slice(buf);
                s.w = w;
                s.h = h;
                s.dirty = dirty
                    .filter(|d| d.len() == 1)
                    .map(|d| d[0].clone())
                    .unwrap_or(Rect {
                        x: 0,
                        y: 0,
                        width: w,
                        height: h,
                    });
            } else {
                let scale = VIEW.get().scale;
                let x = (s.popup.x as f32 * scale).round() as i32;
                let y = (s.popup.y as f32 * scale).round() as i32;
                if x < 0 || y < 0 || x + w > s.w || y + h > s.h {
                    return;
                }
                for row in 0..h {
                    let start = ((y + row) * s.w + x) as usize * 4;
                    let n = w as usize * 4;
                    s.pixels[start..start + n]
                        .copy_from_slice(&buf[row as usize * n..(row as usize + 1) * n]);
                }
                s.dirty = Rect {
                    x,
                    y,
                    width: w,
                    height: h,
                };
            }
            s.pending = true;
            s.paint = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_micros() as u64;
        }
    }
}
wrap_display_handler! {
    struct Cursor { surface: Shared }
    impl DisplayHandler {
        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: sys::cef_cursor_handle_t,
            kind: CursorType,
            _info: Option<&CursorInfo>,
        ) -> i32 {
            let mut s = self.surface.borrow_mut();
            s.cursor = if kind == CursorType::HAND {
                "hand"
            } else if kind == CursorType::IBEAM {
                "text"
            } else {
                "arrow"
            };
            s.pending = true;
            1
        }
    }
}

thread_local! {static POPUPS:RefCell<Vec<(Browser,Shared)>>=RefCell::new(vec![]);}
wrap_life_span_handler! {
    struct Life { surface: Shared }
    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _id: i32,
            _url: Option<&CefString>,
            _name: Option<&CefString>,
            _disposition: WindowOpenDisposition,
            _gesture: i32,
            _features: Option<&PopupFeatures>,
            _info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _access: Option<&mut i32>,
        ) -> i32 {
            let surface = Shared::default();
            let info = _info.unwrap();
            info.windowless_rendering_enabled = 1;
            info.runtime_style = RuntimeStyle::ALLOY;
            *client.unwrap() = Some(TabClient::new(Paint::new(surface.clone()), surface));
            0
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            self.surface.borrow_mut().closed = true;
        }
        fn on_after_created(&self, b: Option<&mut Browser>) {
            let b = b.unwrap();
            if b.is_popup() != 0 {
                POPUPS.with(|q| q.borrow_mut().push((b.clone(), self.surface.clone())))
            }
        }
    }
}
wrap_client! {
    struct TabClient { renderer: RenderHandler, surface: Shared }
    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.renderer.clone())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Cursor::new(self.surface.clone()))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new(self.surface.clone()))
        }
    }
}

wrap_dev_tools_message_observer! {
    struct Identity { surface: Shared }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            seq: i32,
            success: i32,
            result: Option<&[u8]>,
        ) {
            if seq == 77 && success != 0 {
                let result: Value = serde_json::from_slice(result.unwrap()).unwrap();
                self.surface.borrow_mut().id =
                    result["targetInfo"]["targetId"].as_str().unwrap().into();
            }
        }
    }
}

struct Tab {
    browser: Browser,
    surface: Shared,
    _observer: Registration,
}

impl Tab {
    fn open(url: &str) -> Option<Self> {
        let surface = Shared::default();
        let mut client = TabClient::new(Paint::new(surface.clone()), surface.clone());
        let info = WindowInfo {
            windowless_rendering_enabled: 1,
            runtime_style: RuntimeStyle::ALLOY,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: 60,
            ..Default::default()
        };
        let browser = browser_host_create_browser_sync(
            Some(&info),
            Some(&mut client),
            Some(&url.into()),
            Some(&settings),
            None,
            None,
        )?;
        Some(Self::adopt(browser, surface))
    }
    fn adopt(browser: Browser, surface: Shared) -> Self {
        let host = browser.host().unwrap();
        let observer = host
            .add_dev_tools_message_observer(Some(&mut Identity::new(surface.clone())))
            .unwrap();
        host.execute_dev_tools_method(77, Some(&"Target.getTargetInfo".into()), None);
        host.set_audio_muted(1);

        Self {
            browser,
            surface,
            _observer: observer,
        }
    }

    #[cfg(target_os = "linux")]
    fn input(&self, cmd: &Value, op: &str) {
        let host = self.browser.host().unwrap();
        let int = |k: &str| cmd[k].as_i64().unwrap_or_default() as i32;
        let mouse = MouseEvent {
            x: int("x"),
            y: int("y"),
            modifiers: int("mods") as u32,
        };
        match op {
            "down" | "up" | "move" => {
                // CEF MouseEvent has no twist. Use the same owner marker as the panel's CDP input.
                let kind = match op {
                    "down" => "mousePressed",
                    "up" => "mouseReleased",
                    _ => "mouseMoved",
                };
                let m = mouse.modifiers;
                let modifiers = (m & 2) << 2 | (m & 4) >> 1 | (m & 8) >> 3 | (m & 128) >> 5;
                let buttons = (m & 16) >> 4 | (m & 32) >> 3 | (m & 64) >> 5;
                let message = json!({
                    "id": 78, "method": "Input.dispatchMouseEvent",
                    "params": {
                        "type": kind, "x": mouse.x, "y": mouse.y, "twist": 7,
                        "modifiers": modifiers, "buttons": buttons,
                        "button": cmd["button"].as_str().unwrap_or("none"),
                        "clickCount": int("clickCount").clamp(0, 3)
                    }
                });
                host.send_dev_tools_message(Some(message.to_string().as_bytes()));
            }
            "wheel" => host.send_mouse_wheel_event(Some(&mouse), int("dx"), int("dy")),
            "key" => {
                let code = int("code");
                for kind in [
                    KeyEventType::RAWKEYDOWN,
                    KeyEventType::CHAR,
                    KeyEventType::KEYUP,
                ] {
                    if kind == KeyEventType::CHAR
                        && (mouse.modifiers != 0 || !matches!(code, 8 | 9 | 13))
                    {
                        continue;
                    }
                    host.send_key_event(Some(&KeyEvent {
                        type_: kind,
                        modifiers: mouse.modifiers,
                        windows_key_code: if kind == KeyEventType::CHAR {
                            code
                        } else {
                            (code as u8).to_ascii_uppercase() as i32
                        },
                        character: code as u16,
                        ..Default::default()
                    }));
                }
            }
            "compose" | "commit" => {
                let text = cmd["text"].as_str().unwrap_or_default();
                let end = text.encode_utf16().count() as u32;
                let invalid = Range {
                    from: u32::MAX,
                    to: u32::MAX,
                };
                if op == "compose" {
                    let offset =
                        |key: &str| cmd[key].as_u64().unwrap_or(end as u64).min(end as u64) as u32;
                    host.ime_set_composition(
                        Some(&text.into()),
                        None,
                        Some(&invalid),
                        Some(&Range {
                            from: offset("selectionStart"),
                            to: offset("selectionEnd"),
                        }),
                    );
                } else {
                    host.ime_commit_text(Some(&text.into()), Some(&invalid), 0);
                }
            }
            _ => {}
        }
    }
}

fn resize(tabs: &[Tab], cmd: &Value) {
    let scale = cmd["scale"].as_f64().unwrap_or(1.).clamp(0.5, 4.) as f32;
    let side = |long: &str, short: &str, max: f32| {
        cmd[long]
            .as_i64()
            .or_else(|| cmd[short].as_i64())
            .unwrap_or(1)
            .clamp(1, (max / scale) as i64) as i32
    };
    VIEW.set(View {
        width: side("width", "w", 5120.),
        height: side("height", "h", 3200.),
        scale,
    });
    for tab in tabs {
        let host = tab.browser.host().unwrap();
        host.notify_screen_info_changed();
        host.was_resized();
    }
}

#[cfg(target_os = "linux")]
fn publish(
    file: &fs::File,
    sock: &UnixDatagram,
    viewer: &mut Option<PathBuf>,
    tabs: &[Tab],
    active: usize,
    seq: &mut u64,
) {
    let Some(tab) = tabs.get(active) else { return };
    let surface = &tab.surface;
    if !surface.borrow().pending
        || surface.borrow().pixels.is_empty()
        || surface.borrow().id.is_empty()
    {
        return;
    }
    // A stalled reader holds at most one frame. Keep replacing the pending pixels until it releases the lock.
    if file.try_lock().is_err() {
        return;
    }
    let ids = tabs
        .iter()
        .take(6)
        .map(|t| t.surface.borrow().id.clone())
        .collect::<Vec<_>>();
    let mut s = surface.borrow_mut();
    *seq += 1;
    let r = &s.dirty;
    let header = json!({
        "ids": ids, "cursor": s.cursor, "seq": *seq, "width": s.w, "height": s.h,
        "stride": 4 * s.w, "dirty": [r.x, r.y, r.width, r.height],
        "targetId": s.id, "paint": s.paint
    })
    .to_string();
    let mut h = [0u8; 512];
    h[..header.len()].copy_from_slice(header.as_bytes());
    file.write_all_at(&h, 0).unwrap();
    file.write_all_at(&s.pixels, 512).unwrap();
    file.unlock().unwrap();
    s.pending = false;
    if let Some(path) = viewer {
        if let Err(e) = sock.send_to(b"frame", path) {
            if e.kind() != std::io::ErrorKind::WouldBlock {
                *viewer = None;
                println!("viewer off");
            }
        }
    }
}

fn reply(value: Value) {
    println!("host {value}");
}

#[cfg(target_os = "linux")]
fn main() {
    run(std::ptr::null_mut());
}

pub fn run(sandbox: *mut u8) {
    api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = args::Args::new();
    let result = execute_process(Some(args.as_main_args()), None, sandbox);
    if result >= 0 {
        std::process::exit(result);
    }
    #[cfg(target_os = "linux")]
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_none());
    let profile = std::env::var("CEF_PROFILE").unwrap();
    let settings = Settings {
        windowless_rendering_enabled: 1,
        remote_debugging_port: std::env::var("PORT").unwrap().parse().unwrap(),
        cache_path: std::path::Path::new(&profile)
            .join("Default")
            .to_str()
            .unwrap()
            .into(),
        root_cache_path: profile.as_str().into(),
        persist_session_cookies: 1,
        ..Default::default()
    };
    assert_eq!(
        initialize(Some(args.as_main_args()), Some(&settings), None, sandbox),
        1
    );

    #[cfg(target_os = "linux")]
    let (file, sock, mut seq, mut viewer, mut buf) = {
        let fd = unsafe { libc::memfd_create(c"frames".as_ptr(), libc::MFD_CLOEXEC) };
        assert!(fd >= 0);
        let file = unsafe { fs::File::from_raw_fd(fd) };
        let sock = UnixDatagram::bind("events").unwrap();
        sock.set_nonblocking(true).unwrap();
        reply(json!({"memfd":format!("/proc/{}/fd/{fd}",std::process::id())}));
        (file, sock, 0, None, [0; 65536])
    };
    #[cfg(windows)]
    reply(json!({}));
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(cmd) = serde_json::from_str::<Value>(&line) else {
                break;
            };
            if tx.send(cmd).is_err() {
                break;
            }
        }
    });
    let mut tabs: Vec<Tab> = vec![];
    let mut active = 0;
    let mut creating: Option<Shared> = None;
    let mut closing: Option<Shared> = None;
    let mut quitting = false;
    loop {
        do_message_loop_work();
        let selected = tabs.get(active).map(|t| t.surface.clone());
        tabs.retain(|t| !t.surface.borrow().closed);
        active = selected
            .and_then(|s| tabs.iter().position(|t| Rc::ptr_eq(&s, &t.surface)))
            .unwrap_or(0);
        while let Some((b, s)) = POPUPS.with(|q| q.borrow_mut().pop()) {
            if s.borrow().closed {
                continue;
            }
            let tab = Tab::adopt(b, s);
            let host = tab.browser.host().unwrap();
            tabs.push(tab);
            if quitting {
                host.close_browser(1)
            } else {
                host.was_hidden(0);
                host.was_resized()
            }
        }
        if quitting {
            if tabs.is_empty() {
                break;
            }
        } else if let Some(surface) = creating.clone() {
            let s = surface.borrow();
            if s.closed || !s.id.is_empty() {
                reply(if s.closed {
                    json!({"error":true})
                } else {
                    json!({"targetId":s.id})
                });
                creating = None;
            }
        } else if let Some(surface) = &closing {
            if surface.borrow().closed {
                closing = None;
                reply(json!({"success":true}));
            }
        } else {
            let cmd = match rx.try_recv() {
                Ok(c) => c,
                Err(mpsc::TryRecvError::Empty) => Value::Null,
                Err(mpsc::TryRecvError::Disconnected) => json!({"op":"quit"}),
            };
            match cmd["op"].as_str() {
                Some("quit") => {
                    quitting = true;
                    for t in &tabs {
                        t.browser.host().unwrap().close_browser(1)
                    }
                }
                Some("create") => {
                    if let Some(tab) = Tab::open(cmd["url"].as_str().unwrap_or("about:blank")) {
                        creating = Some(tab.surface.clone());
                        tabs.push(tab);
                    } else {
                        reply(json!({"error":true}))
                    }
                }
                Some("activate" | "close") => {
                    if let Some(i) = tabs.iter().position(|t| t.surface.borrow().id == cmd["id"]) {
                        if cmd["op"] == "close" {
                            closing = Some(tabs[i].surface.clone());
                            tabs[i].browser.host().unwrap().close_browser(1);
                        } else {
                            if i != active {
                                tabs[active].browser.host().unwrap().set_focus(0)
                            }
                            active = i;
                            tabs[i].browser.host().unwrap().set_focus(1);
                            tabs[i].surface.borrow_mut().pending = true;
                            reply(json!({}));
                        }
                    } else {
                        reply(json!({"error":true}))
                    }
                }
                Some("resize") => {
                    resize(&tabs, &cmd);
                    reply(json!({}))
                }
                _ => {}
            }
        }
        #[cfg(target_os = "linux")]
        for _ in 0..64 {
            let Ok((n, addr)) = sock.recv_from(&mut buf) else {
                break;
            };
            let Ok(cmd) = serde_json::from_slice::<Value>(&buf[..n]) else {
                continue;
            };
            let Some(op) = cmd["op"].as_str() else {
                continue;
            };
            let Some(tab) = tabs.get(active) else {
                continue;
            };
            if op == "attach" {
                viewer = addr.as_pathname().map(PathBuf::from);
                println!("viewer on");
                tab.surface.borrow_mut().pending = true;
            } else if viewer.as_deref() == addr.as_pathname() && viewer.is_some() {
                if op == "detach" {
                    viewer = None;
                    println!("viewer off");
                    continue;
                }
                if cmd["target"].is_string() && cmd["target"] != tab.surface.borrow().id {
                    continue;
                }
                if op == "resize" {
                    resize(&tabs, &cmd)
                } else {
                    tab.input(&cmd, op)
                }
            }
        }
        #[cfg(target_os = "linux")]
        if !quitting {
            publish(&file, &sock, &mut viewer, &tabs, active, &mut seq)
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    shutdown();
    #[cfg(target_os = "linux")]
    fs::remove_file("events").unwrap();
    reply(json!({"shutdown":true}));
}
