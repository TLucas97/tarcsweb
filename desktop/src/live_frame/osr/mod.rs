#[cfg(debug_assertions)]
mod bench;
mod client;
mod library;

use super::{Slot, doc, input};
use cef::*;
use gpui::{AppContext, Keystroke, Modifiers, MouseButton};
use serde_json::{Map, Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
    },
    time::{Duration, Instant},
};

thread_local! {
    static STARTED: Cell<Option<bool>> = const { Cell::new(None) };
    static PENDING: Cell<usize> = const { Cell::new(0) };
    static TABS: RefCell<HashMap<i32, Active>> = RefCell::default();
}

fn runtime() -> Option<PathBuf> {
    let root = std::env::var_os("CEF_PATH")
        .map(PathBuf::from)
        .or_else(|| {
            Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache/tarcsweb-cef/cef"))
        })?;
    let root = root.canonicalize().ok()?;
    [
        "libcef.so",
        "icudtl.dat",
        "resources.pak",
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
        "v8_context_snapshot.bin",
        "locales/en-US.pak",
    ]
    .iter()
    .all(|f| root.join(f).is_file())
    .then_some(root)
}

pub(crate) fn entry() {
    if std::env::args_os().any(|v| v.as_encoded_bytes().starts_with(b"--type=")) {
        if let Some(path) = runtime()
            && library::load(&path.join("libcef.so"))
        {
            let args = args::Args::new();
            let code = execute_process(Some(args.as_main_args()), None, ptr::null_mut());
            std::process::exit(code);
        }
        std::process::exit(1);
    }
    #[cfg(debug_assertions)]
    bench::run_if_requested();
}

wrap_app! {
    struct Cards;
    impl App {
        fn on_before_command_line_processing(&self, _kind: Option<&CefString>, cmd: Option<&mut CommandLine>) {
            if let Some(cmd) = cmd {
                for flag in ["disable-gpu","no-startup-window","disable-background-networking"] {
                    cmd.append_switch(Some(&flag.into()));
                }
                cmd.append_switch_with_value(Some(&"ozone-platform".into()), Some(&"wayland".into()));
            }
        }
    }
}

fn prepare() -> Option<(PathBuf, PathBuf)> {
    let root = runtime()?;
    let cache = PathBuf::from(std::env::var_os("HOME")?).join(".cache/tarcsweb-cef/cards");
    std::fs::create_dir_all(&cache).ok()?;
    library::load(&root.join("libcef.so")).then_some((root, cache))
}

fn start(cx: &mut gpui::App, (root, cache): &(PathBuf, PathBuf)) -> Option<()> {
    let args = args::Args::new();
    let settings = Settings {
        windowless_rendering_enabled: 1,
        command_line_args_disabled: 1,
        root_cache_path: cache.to_str()?.into(),
        resources_dir_path: root.to_str()?.into(),
        locales_dir_path: root.join("locales").to_str()?.into(),
        ..Default::default()
    };
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut Cards::new()),
        ptr::null_mut(),
    ) == 0
    {
        return None;
    }
    cx.spawn(async move |cx| {
        while STARTED.get() == Some(true) {
            do_message_loop_work();
            cx.background_executor()
                .timer(Duration::from_millis(4))
                .await;
        }
    })
    .detach();
    Some(())
}

pub(super) async fn enabled(cx: &mut gpui::AsyncApp) -> Result<bool, String> {
    let choice = std::env::var("TARCSWEB_LIVE_BACKEND").unwrap_or_default();
    if choice == "chrome" {
        return Ok(false);
    }
    // Disk access and relocation can take longer than a frame. Only initialize on the main thread.
    static RUNTIME: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();
    if RUNTIME.get().is_none() {
        cx.background_spawn(async {
            RUNTIME.get_or_init(prepare);
        })
        .await;
    }
    let available = STARTED.get().unwrap_or_else(|| {
        let ok = RUNTIME
            .get()
            .and_then(Option::as_ref)
            .and_then(|paths| cx.update(|cx| start(cx, paths)))
            .is_some();
        STARTED.set(Some(ok));
        ok
    });
    if !available && choice == "cef" {
        return Err("The page is unavailable".into());
    }
    Ok(available)
}

pub(super) fn stop() {
    if STARTED.replace(Some(false)) != Some(true) {
        return;
    }
    let tabs = TABS.with_borrow_mut(std::mem::take);
    for (_, tab) in tabs {
        tab.host.close_browser(1);
    }
    // CefShutdown requires all OnBeforeClose callbacks, including aborted creations.
    let deadline = Instant::now() + Duration::from_secs(3);
    while PENDING.get() > 0 {
        if Instant::now() >= deadline {
            eprintln!("CEF cards did not close before exit");
            return;
        }
        do_message_loop_work();
    }
    shutdown();
}

