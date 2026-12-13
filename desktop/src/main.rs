mod blocks;
mod call;
mod composer;
mod content;
mod conversation;
mod dock;
mod display_time;
mod engine;
mod i18n;
mod live_frame;
mod media;
mod panels;
mod protocol;
mod server;
mod shell;
mod single;
mod smoke;
mod state;
mod theme;

use gpui::{
    App, AppContext, Bounds, KeyBinding, QuitMode, TitlebarOptions, WindowBounds, WindowOptions,
    px, size,
};
use gpui_component::Root;
use std::sync::{
    Arc,
    atomic::{AtomicI32, Ordering},
};

// Match the Tauri Start Menu shortcut on Windows.
#[cfg(windows)]
pub(crate) const APP_ID: &str = "dev.tarcsweb.app";
#[cfg(not(windows))]
pub(crate) const APP_ID: &str = "dev.tarcsweb.gpui";

// Exit status the launcher reads: 0 handled, 3 chooser cancelled, 4 no window could open,
// 5 the tray's Quit (the desktop app quits with it).
pub(crate) static EXIT_CODE: AtomicI32 = AtomicI32::new(0);
pub(crate) const EXIT_CANCELLED: i32 = 3;
pub(crate) const EXIT_NO_WINDOW: i32 = 4;
pub(crate) const EXIT_QUIT_ALL: i32 = 5;

fn main() {
    #[cfg(windows)]
    {
        use windows::{Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID, core::HSTRING};
        if std::env::args_os()
            .nth(1)
            .is_some_and(|arg| arg == "--register-notifications")
        {
            if let Err(error) = shell::platform::register_notifications() {
                eprintln!("Could not register Windows notifications: {error}");
                std::process::exit(1);
            }
            return;
        }
        // SAFETY: The string lives through the call, before GPUI creates any windows.
        if let Err(error) =
            unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) }
        {
            eprintln!("Could not set the Windows app identity: {error}");
        }
    }
    #[cfg(target_os = "macos")]
    {
        // AppKit exits from terminate: after GPUI drains quit observers, bypassing main's return.
        extern "C" fn preserve_exit_code() {
            let code = EXIT_CODE.load(Ordering::Acquire);
            if code != 0 {
                // SAFETY: exit is already in progress. Avoid recursively invoking exit handlers.
                unsafe { libc::_exit(code) }
            }
        }
        // SAFETY: the callback uses only process-lifetime state.
        if unsafe { libc::atexit(preserve_exit_code) } != 0 {
            eprintln!("Could not register the desktop exit status handler");
        }
    }
    #[cfg(all(feature = "cef", target_os = "linux"))]
    live_frame::osr::entry();
    let stress = match shell::stress::Config::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let behave = match shell::behave::Config::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let choose = std::env::args().any(|arg| arg == "--choose-engine");
    if let Some(dir) = std::env::var_os("TARCSWEB_SMOKE_DIR") {
        smoke::run(dir.into());
    }
    // Stress and behave runs install their own panic hooks and read stderr themselves.
    #[cfg(unix)]
    if stress.is_none() && behave.is_none() {
        log_stderr();
    }
    // Behave and stress runs look texts up in English.
    if stress.is_none() && behave.is_none() {
        i18n::load();
    }
    // Captures and stress runs keep their own instances.
    let single = if choose || stress.is_some() || behave.is_some() {
        None
    } else {
        match single::claim() {
            single::Claim::Forwarded => return,
            single::Claim::First(focus) => Some(focus),
            single::Claim::Unavailable => None,
        }
    };
    let runtime = Arc::new(server::ServerRuntime::default());
    let app_runtime = runtime.clone();
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            // The live cards' headless Chrome must not outlive the app.
            cx.on_app_quit(|_| async { live_frame::stop() }).detach();
            #[cfg(target_os = "macos")]
            {
                let runtime = app_runtime.clone();
                cx.on_app_quit(move |_| {
                    runtime.shutdown();
                    std::future::ready(())
                })
                .detach();
            }
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            MotionPreference::watch(cx);
            cx.set_quit_mode(QuitMode::LastWindowClosed);
            cx.set_app_identity(APP_ID, "tarcsweb");
            theme::install_fonts(cx);
            cx.bind_keys([
                KeyBinding::new("escape", shell::Interrupt, Some("Tarcsweb")),
                // Inside the replay viewer Esc closes it instead of interrupting the agent.
                KeyBinding::new("escape", blocks::CloseReplay, Some("ReplayViewer")),
                KeyBinding::new("ctrl-end", shell::JumpToLatest, Some("Conversation")),
                KeyBinding::new("pageup", shell::PreviousPage, Some("Conversation")),
                KeyBinding::new("pagedown", shell::NextPage, Some("Conversation")),
            ]);

            if choose {
                engine::open_chooser(app_runtime, cx);
            } else {
                open_main(app_runtime, stress, behave, single, cx);
            }
            cx.activate(true);
        });
    runtime.shutdown();
    let code = EXIT_CODE.load(Ordering::Acquire);
    if code != 0 {
        std::process::exit(code);
    }
}

