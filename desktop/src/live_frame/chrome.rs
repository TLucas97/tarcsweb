#![cfg_attr(not(any(unix, windows)), allow(dead_code, unused_imports))]
// The app's own headless Chrome for live render_ui and prototype cards, driven over --remote-debugging-pipe.
use gpui::{Image, ImageFormat, RenderImage, SvgRenderer};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, PipeReader, PipeWriter, Write, pipe},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
#[cfg(not(windows))]
use std::process::Child as BrowserChild;
#[cfg(windows)]
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        JobObjects::TerminateJobObject,
        Threading::{INFINITE, WaitForSingleObject},
    },
};

const IDLE: Duration = Duration::from_secs(30);
const REPLY: Duration = Duration::from_secs(10);
// Messages waiting for the writer thread; past this a send is dropped instead of blocking the caller.
const QUEUE: usize = 1024;

// What the reader thread hands to a card: the newest frame (true when it is a settled screenshot) and the page cursor.
pub(crate) struct Slot {
    pub frame: Mutex<Option<(Arc<RenderImage>, bool)>>,
    pub cursor: Mutex<Option<String>>,
    // Messages the page's prototype bridge posted, through the `__protoHost` binding.
    pub events: Mutex<Vec<Value>>,
    pub notify: async_channel::Sender<()>,
    pub cursor_busy: AtomicBool,
    // Set when Chrome went away, so the card drops its page and can start a new one.
    pub closed: AtomicBool,
}

impl Slot {
    pub(super) fn binding(&self, params: &Value) {
        let Some(event) = params["payload"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) else { return };
        if event.get("fxLink").is_some() != (params["name"] == "__visualLinkHost") {
            return;
        }
        if let Ok(mut events) = self.events.lock() && events.len() < 256 {
            events.push(event);
        }
        let _ = self.notify.try_send(());
    }

    pub(crate) fn new(notify: async_channel::Sender<()>) -> Self {
        Self {
            frame: Mutex::new(None),
            cursor: Mutex::new(None),
            events: Mutex::new(Vec::new()),
            notify,
            cursor_busy: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        }
    }
}

#[derive(Clone)]
struct Guard {
    // The target's own frame id (a page's main frame, or an out-of-process iframe).
    frame: String,
    // A page's file, decoded and as sent; iframes and workers have none.
    own: Option<(String, String)>,
    parent: Option<String>,
}

// What a page and every iframe or worker under it auto-attach to, paused until guarded.
fn child_attach() -> Value {
    json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true,
        "filter": [{ "type": "iframe" }, { "type": "worker" }, { "type": "shared_worker" }, { "type": "service_worker" }] })
}

fn fetch_patterns() -> Value {
    json!({ "patterns": [
        { "urlPattern": "*", "resourceType": "Document", "requestStage": "Request" },
        { "urlPattern": "file://*", "requestStage": "Request" },
    ] })
}