type Values = Map<String, Value>;
struct State {
    slot: Arc<Slot>,
    viewport: Mutex<((f32, f32), f32)>,
    document: Mutex<String>,
    loaded: AtomicBool,
    blank: async_channel::Sender<()>,
    next: AtomicI32,
    replies: Mutex<HashMap<i32, async_channel::Sender<Option<Values>>>>,
}

struct Active {
    host: BrowserHost,
    _observer: Registration,
}

pub(super) struct Tab {
    id: i32,
    state: Arc<State>,
}

impl Drop for Tab {
    fn drop(&mut self) {
        if let Some(tab) = TABS.with_borrow_mut(|tabs| tabs.remove(&self.id)) {
            tab.host.close_browser(1);
        }
    }
}

impl Tab {
    pub(super) async fn open(
        slot: Arc<Slot>,
        document: String,
        css: (f32, f32),
        scale: f32,
        reduced: bool,
        links: Option<bool>,
        cx: &gpui::AsyncApp,
    ) -> Result<Self, String> {
        let (blank, ready) = async_channel::bounded(1);
        let state = Arc::new(State {
            blank,
            slot,
            viewport: Mutex::new((css, scale)),
            document: Mutex::default(),
            loaded: AtomicBool::new(false),
            next: AtomicI32::new(1),
            replies: Mutex::default(),
        });
        let (tx, rx) = async_channel::bounded(1);
        let mut client = client::Card::new(state.clone(), tx);
        let info = WindowInfo {
            windowless_rendering_enabled: 1,
            runtime_style: RuntimeStyle::ALLOY,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: 60,
            ..Default::default()
        };
        PENDING.set(PENDING.get() + 1);
        if browser_host_create_browser(
            Some(&info),
            Some(&mut client),
            Some(&"about:blank".into()),
            Some(&settings),
            None,
            None,
        ) == 0
        {
            PENDING.set(PENDING.get() - 1);
            return Err("The page did not load".into());
        }
        let timeout = cx.background_executor().timer(Duration::from_secs(5));
        let tab = futures_lite::future::race(
            async {
                let tab = rx.recv().await.ok()?;
                ready.recv().await.ok()?;
                Some(tab)
            },
            async {
                timeout.await;
                None
            },
        )
        .await
        .ok_or("The page did not load")?;
        tab.send("Runtime.enable", json!({}));
        tab.send("Page.enable", json!({}));
        if let Some(fixed) = links {
            let world = "tarcsweb-visual-links";
            tab.send(
                "Runtime.addBinding",
                json!({"name":"__visualLinkHost","executionContextName":world}),
            );
            tab.send("Page.addScriptToEvaluateOnNewDocument",json!({
                "worldName":world,"source":format!("{{ const fixed = {fixed}; {} }}",doc::LINK_BRIDGE)
            }));
        }
        tab.motion(reduced);
        // Navigation can overtake renderer setup and lose the prototype's first hello.
        let timeout = cx.background_executor().timer(Duration::from_secs(5));
        let binding = tab.request("Runtime.addBinding", json!({"name":"__protoHost"}), timeout);
        binding.await.ok_or("The page did not load")?;
        tab.load(&document);
        Ok(tab)
    }

    fn host(&self) -> BrowserHost {
        TABS.with_borrow(|tabs| tabs[&self.id].host.clone())
    }

    // A bridge hello can arrive from <head> before the controls it restores exist.
    pub(super) fn loaded(&self) -> bool {
        self.state.loaded.load(Ordering::Acquire)
    }

    pub(super) fn load(&self, document: &str) {
        // A data document has an opaque origin and cannot read local files.
        let data = CefString::from(&base64_encode(Some(document.as_bytes()))).to_string();
        let url = format!("data:text/html;charset=utf-8;base64,{data}");
        self.state.loaded.store(false, Ordering::Release);
        self.state.document.lock().unwrap().clone_from(&url);
        self.send("Page.navigate", json!({"url":url}));
    }

    fn send(&self, method: &str, params: Value) {
        let id = self.state.next.fetch_add(1, Ordering::Relaxed);
        self.dispatch(id, method, params);
    }

    fn dispatch(&self, id: i32, method: &str, params: Value) {
        let msg = json!({"id":id,"method":method,"params":params}).to_string();
        self.host().send_dev_tools_message(Some(msg.as_bytes()));
    }

    pub(super) fn motion(&self, reduced: bool) {
        self.send(
            "Emulation.setEmulatedMedia",
            json!({"features":[{"name":"prefers-reduced-motion",
            "value":if reduced {"reduce"} else {"no-preference"}}]}),
        );
    }