/// Copies stderr to `$XDG_STATE_HOME/tarcsweb/desktop-stderr.log`: a GPUI panic only prints there, and the tray
/// and launchers discard it. The terminal still gets every byte; a panic is also written synchronously before it unwinds.
#[cfg(unix)]
fn log_stderr() {
    use std::{
        fs::{File, OpenOptions},
        io::{Read as _, Write as _},
        os::fd::FromRawFd as _,
        path::PathBuf,
    };
    let Some(dir) = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|state| state.join("tarcsweb"))
    else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("desktop-stderr.log");
    // One old file is kept, so the log never grows past about 8 MB.
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 4 << 20) {
        let _ = std::fs::rename(&path, dir.join("desktop-stderr.1.log"));
    }
    let open = |path: &PathBuf| OpenOptions::new().create(true).append(true).open(path);
    let Ok(mut log) = open(&path) else { return };
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let _ = writeln!(log, "--- started {started} (unix s), pid {}, {}", std::process::id(), env!("CARGO_PKG_VERSION"));
    let panic_path = path.clone();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(mut log) = open(&panic_path) {
            let _ = writeln!(log, "panic: {info}\n{}", std::backtrace::Backtrace::force_capture());
        }
        default_hook(info);
    }));
    // SAFETY: plain fd calls on fds this function owns; fd 2 is swapped for the pipe only after both ends exist.
    unsafe {
        let mut fds = [0; 2];
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        let terminal = libc::dup(2);
        if terminal < 0 || libc::dup2(fds[1], 2) < 0 {
            libc::close(fds[0]);
            libc::close(fds[1]);
            return;
        }
        libc::close(fds[1]);
        let mut pipe = File::from_raw_fd(fds[0]);
        let mut terminal = File::from_raw_fd(terminal);
        let _ = std::thread::Builder::new().name("stderr-log".into()).spawn(move || {
            let mut buffer = [0_u8; 8192];
            while let Ok(read) = pipe.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                let _ = terminal.write_all(&buffer[..read]);
                let _ = log.write_all(&buffer[..read]);
            }
        });
    }
}

