#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod clipboard;
#[cfg(target_os = "linux")]
mod desktop_entry;
mod engine;
mod external;
mod media;
mod motor;
mod process;
mod shell;
mod update;

use shell::Shell;
use std::{fs, sync::atomic::Ordering};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    Manager,
};

// `--engine-gen N`: a server's view engine switch started this app to open the desktop window.
fn engine_gen(argv: &[String]) -> Option<u64> {
    let at = argv.iter().position(|arg| arg == "--engine-gen")?;
    argv.get(at + 1)?.parse().ok()
}

// Built on the main thread, only while no native client runs (that client shows its own tray).
pub(crate) fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open tarcsweb", true, None::<&str>)?;
    let desktop = MenuItem::with_id(app, "desktop", "Open in Desktop window", true, None::<&str>)?;
    let chrome = MenuItem::with_id(app, "chrome", "Open in Browser app window", true, None::<&str>)?;
    let native = MenuItem::with_id(app, "native", "Open in Native (Rust)", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, Some("CmdOrCtrl+Q"))?;
    let separator = PredefinedMenuItem::separator(app)?;
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = vec![&open, &desktop, &chrome];
    if engine::native_bin().is_some() {
        items.push(&native);
    }
    items.extend([&separator as &dyn tauri::menu::IsMenuItem<tauri::Wry>, &quit]);
    let menu = Menu::with_items(app, &items)?;
    let mut tray = TrayIconBuilder::with_id(shell::TRAY_ID).tooltip("tarcsweb").menu(&menu);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app).map(|_| ())
}

// Registered once: each tray build would otherwise add another listener.
fn tray_menu(app: &tauri::AppHandle, id: &str) {
    let app = app.clone();
    match id {
        "quit" => Shell::quit(app),
        "open" | "desktop" | "chrome" | "native" => {
            let mode = match id {
                "desktop" => Some("desktop"),
                "chrome" => Some("chrome-app"),
                "native" => Some("native"),
                _ => None,
            };
            std::thread::spawn(move || {
                let _ = app.state::<Shell>().open(&app, mode, None, true);
            });
        }
        _ => {}
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    if (std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland"))
        && (std::path::Path::new("/proc/driver/nvidia/version").exists()
            || std::path::Path::new("/sys/module/nvidia").exists())
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && std::env::var("TARCSWEB_WEBKIT_DMABUF").as_deref() != Ok("1")
    {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _| {
            let app = app.clone();
            std::thread::spawn(move || {
                if let Some(shell) = app.try_state::<Shell>() {
                    shell.set_engine_gen(engine_gen(&argv));
                    let _ = shell.launch(&app);
                }
            });
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            clipboard::read_clipboard_image,
            external::open_external,
            shell::shell_info,
            update::desktop_info,
            update::update_status,
            update::rebuild,
            update::check_update,
            update::install_update,
            update::prepare_restart,
            shell::notify_session,
            shell::apply_open_mode,
            shell::engine_choices,
            shell::choose_engine,
            shell::startup_status,
            shell::retry_startup,
            shell::quit
        ])
        .setup(|app| {
            #[cfg(target_os = "linux")]
            if let Some(appimage) = app.env().appimage {
                if let Err(error) = app.path().data_dir().and_then(|data_dir| {
                    desktop_entry::install_appimage(&data_dir, std::path::Path::new(&appimage))
                        .map_err(Into::into)
                }) {
                    eprintln!("Could not register AppImage window icons: {error}");
                }
            }
            app.manage(update::Updates::default());
            if update::source_dir().is_none() {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_process::init())?;
            }
            let motor = motor::Motor::select(&app.path().app_data_dir()?)?;
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
            let log_dir = app.path().app_log_dir()?;
            fs::create_dir_all(&log_dir)?;
            let notification_icon = if cfg!(target_os = "linux") {
                let cache = app.path().app_cache_dir()?;
                fs::create_dir_all(&cache)?;
                let path = cache.join("notification-icon.png");
                fs::write(&path, include_bytes!("../icons/128x128.png"))?;
                Some(path)
            } else {
                None
            };
            let shell = Shell::new(
                motor,
                bytes.iter().map(|b| format!("{b:02x}")).collect(),
                log_dir.join("server.log"),
                notification_icon,
            );
            shell.set_engine_gen(engine_gen(&std::env::args().collect::<Vec<_>>()));
            app.manage(shell);
            // The splash only for the desktop engine; other engines never create a webview.
            if engine::saved().as_deref() == Some("desktop") || engine_gen(&std::env::args().collect::<Vec<_>>()).is_some() {
                engine::window(app.handle(), "index.html")?;
            }
            app.on_menu_event(|app, event| tray_menu(app, event.id.as_ref()));
            if Shell::tray_available() {
                app.state::<Shell>().tray.store(true, Ordering::Release);
                // A saved native engine shows its own tray; this one waits until Tauri needs it.
                if engine::saved().is_some_and(|mode| mode != "native") {
                    app.state::<Shell>().sync_tray(app.handle());
                }
            } else {
                app.state::<Shell>()
                    .log("Tray unavailable: no appindicator library");
            }
            Shell::start(app.handle().clone());
            #[cfg(target_os = "linux")]
            update::watch_launcher(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.state::<Shell>().tray.load(Ordering::Acquire) {
                    window.state::<Shell>().sync_tray(window.app_handle());
                    let _ = window.hide();
                } else {
                    Shell::quit(window.app_handle().clone());
                }
            }
        });
    match builder.build(tauri::generate_context!()) {
        Ok(app) => app.run(|app, event| match event {
            // code None: the last window closed, which happens on purpose when another engine took over.
            tauri::RunEvent::ExitRequested { api, code: None, .. }
                if !app.state::<Shell>().exited.load(Ordering::Acquire) =>
            {
                api.prevent_exit();
            }
            tauri::RunEvent::ExitRequested { api, .. }
                if !app.state::<Shell>().exited.load(Ordering::Acquire) =>
            {
                api.prevent_exit();
                Shell::quit(app.clone());
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                let _ = app.state::<Shell>().show(app, None);
            }
            _ => {}
        }),
        Err(error) => eprintln!("Could not launch tarcsweb: {error}"),
    }
}