// A file:// URL for `path`, percent-encoded as Chrome reports it.
pub(crate) fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    let path = path.to_string_lossy();
    #[cfg(windows)]
    let path = {
        let mut path = path.strip_prefix(r"\\?\").unwrap_or(&path).replace('\\', "/");
        if path.as_bytes().get(1) == Some(&b':') {
            path[..1].make_ascii_uppercase();
            url.push('/');
        }
        path
    };
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

// The URL without its fragment, percent-decoded, so two spellings of one file compare equal.
fn decoded(url: &str) -> String {
    let url = url.split('#').next().unwrap_or_default().as_bytes();
    let mut out = Vec::with_capacity(url.len());
    let mut i = 0;
    while i < url.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if url[i] == b'%' && i + 2 < url.len()
            && let (Some(h), Some(l)) = (hex(url[i + 1]), hex(url[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(url[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

enum Waiter {
    Reply(mpsc::Sender<Result<Value, String>>),
    Cursor(Arc<Slot>),
    Shot(Arc<Slot>),
}

pub(crate) struct Chrome {
    child: Mutex<Option<BrowserChild>>,
    // Bytes for the writer thread, which owns the pipe; nothing here ever blocks on Chrome.
    outgoing: mpsc::SyncSender<Vec<u8>>,
    dead: Arc<AtomicBool>,
    // This process's folder (profile and page files), removed when Chrome stops.
    dir: PathBuf,
    next: AtomicU64,
    waiters: Mutex<HashMap<u64, Waiter>>,
    routes: Mutex<HashMap<String, Arc<Slot>>>,
    loads: Mutex<HashMap<String, mpsc::Sender<()>>>,
    // Per session (a page, or an iframe or worker it started): what its requests may do.
    guards: Mutex<HashMap<String, Guard>>,
    // Frames a form is about to navigate; their next document request is refused (sandbox without allow-forms).
    forms: Mutex<std::collections::HashSet<String>>,
    pub(crate) pages_dir: PathBuf,
}

static CHROME: Mutex<Option<Arc<Chrome>>> = Mutex::new(None);
static PAGES: AtomicUsize = AtomicUsize::new(0);
static LAST_CLOSE: Mutex<Option<Instant>> = Mutex::new(None);

fn root() -> Option<PathBuf> {
    #[cfg(windows)]
    let cache = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    #[cfg(not(windows))]
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            Some(if cfg!(target_os = "macos") {
                home.join("Library/Caches")
            } else {
                home.join(".cache")
            })
        })?;
    Some(cache.join("tarcsweb-desktop").join("live-frames"))
}

#[cfg(unix)]
fn profile_owner_exited(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 only checks the given process.
    (unsafe { libc::kill(pid, 0) }) != 0
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

#[cfg(windows)]
fn profile_owner_exited(pid: u32) -> bool {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::ERROR_INVALID_PARAMETER,
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE},
    };
    // SAFETY: OpenProcess returns a new handle or null.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32);
    }
    // SAFETY: the handle is now owned and stays live during the wait.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    (unsafe { WaitForSingleObject(process.as_raw_handle(), 0) }) == WAIT_OBJECT_0
}

#[cfg(unix)]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

// Kills and reaps a child that never became a running Chrome.
#[cfg(any(unix, windows))]
struct Reap(Option<BrowserChild>);

#[cfg(any(unix, windows))]
impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(windows)]
fn find_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TARCSWEB_LIVE_CHROME").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    [
        "Google/Chrome/Application/chrome.exe",
        "Microsoft/Edge/Application/msedge.exe",
    ]
    .into_iter()
    .find_map(|app| {
        ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|dir| PathBuf::from(dir).join(app))
            .find(|path| path.is_file())
    })
}

// Same order as the server's Browser panel minus Flatpak, whose sandbox cannot take the debugging pipe.
#[cfg(unix)]
fn find_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TARCSWEB_LIVE_CHROME").map(PathBuf::from) {
        return runnable(&path).then_some(path);
    }
    if cfg!(target_os = "macos") {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        for app in [
            "Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "Applications/Chromium.app/Contents/MacOS/Chromium",
            "Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ] {
            for base in [PathBuf::from("/"), home.clone()] {
                let path = base.join(app);
                if runnable(&path) {
                    return Some(path);
                }
            }
        }
        return None;
    }
    let names = [
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
        "brave-browser",
        "microsoft-edge",
    ];
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for name in names {
        for dir in std::env::split_paths(&path_var) {
            let path = dir.join(name);
            let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            // Snap Chromium cannot read a profile under a hidden home folder.
            if runnable(&path) && !path.starts_with("/snap/") && !real.starts_with("/snap/") {
                return Some(path);
            }
        }
    }
    let opt = PathBuf::from("/opt/google/chrome/chrome");
    if runnable(&opt) {
        return Some(opt);
    }
    let playwright = PathBuf::from(std::env::var_os("HOME")?).join(".cache/ms-playwright");
    let mut builds: Vec<(u32, PathBuf)> = std::fs::read_dir(playwright)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((name.strip_prefix("chromium-")?.parse().ok()?, entry.path()))
        })
        .collect();
    builds.sort_by(|a, b| b.0.cmp(&a.0));
    builds.into_iter().find_map(|(_, dir)| {
        ["chrome-linux64/chrome", "chrome-linux/chrome"]
            .into_iter()
            .map(|sub| dir.join(sub))
            .find(|path| runnable(path))
    })
}