// The main client window; the engine chooser opens it in place when native is picked.
pub(crate) fn open_main(
    runtime: Arc<server::ServerRuntime>,
    stress: Option<shell::stress::Config>,
    behave: Option<shell::behave::Config>,
    focus: Option<async_channel::Receiver<u64>>,
    cx: &mut App,
) {
    let (width, height) = std::env::var("TARCSWEB_GPUI_SIZE")
        .ok()
        .and_then(|value| {
            let (width, height) = value.split_once('x')?;
            Some((width.parse::<u16>().ok()?, height.parse::<u16>().ok()?))
        })
        .unwrap_or((1440, 900));
    let bounds = Bounds::centered(None, size(px(f32::from(width)), px(f32::from(height))), cx);
    let result = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("tarcsweb".into()),
                ..Default::default()
            }),
            // Docks read the app id when the window appears; setting it later shows a generic icon.
            app_id: Some(APP_ID.into()),
            ..Default::default()
        },
        |window, cx| {
            let app = cx.new(|cx| shell::Desktop::new(runtime, stress, window, cx));
            if let Some(config) = behave {
                shell::behave::start(config, app.downgrade(), window, cx);
            }
            // Another start of the native client brings this window forward instead.
            if let Some(focus) = focus {
                let desktop = app.downgrade();
                window
                    .spawn(cx, async move |cx| {
                        while let Ok(generation) = focus.recv().await {
                            let _ = cx.update(|window, cx| {
                                #[cfg(target_os = "macos")]
                                cx.activate(true);
                                window.activate_window();
                                let _ = desktop.update(cx, |app, _| app.engine_ready(generation));
                            });
                        }
                    })
                    .detach();
            }
            cx.new(|cx| Root::new(app, window, cx))
        },
    );
    if let Err(error) = result {
        eprintln!("Window could not open: {error}");
        EXIT_CODE.store(EXIT_NO_WINDOW, Ordering::Release);
        cx.quit();
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
enum MotionPreference {
    #[cfg(target_os = "linux")]
    Kde(std::path::PathBuf),
    #[cfg(target_os = "linux")]
    Gnome,
    #[cfg(target_os = "macos")]
    Mac,
    #[cfg(windows)]
    Windows,
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
impl MotionPreference {
    #[cfg(target_os = "linux")]
    fn system() -> Option<Self> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let has_desktop = |name: &str| desktop.split(':').any(|part| part.eq_ignore_ascii_case(name));
        if has_desktop("KDE") {
            let config = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|path| std::path::Path::new(path).is_absolute())
                .map(std::path::PathBuf::from)
                .or_else(|| std::env::home_dir().map(|home| home.join(".config")))?;
            Some(Self::Kde(config.join("kdeglobals")))
        } else if has_desktop("GNOME") {
            Some(Self::Gnome)
        } else {
            None
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn watch(cx: &mut App) {
        #[cfg(target_os = "linux")]
        let Some(preference) = Self::system() else {
            return;
        };
        #[cfg(windows)]
        let preference = Self::Windows;
        #[cfg(target_os = "linux")]
        let mut revision = preference.kde_revision();
        let mut current = preference.read();
        if let Some(reduced) = current {
            cx.set_reduce_motion(reduced);
        }
        let background = cx.background_executor().clone();
        let (send, changes) = async_channel::bounded(1);
        let poll = cx.background_executor().spawn(async move {
            loop {
                background.timer(std::time::Duration::from_secs(2)).await;
                #[cfg(target_os = "linux")]
                if matches!(preference, Self::Kde(_)) {
                    let next_revision = preference.kde_revision();
                    if next_revision == revision {
                        continue;
                    }
                    revision = next_revision;
                }
                if let Some(reduced) = preference.read()
                    && Some(reduced) != current
                {
                    current = Some(reduced);
                    if send.send(reduced).await.is_err() {
                        break;
                    }
                }
            }
        });
        cx.spawn(async move |cx| {
            let _poll = poll;
            while let Ok(reduced) = changes.recv().await {
                cx.update(|cx| cx.set_reduce_motion(reduced));
            }
        })
        .detach();
    }

    #[cfg(target_os = "macos")]
    fn watch(cx: &mut App) {
        let preference = Self::Mac;
        let mut current = preference.read();
        if let Some(reduced) = current {
            cx.set_reduce_motion(reduced);
        }
        let background = cx.background_executor().clone();
        cx.spawn(async move |cx| {
            loop {
                background.timer(std::time::Duration::from_secs(2)).await;
                cx.update(|cx| {
                    if let Some(reduced) = preference.read()
                        && Some(reduced) != current
                    {
                        current = Some(reduced);
                        cx.set_reduce_motion(reduced);
                    }
                });
            }
        })
        .detach();
    }

    #[cfg(target_os = "linux")]
    fn kde_revision(&self) -> Option<std::time::SystemTime> {
        match self {
            Self::Kde(path) => std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok(),
            Self::Gnome => None,
        }
    }

    fn read(&self) -> Option<bool> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Kde(path) => Some(std::fs::read_to_string(path).is_ok_and(|config| {
                let mut group = "";
                let mut factor = None;
                for line in config.lines().map(str::trim) {
                    if line.starts_with('[') {
                        group = line;
                    } else if group == "[KDE]"
                        && let Some((key, value)) = line.split_once('=')
                        && key.trim() == "AnimationDurationFactor"
                    {
                        factor = value.trim().parse::<f64>().ok();
                    }
                }
                factor == Some(0.)
            })),
            #[cfg(target_os = "linux")]
            Self::Gnome => Some(std::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "enable-animations"])
                .output()
                .is_ok_and(|output| output.status.success() && output.stdout == b"false\n")),
            #[cfg(target_os = "macos")]
            Self::Mac => {
                use std::ffi::{c_char, c_void};
                type Object = *mut c_void;
                type Selector = *const c_void;
                #[cfg(target_arch = "aarch64")]
                type ObjcBool = bool;
                #[cfg(not(target_arch = "aarch64"))]
                type ObjcBool = i8;

                #[link(name = "AppKit", kind = "framework")]
                unsafe extern "C" {}

                #[link(name = "objc")]
                unsafe extern "C" {
                    fn objc_getClass(name: *const c_char) -> Object;
                    fn sel_registerName(name: *const c_char) -> Selector;
                    fn objc_msgSend();
                }

                // SAFETY: this runs on GPUI's foreground executor and uses the two AppKit method signatures.
                unsafe {
                    let shared: unsafe extern "C" fn(Object, Selector) -> Object =
                        std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
                    let reduce: unsafe extern "C" fn(Object, Selector) -> ObjcBool =
                        std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
                    let class = objc_getClass(c"NSWorkspace".as_ptr());
                    if class.is_null() {
                        return None;
                    }
                    let workspace = shared(class, sel_registerName(c"sharedWorkspace".as_ptr()));
                    (!workspace.is_null()).then(|| {
                        let selector = sel_registerName(c"accessibilityDisplayShouldReduceMotion".as_ptr());
                        i8::from(reduce(workspace, selector)) != 0
                    })
                }
            }
            #[cfg(windows)]
            Self::Windows => {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
                };
                let mut enabled = 0_i32;
                // SAFETY: SPI_GETCLIENTAREAANIMATION writes a BOOL into the supplied buffer.
                let ok = unsafe {
                    SystemParametersInfoW(
                        SPI_GETCLIENTAREAANIMATION,
                        0,
                        std::ptr::from_mut(&mut enabled).cast(),
                        0,
                    )
                };
                (ok != 0).then_some(enabled == 0)
            }
        }
    }
}