    pub(super) fn eval(&self, expression: &str) {
        self.send("Runtime.evaluate", json!({"expression":expression}));
    }

    fn request(
        &self,
        method: &str,
        params: Value,
        timeout: gpui::Task<()>,
    ) -> impl Future<Output = Option<Values>> + Send + use<> {
        let (tx, rx) = async_channel::bounded(1);
        let id = self.state.next.fetch_add(1, Ordering::Relaxed);
        self.state.replies.lock().unwrap().insert(id, tx);
        self.dispatch(id, method, params);
        let state = Arc::downgrade(&self.state);
        async move {
            let result =
                futures_lite::future::race(async { rx.recv().await.ok().flatten() }, async {
                    timeout.await;
                    None
                })
                .await;
            if let Some(state) = state.upgrade() {
                state.replies.lock().unwrap().remove(&id);
            }
            result
        }
    }

    pub(super) fn collect(
        &self,
        expression: &str,
        cx: &mut gpui::App,
    ) -> gpui::Task<Option<Values>> {
        let timeout = cx.background_executor().timer(Duration::from_secs(3));
        let reply = self.request(
            "Runtime.evaluate",
            json!({"expression":expression,"awaitPromise":true,"returnByValue":true}),
            timeout,
        );
        cx.background_spawn(async move {
            reply
                .await?
                .get("result")?
                .get("value")?
                .as_object()
                .cloned()
        })
    }

    pub(super) fn resize(&self, css: (f32, f32), scale: f32) {
        *self.state.viewport.lock().unwrap() = (css, scale);
        let host = self.host();
        host.notify_screen_info_changed();
        host.was_resized();
        host.invalidate(PaintElementType::VIEW);
    }

    pub(super) fn show(&self, running: bool, freeze: bool) {
        let host = self.host();
        host.was_hidden(i32::from(!running));
        host.set_focus(i32::from(running));
        if freeze {
            self.send(
                "Page.setWebLifecycleState",
                json!({"state":if running {"active"} else {"frozen"}}),
            );
        }
    }

    pub(super) fn mouse(
        &self,
        kind: &str,
        point: (f64, f64),
        button: Option<MouseButton>,
        clicks: usize,
        mods: Modifiers,
        wheel: (f32, f32),
    ) {
        let host = self.host();
        let (button, mask) = match button {
            Some(MouseButton::Middle) => (MouseButtonType::MIDDLE, 32),
            Some(MouseButton::Right) => (MouseButtonType::RIGHT, 64),
            Some(MouseButton::Left) => (MouseButtonType::LEFT, 16),
            _ => (MouseButtonType::LEFT, 0),
        };
        let up = kind == "mouseReleased";
        let e = MouseEvent {
            x: point.0.floor() as i32,
            y: point.1.floor() as i32,
            modifiers: flags(mods) | if up { 0 } else { mask },
        };
        match kind {
            "mouseMoved" => {
                let ((w, h), _) = *self.state.viewport.lock().unwrap();
                let leave = mask == 0 && (e.x < 0 || e.y < 0 || e.x >= w as i32 || e.y >= h as i32);
                host.send_mouse_move_event(Some(&e), i32::from(leave));
            }
            "mouseWheel" => host.send_mouse_wheel_event(
                Some(&e),
                -wheel.0.round() as i32,
                -wheel.1.round() as i32,
            ),
            _ => host.send_mouse_click_event(
                Some(&e),
                button,
                i32::from(up),
                clicks.clamp(1, 3) as i32,
            ),
        }
    }

    pub(super) fn paste(&self, text: &str) {
        self.host().ime_commit_text(Some(&text.into()), None, 0);
    }

    pub(super) fn key(&self, key: &Keystroke, down: bool) {
        let host = self.host();
        let input = input::key_input(key, down);
        let mut event = KeyEvent {
            type_: if down {
                KeyEventType::RAWKEYDOWN
            } else {
                KeyEventType::KEYUP
            },
            windows_key_code: input.key_code.into(),
            modifiers: flags(key.modifiers),
            ..Default::default()
        };
        host.send_key_event(Some(&event));
        for ch in input.text.encode_utf16() {
            event.type_ = KeyEventType::CHAR;
            event.windows_key_code = ch.into();
            event.character = ch;
            event.unmodified_character = ch;
            host.send_key_event(Some(&event));
        }
    }
}

fn flags(m: Modifiers) -> u32 {
    (m.shift as u32) << 1 | (m.control as u32) << 2 | (m.alt as u32) << 3 | (m.platform as u32) << 7
}