impl Chrome {
    // The running browser, started on first use and counted as holding one page until release().
    // `scale` is the window's; each page then emulates the device scale its card or dialog draws at.
    pub(crate) fn shared(renderer: &SvgRenderer, scale: f32) -> Result<Arc<Self>, String> {
        let mut current = CHROME.lock().map_err(|_| "Chrome lock poisoned")?;
        if let Some(chrome) = current.as_ref().filter(|chrome| chrome.alive()) {
            PAGES.fetch_add(1, Ordering::AcqRel);
            return Ok(chrome.clone());
        }
        if let Some(old) = current.take() {
            old.shutdown();
        }
        let chrome = Self::launch(renderer.clone(), scale)?;
        *current = Some(chrome.clone());
        PAGES.fetch_add(1, Ordering::AcqRel);
        Ok(chrome)
    }

    fn alive(&self) -> bool {
        !self.dead.load(Ordering::Acquire)
            && self.child.lock().is_ok_and(|mut child| {
                child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
            })
    }

    #[cfg(not(any(unix, windows)))]
    fn launch(_: SvgRenderer, _: f32) -> Result<Arc<Self>, String> {
        Err("Live cards need Linux or macOS.".into())
    }

    #[cfg(any(unix, windows))]
    fn launch(renderer: SvgRenderer, scale: f32) -> Result<Arc<Self>, String> {
        let binary = find_binary().ok_or("No Chrome or Chromium was found for live cards.")?;
        let root = root().ok_or("No cache folder for live cards.")?;
        // One folder per app process keeps separate Chrome profiles.
        for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let pid = name.to_str().and_then(|name| name.parse::<u32>().ok());
            if pid.is_some_and(|pid| pid != 0 && profile_owner_exited(pid)) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        let root = root.join(std::process::id().to_string());
        let profile = root.join("profile");
        let pages_dir = root.join("pages");
        let _ = std::fs::remove_dir_all(&pages_dir);
        std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&pages_dir).map_err(|e| e.to_string())?;
        let mut command = Command::new(&binary);
        let mut profile_arg = std::ffi::OsString::from("--user-data-dir=");
        profile_arg.push(&profile);
        command
            .args([
                "--headless=new",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--password-store=basic",
                "--use-mock-keychain",
                "--mute-audio",
                "--disable-audio-output",
                "--disable-extensions",
                "--disable-component-extensions-with-background-pages",
                "--disable-background-networking",
                "--disable-sync",
                "--disable-default-apps",
                "--disable-breakpad",
                "--disable-features=HardwareMediaKeyHandling,Translate,MediaRouter,OptimizationHints",
                "--window-size=2400,1800",
            ])
            .arg(profile_arg)
            .arg(format!("--force-device-scale-factor={}", scale.clamp(1., 4.)))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (child, pipe, reader) = spawn_browser(command)?;
        let mut child = Reap(Some(child));
        let dead = Arc::new(AtomicBool::new(false));
        let (outgoing, queue) = mpsc::sync_channel::<Vec<u8>>(QUEUE);
        let writer_dead = dead.clone();
        std::thread::Builder::new()
            .name("live-frame-write".into())
            .spawn(move || {
                let mut pipe = pipe;
                while let Ok(bytes) = queue.recv() {
                    if pipe.write_all(&bytes).is_err() {
                        writer_dead.store(true, Ordering::Release);
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let chrome = Arc::new(Self {
            child: Mutex::new(child.0.take()),
            outgoing,
            dead,
            dir: root,
            next: AtomicU64::new(1),
            waiters: Mutex::new(HashMap::new()),
            routes: Mutex::new(HashMap::new()),
            loads: Mutex::new(HashMap::new()),
            guards: Mutex::new(HashMap::new()),
            forms: Mutex::new(Default::default()),
            pages_dir,
        });
        let worker = Arc::downgrade(&chrome);
        std::thread::Builder::new()
            .name("live-frame-cdp".into())
            .spawn(move || read_loop(BufReader::new(reader), worker, renderer))
            .map_err(|e| e.to_string())?;
        chrome.call("Browser.getVersion", json!({}), None)?;
        // Like the web's sandboxed frame: no downloads, and every new page starts paused until it is known to be ours.
        chrome.call("Browser.setDownloadBehavior", json!({ "behavior": "deny" }), None)?;
        chrome.call(
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": [{ "type": "page" }] }),
            None,
        )?;
        *LAST_CLOSE.lock().map_err(|_| "lock")? = Some(Instant::now());
        std::thread::Builder::new()
            .name("live-frame-idle".into())
            .spawn(reap_when_idle)
            .map_err(|e| e.to_string())?;
        Ok(chrome)
    }

    fn write(&self, message: &Value) -> Result<(), String> {
        if self.dead.load(Ordering::Acquire) {
            return Err("Chrome stopped".into());
        }
        let mut bytes = serde_json::to_vec(message).map_err(|e| e.to_string())?;
        bytes.push(0);
        self.outgoing.try_send(bytes).map_err(|_| "Chrome is not reading".to_owned())
    }

    fn message(&self, method: &str, params: Value, session: Option<&str>) -> (u64, Value) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        (id, message)
    }

    // Fire and forget; the reply is dropped.
    pub(crate) fn send(&self, method: &str, params: Value, session: Option<&str>) {
        let (_, message) = self.message(method, params, session);
        let _ = self.write(&message);
    }

    // Blocks the calling thread until Chrome answers; call it off the UI thread.
    pub(crate) fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value, String> {
        let (id, message) = self.message(method, params, session);
        let (tx, rx) = mpsc::channel();
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.insert(id, Waiter::Reply(tx));
        }
        self.write(&message)?;
        let reply = rx.recv_timeout(REPLY).map_err(|_| format!("{method} timed out"));
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.remove(&id);
        }
        reply?
    }

