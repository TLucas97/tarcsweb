// The view engine: which client the launcher opens, and the native (GPUI) sidecar it may start.
use crate::shell::Shell;
use serde_json::Value;
use std::path::PathBuf;
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

// Same rules as server/config.ts, plus the Windows path the shell passes as CW_CONFIG.
fn config_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CW_CONFIG").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    if cfg!(windows) && !cfg!(debug_assertions) {
        return std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("tarcsweb/config.json"));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".config")))?;
    Some(base.join("tarcsweb/config.json"))
}

// The saved engine read straight from the local file before any server answers; only decides whether the splash shows.
pub fn saved() -> Option<String> {
    let raw: Value = serde_json::from_slice(&std::fs::read(config_path()?).ok()?).ok()?;
    if raw["askEngine"] == true {
        return None;
    }
    raw["openMode"].as_str().map(str::to_owned)
}

// The GPUI client comes from the active installation or the development build.
pub fn native_bin() -> Option<PathBuf> {
    if !cfg!(any(target_os = "linux", target_os = "macos", windows)) {
        return None;
    }
    let name = if cfg!(windows) { "tarcsweb-desktop.exe" } else { "tarcsweb-desktop" };
    if let Some(install) = crate::update::source_install() {
        return Some(install.join("native").join(name)).filter(|p| p.is_file());
    }
    let beside = std::env::current_exe().ok()?.with_file_name(name);
    if beside.is_file() {
        return Some(beside);
    }
    if !cfg!(debug_assertions) {
        return None;
    }
    if let Some(path) = std::env::var_os("TARCSWEB_NATIVE_BIN").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path)).filter(|p| p.is_file());
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|root| root.join("desktop/target/release").join(name))
        .filter(|p| p.is_file())
}

// The webview window exists only while the desktop engine (or the splash, or the fallback chooser) needs it.
pub fn window(app: &tauri::AppHandle, page: &str) -> Result<WebviewWindow, String> {
    if let Some(window) = app.get_webview_window("main") {
        return Ok(window);
    }
    let shell = app.state::<Shell>();
    let origin = shell.origin();
    let navigation_app = app.clone();
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(page.into()))
        .title("tarcsweb")
        .inner_size(1200.0, 820.0)
        .disable_drag_drop_handler()
        .devtools(cfg!(debug_assertions))
        .on_navigation(move |url| {
            url.origin().ascii_serialization() == navigation_app.state::<Shell>().origin()
                || url.scheme() == "tauri"
                || url.host_str() == Some("tauri.localhost")
                // WebKitGTK also filters sandboxed srcdoc frame navigations here.
                || (cfg!(target_os = "linux") && url.as_str() == "about:srcdoc")
        })
        .on_page_load(|window, page| {
            let shell = window.state::<Shell>();
            if page.event() == tauri::webview::PageLoadEvent::Finished
                && page.url().origin().ascii_serialization() == shell.origin()
            {
                if let Some(notice) = shell.take_native_notice() {
                    if let Err(error) = window.eval(format!("window.alert({})", serde_json::json!(notice))) {
                        shell.log(&error.to_string());
                    }
                }
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    if !(cfg!(windows) && shell.attached()) {
        crate::media::install(&window, origin).map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    window
        .with_webview(|platform| {
            use gtk::prelude::*;
            // WebKitGTK zooms the whole page on a touchpad pinch; a desktop window keeps its scale.
            platform.inner().connect_event(|_, event| {
                if event.event_type() == gtk::gdk::EventType::TouchpadPinch {
                    gtk::glib::Propagation::Stop
                } else {
                    gtk::glib::Propagation::Proceed
                }
            });
        })
        .map_err(|e| e.to_string())?;
    Ok(window)
}