    // Asks for the CSS cursor under a page point; the answer lands in the slot.
    pub(crate) fn query_cursor(&self, session: &str, slot: &Arc<Slot>, x: f64, y: f64, canvas: bool) {
        if slot.cursor_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let expression = if canvas {
            format!("(()=>{{const f=document.getElementById('canvas'),r=f.getBoundingClientRect(),d=f.contentDocument,e=d?.elementFromPoint(({x}-r.left)*f.offsetWidth/r.width,({y}-r.top)*f.offsetHeight/r.height);return e?d.defaultView.getComputedStyle(e).cursor:''}})()")
        } else {
            format!("(()=>{{const e=document.elementFromPoint({x},{y});return e?getComputedStyle(e).cursor:''}})()")
        };
        let (id, message) = self.message(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true }),
            Some(session),
        );
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.insert(id, Waiter::Cursor(slot.clone()));
        }
        if self.write(&message).is_err() {
            slot.cursor_busy.store(false, Ordering::Release);
        }
    }

    // The next load event of a session; a screencast started mid-navigation dies with the old renderer.
    pub(crate) fn on_load(&self, session: &str) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        if let Ok(mut loads) = self.loads.lock() {
            loads.insert(session.to_owned(), tx);
        }
        rx
    }

    // A screenshot at the page's own device scale, sharp where the screencast is resampled.
    pub(crate) fn capture(&self, session: &str, slot: &Arc<Slot>) {
        let (id, message) = self.message("Page.captureScreenshot", json!({ "format": "png" }), Some(session));
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.insert(id, Waiter::Shot(slot.clone()));
        }
        let _ = self.write(&message);
    }

    // Guards a page session before it navigates, and starts guarding what it opens inside.
    pub(crate) fn guard(&self, session: &str, target: &str, url: &str) -> Result<(), String> {
        if let Ok(mut guards) = self.guards.lock() {
            guards.insert(session.to_owned(), Guard { frame: target.to_owned(), own: Some((decoded(url), url.to_owned())), parent: None });
        }
        self.call("Fetch.enable", fetch_patterns(), Some(session))?;
        self.call("Target.setAutoAttach", child_attach(), Some(session))?;
        Ok(())
    }

    pub(crate) fn route(&self, session: &str, slot: Arc<Slot>) {
        if let Ok(mut routes) = self.routes.lock() {
            routes.insert(session.to_owned(), slot);
        }
    }

    // Undoes what a page opened, however far it got; an empty target or session was never created.
    pub(crate) fn close_page(&self, target: &str, session: &str) {
        if !session.is_empty() {
            if let Ok(mut routes) = self.routes.lock() {
                routes.remove(session);
            }
            if let Ok(mut loads) = self.loads.lock() {
                loads.remove(session);
            }
            if let Ok(mut guards) = self.guards.lock() {
                // The page's guard and those of every iframe or worker below it.
                let mut gone = vec![session.to_owned()];
                while let Some(next) = gone.pop() {
                    guards.remove(&next);
                    gone.extend(guards.iter().filter(|(_, g)| g.parent.as_deref() == Some(next.as_str())).map(|(s, _)| s.clone()));
                }
            }
        }
        if !target.is_empty() {
            self.send("Target.closeTarget", json!({ "targetId": target }), None);
        }
        Self::release();
    }

    pub(crate) fn release() {
        let left = PAGES
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| Some(n.saturating_sub(1)))
            .unwrap_or(0)
            .saturating_sub(1);
        if left == 0
            && let Ok(mut last) = LAST_CLOSE.lock()
        {
            *last = Some(Instant::now());
        }
    }

    // Asks Chrome to close, then kills it after 2 s; the queued request never blocks, so a stuck pipe cannot hold this up.
    fn shutdown(&self) {
        let _ = self.write(&json!({ "id": 0, "method": "Browser.close" }));
        self.dead.store(true, Ordering::Release);
        if let Some(mut child) = self.child.lock().ok().and_then(|mut child| child.take()) {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    // The pipe closed: Chrome is gone, so pending calls fail and every page's card learns it.
    fn disconnect(&self) {
        self.dead.store(true, Ordering::Release);
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.clear();
        }
        if let Ok(mut loads) = self.loads.lock() {
            loads.clear();
        }
        let slots: Vec<Arc<Slot>> = self.routes.lock().map(|mut routes| routes.drain().map(|(_, slot)| slot).collect()).unwrap_or_default();
        for slot in slots {
            slot.closed.store(true, Ordering::Release);
            let _ = slot.notify.try_send(());
        }
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.get_mut().ok().and_then(Option::take) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

// Stops Chrome on app exit.
pub(crate) fn stop() {
    if let Some(chrome) = CHROME.lock().ok().and_then(|mut current| current.take()) {
        chrome.shutdown();
    }
}

fn reap_when_idle() {
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let Ok(mut current) = CHROME.lock() else { return };
        if current.is_none() {
            return;
        }
        let idle = PAGES.load(Ordering::Acquire) == 0
            && LAST_CLOSE
                .lock()
                .ok()
                .and_then(|last| *last)
                .is_some_and(|at| at.elapsed() >= IDLE);
        if idle {
            if let Some(chrome) = current.take() {
                drop(current);
                chrome.shutdown();
            }
            return;
        }
    }
}

#[cfg(unix)]
fn spawn_browser(mut command: Command) -> Result<(BrowserChild, PipeWriter, PipeReader), String> {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};

    let (to_chrome_read, to_chrome_write) = pipe().map_err(|e| e.to_string())?;
    let (from_chrome_read, from_chrome_write) = pipe().map_err(|e| e.to_string())?;
    let fds = (to_chrome_read.as_raw_fd(), from_chrome_write.as_raw_fd());
    // SAFETY: the pipe descriptors are open and pre_exec only calls async-signal-safe functions.
    unsafe {
        command.pre_exec(move || {
            let read = libc::fcntl(fds.0, libc::F_DUPFD, 10);
            let write = libc::fcntl(fds.1, libc::F_DUPFD, 10);
            if read < 0 || write < 0 || libc::dup2(read, 3) < 0 || libc::dup2(write, 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(read);
            libc::close(write);
            #[cfg(target_os = "linux")]
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let child = command.spawn().map_err(|e| format!("Chrome did not start: {e}"))?;
    Ok((child, to_chrome_write, from_chrome_read))
}

#[cfg(windows)]
struct BrowserChild {
    process: OwnedHandle,
    job: OwnedHandle,
}

#[cfg(windows)]
impl BrowserChild {
    fn try_wait(&mut self) -> std::io::Result<Option<()>> {
        // SAFETY: process is an owned Windows process handle.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => Ok(Some(())),
            _ => Err(std::io::Error::last_os_error()),
        }
    }

    fn kill(&mut self) -> std::io::Result<()> {
        // SAFETY: job is an owned Windows job handle.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn wait(&mut self) -> std::io::Result<()> {
        // SAFETY: process is an owned Windows process handle.
        if unsafe { WaitForSingleObject(self.process.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
fn spawn_browser(mut command: Command) -> Result<(BrowserChild, PipeWriter, PipeReader), String> {
    let (to_chrome_read, to_chrome_write) = pipe().map_err(|e| e.to_string())?;
    let (from_chrome_read, from_chrome_write) = pipe().map_err(|e| e.to_string())?;
    command.arg(format!(
        "--remote-debugging-io-pipes={},{}",
        to_chrome_read.as_raw_handle() as u32,
        from_chrome_write.as_raw_handle() as u32
    ));
    let child_pipes = [to_chrome_read.as_handle(), from_chrome_write.as_handle()];
    let (process, job) = crate::server::ServerRuntime::spawn_browser_job(&command, &child_pipes)
        .map_err(|e| format!("Chrome did not start: {e}"))?;
    Ok((
        BrowserChild { process, job },
        to_chrome_write,
        from_chrome_read,
    ))
}

fn read_loop(mut reader: BufReader<PipeReader>, chrome: std::sync::Weak<Chrome>, renderer: SvgRenderer) {
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(0, &mut buffer) {
            Ok(0) | Err(_) => {
                if let Some(chrome) = chrome.upgrade() {
                    chrome.disconnect();
                }
                break;
            }
            Ok(_) => {}
        }
        if buffer.last() == Some(&0) {
            buffer.pop();
        }
        let Ok(message) = serde_json::from_slice::<Value>(&buffer) else {
            continue;
        };
        let Some(chrome) = chrome.upgrade() else { break };
        if let Some(id) = message.get("id").and_then(Value::as_u64) {
            let waiter = chrome.waiters.lock().ok().and_then(|mut w| w.remove(&id));
            match waiter {
                Some(Waiter::Reply(tx)) => {
                    let reply = match message.get("error") {
                        Some(error) => Err(error.to_string()),
                        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    let _ = tx.send(reply);
                }
                Some(Waiter::Cursor(slot)) => {
                    let cursor = message
                        .pointer("/result/result/value")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if let Ok(mut current) = slot.cursor.lock() {
                        *current = cursor;
                    }
                    slot.cursor_busy.store(false, Ordering::Release);
                    let _ = slot.notify.try_send(());
                }
                Some(Waiter::Shot(slot)) => {
                    if let Some(data) = message.pointer("/result/data").and_then(Value::as_str) {
                        publish(&slot, data, true, &renderer);
                    }
                }
                None => {}
            }
            continue;
        }
        let Some(session) = message.get("sessionId").and_then(Value::as_str) else {
            // Only auto-attached pages wait; our own attachToTarget reports here too and must stay attached.
            if message.get("method").and_then(Value::as_str) == Some("Target.attachedToTarget")
                && message["params"]["waitingForDebugger"] == true
            {
                let params = &message["params"];
                let child = params["sessionId"].as_str().unwrap_or_default();
                // A popup (it has an opener; ours never do) gets every request refused, runs, and is closed at once.
                if params.pointer("/targetInfo/openerId").and_then(Value::as_str).is_some_and(|id| !id.is_empty()) {
                    chrome.send("Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] }), Some(child));
                    chrome.send("Runtime.runIfWaitingForDebugger", json!({}), Some(child));
                    chrome.send("Target.closeTarget", json!({ "targetId": params["targetInfo"]["targetId"] }), None);
                } else {
                    chrome.send("Runtime.runIfWaitingForDebugger", json!({}), Some(child));
                    chrome.send("Target.detachFromTarget", json!({ "sessionId": child }), None);
                }
            }
            continue;
        };
        match message.get("method").and_then(Value::as_str) {
            // An iframe or worker of a guarded page: guarded the same way before it runs, then resumed.
            Some("Target.attachedToTarget") => {
                let params = &message["params"];
                let child = params["sessionId"].as_str().unwrap_or_default().to_owned();
                let parent = chrome.guards.lock().ok().is_some_and(|g| g.contains_key(session));
                if parent && params["waitingForDebugger"] == true {
                    if let Ok(mut guards) = chrome.guards.lock() {
                        let frame = params["targetInfo"]["targetId"].as_str().unwrap_or_default().to_owned();
                        guards.insert(child.clone(), Guard { frame, own: None, parent: Some(session.to_owned()) });
                    }
                    chrome.send("Fetch.enable", fetch_patterns(), Some(&child));
                    if params["targetInfo"]["type"] == "iframe" {
                        chrome.send("Page.enable", json!({}), Some(&child));
                    }
                    chrome.send("Target.setAutoAttach", child_attach(), Some(&child));
                    chrome.send("Runtime.runIfWaitingForDebugger", json!({}), Some(&child));
                }
                continue;
            }
            Some("Target.detachedFromTarget") => {
                if let (Some(child), Ok(mut guards)) = (message["params"]["sessionId"].as_str(), chrome.guards.lock()) {
                    guards.remove(child);
                }
                continue;
            }
            Some("Page.frameRequestedNavigation") => {
                let params = &message["params"];
                if params["reason"].as_str().is_some_and(|reason| reason.starts_with("formSubmission"))
                    && let (Some(frame), Ok(mut forms)) = (params["frameId"].as_str(), chrome.forms.lock())
                {
                    forms.insert(frame.to_owned());
                }
                continue;
            }
            Some("Fetch.requestPaused") => {
                let params = &message["params"];
                let guard = chrome.guards.lock().ok().and_then(|g| g.get(session).cloned());
                let raw = params.pointer("/request/url").and_then(Value::as_str).unwrap_or_default();
                let url = decoded(raw);
                let own = guard.as_ref().and_then(|g| g.own.as_ref()).is_some_and(|(page, _)| *page == url);
                let frame = params["frameId"].as_str().unwrap_or_default();
                let top = guard.as_ref().is_some_and(|g| g.own.is_some() && g.frame == frame);
                let document = params["resourceType"].as_str() == Some("Document");
                let get = params.pointer("/request/method").and_then(Value::as_str) == Some("GET");
                let form = document && chrome.forms.lock().ok().is_some_and(|mut forms| forms.remove(frame));
                let id = params["requestId"].clone();
                // A 204 cancels a navigation and leaves the frame as it was. Nested GETs still load, so embeds work as on the web;
                // link clicks in the page itself go through the bridge.
                if guard.is_none() {
                    chrome.send("Fetch.failRequest", json!({ "requestId": id, "errorReason": "BlockedByClient" }), Some(session));
                } else if document && (!get || form || (top && !own)) {
                    chrome.send("Fetch.fulfillRequest", json!({ "requestId": id, "responseCode": 204 }), Some(session));
                } else if raw.starts_with("file:") && !own {
                    chrome.send("Fetch.failRequest", json!({ "requestId": id, "errorReason": "BlockedByClient" }), Some(session));
                } else {
                    chrome.send("Fetch.continueRequest", json!({ "requestId": id }), Some(session));
                }
                continue;
            }
            // Navigations that never reach the network (about:blank, blob:, data:) put the page file back.
            Some("Page.frameNavigated") => {
                let frame = &message["params"]["frame"];
                let guard = chrome.guards.lock().ok().and_then(|g| g.get(session).cloned());
                if let (Some(guard), Some(id), Some(url)) = (guard, frame["id"].as_str(), frame["url"].as_str()) {
                    if let Some((page, sent)) = guard.own.filter(|_| guard.frame == id) {
                        if decoded(url) != page {
                            chrome.send("Page.navigate", json!({ "url": sent }), Some(session));
                        }
                    } else if !matches!(url, "about:blank" | "about:srcdoc") {
                        chrome.send("Page.navigate", json!({ "url": "about:blank", "frameId": id }), Some(session));
                    }
                }
                continue;
            }
            Some("Page.screencastFrame") => {}
            Some("Runtime.bindingCalled") => {
                let slot = chrome.routes.lock().ok().and_then(|r| r.get(session).cloned());
                if let Some(slot) = slot {
                    slot.binding(&message["params"]);
                }
                continue;
            }
            Some("Page.loadEventFired") => {
                if let Some(tx) = chrome.loads.lock().ok().and_then(|mut l| l.remove(session)) {
                    let _ = tx.send(());
                }
                continue;
            }
            _ => continue,
        }
        let params = &message["params"];
        if let Some(ack) = params.get("sessionId") {
            chrome.send("Page.screencastFrameAck", json!({ "sessionId": ack }), Some(session));
        }
        let slot = chrome.routes.lock().ok().and_then(|r| r.get(session).cloned());
        let (Some(slot), Some(data)) = (slot, params.get("data").and_then(Value::as_str)) else {
            continue;
        };
        publish(&slot, data, false, &renderer);
    }
}

fn publish(slot: &Slot, data: &str, settled: bool, renderer: &SvgRenderer) {
    let Some(bytes) = base64(data) else { return };
    if let Ok(frame) = Image::from_bytes(ImageFormat::Png, bytes).to_image_data(renderer.clone()) {
        if let Ok(mut current) = slot.frame.lock() {
            *current = Some((frame, settled));
        }
        let _ = slot.notify.try_send(());
    }
}

pub(super) fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}
