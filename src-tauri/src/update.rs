use crate::shell::Shell;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

pub fn source_install() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "linux") {
        let install = std::path::PathBuf::from(std::env::var_os("TARCSWEB_INSTALL")?);
        let executable = std::env::current_exe().ok()?;
        return (install.join("tauri/tarcsweb").canonicalize().ok()? == executable)
            .then_some(install);
    }
    None
}

pub fn source_dir() -> Option<std::path::PathBuf> {
    source_install()?;
    std::env::var_os("TARCSWEB_SOURCE_DIR").map(Into::into)
}

pub fn rebuild_source() -> Option<std::path::PathBuf> {
    source_dir().filter(|path| {
        path.is_dir() && std::env::var_os("TARCSWEB_LAUNCH_SOCKET").is_some()
    })
}

fn startup_failure() -> Option<Value> {
    source_install()?;
    let path = std::env::var_os("TARCSWEB_BUILD_STATUS")?;
    let value: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (value["phase"] == "failed").then_some(value)
}

pub fn report_startup_failure(app: &tauri::AppHandle) {
    if let Some(status) = startup_failure() {
        app.state::<Updates>().report(app, status);
    }
}

#[cfg(target_os = "linux")]
pub fn watch_launcher(app: tauri::AppHandle) {
    use std::io::BufRead;
    if source_install().is_none() {
        return;
    }
    std::thread::spawn(move || {
        let mut restarting = false;
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(status) = message.get("status") {
                restarting = status["phase"] == "restarting";
                app.state::<Updates>().report(&app, status.clone());
            }
            match message["command"].as_str() {
                Some("quit") => break,
                Some("focus") => {
                    let _ = app.state::<Shell>().launch(&app);
                }
                _ => {}
            }
        }
        if restarting {
            app.state::<Shell>().stop_for_restart(&app);
            app.exit(0);
        } else {
            Shell::quit(app);
        }
    });
}

#[derive(Default)]
struct Outbox {
    seq: u64,
    sender: Option<std::sync::mpsc::Sender<Value>>,
}

#[derive(Default)]
pub struct Updates {
    busy: AtomicBool,
    status: Mutex<Value>,
    release: Mutex<Option<Update>>,
    outbox: Mutex<Outbox>,
}

impl Updates {
    fn claim(&self) -> Result<(), String> {
        self.busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| "An update is already running".into())
    }

    fn report(&self, app: &tauri::AppHandle, status: Value) {
        if let Ok(mut current) = self.status.lock() {
            *current = status.clone();
        }
        let _ = app.emit_to("main", "desktop-update", status.clone());
        // A Chrome window the server opened sees the same status through the server.
        // One thread posts them in order, each with a rising seq so the server can drop stale ones.
        if let Ok(mut outbox) = self.outbox.lock() {
            outbox.seq += 1;
            let mut body = status;
            if let Some(fields) = body.as_object_mut() {
                fields.insert("seq".into(), outbox.seq.into());
            }
            let sender = outbox.sender.get_or_insert_with(|| {
                let (sender, receiver) = std::sync::mpsc::channel::<Value>();
                let handle = app.clone();
                std::thread::spawn(move || {
                    for status in receiver {
                        let _ = handle.state::<Shell>().request("/api/shell/update", Some(status));
                    }
                });
                sender
            });
            if sender.send(body).is_err() {
                outbox.sender = None;
            }
        }
    }

    fn finish(&self, app: &tauri::AppHandle, result: &Result<(), String>) {
        if let Err(error) = result {
            self.report(app, json!({ "phase": "failed", "message": error }));
        }
        self.busy.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub fn desktop_info(app: tauri::AppHandle) -> Value {
    let source = source_dir();
    let versions_path = source_install().map(|dir| dir.join("versions.json"))
        .or_else(|| app.path().resource_dir().ok().map(|dir| dir.join("app/versions.json")));
    let parts = versions_path
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_default();
    let shell = &parts["tauri"];
    let commit = shell["commit"].as_str().map(|commit| commit.chars().take(12).collect::<String>());
    json!({
        "version": app.package_info().version.to_string(),
        "kind": if source_install().is_some() { "source" } else { "release" },
        "sourceDir": source, "commit": commit,
        "dirty": shell["dirty"].as_bool().unwrap_or(false),
        "parts": parts, "canRebuild": rebuild_source().is_some(),
    })
}

#[tauri::command]
pub fn update_status(updates: tauri::State<Updates>) -> Result<Value, String> {
    updates.status.lock().map(|s| s.clone()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rebuild(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Err("Source rebuild is supported only on Linux".into())
    }
    #[cfg(target_os = "linux")]
    tauri::async_runtime::spawn_blocking(move || {
        use std::{io::{BufRead, BufReader, Write}, os::unix::net::UnixStream};
        let updates = app.state::<Updates>();
        updates.claim()?;
        let result = (|| {
            rebuild_source().ok_or("Launch tarcsweb from the source launcher to rebuild")?;
            let socket = std::env::var_os("TARCSWEB_LAUNCH_SOCKET").ok_or("Launcher unavailable")?;
            let mut stream = UnixStream::connect(socket).map_err(|e| e.to_string())?;
            stream.write_all(b"rebuild\n").map_err(|e| e.to_string())?;
            for line in BufReader::new(stream).lines() {
                let status: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                if status["phase"] == "failed" {
                    return Err(status["message"].as_str().unwrap_or("Rebuild failed").to_owned());
                }
                if status["phase"] == "restarting" {
                    return Ok(());
                }
            }
            Err("Launcher closed the rebuild request".into())
        })();
        updates.finish(&app, &result);
        result
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn check_update(app: tauri::AppHandle) -> Result<(), String> {
    if source_install().is_some() {
        return Err("Source builds cannot use release updates".into());
    }
    let updates = app.state::<Updates>();
    updates.claim()?;
    updates.report(&app, json!({ "phase": "checking" }));
    let result = async {
        let handle = app.clone();
        let update = app.updater_builder().on_before_exit(move || {
            handle.state::<Shell>().stop_for_restart(&handle);
            handle.cleanup_before_exit();
        }).build().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
        let status = match &update {
            Some(update) => json!({ "phase": "available", "version": update.version }),
            None => json!({ "phase": "latest" }),
        };
        *updates.release.lock().map_err(|e| e.to_string())? = update;
        updates.report(&app, status);
        Ok(())
    }.await;
    updates.finish(&app, &result);
    result
}

#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    if source_install().is_some() {
        return Err("Source builds cannot use release updates".into());
    }
    let updates = app.state::<Updates>();
    updates.claim()?;
    let result = async {
        let update = updates.release.lock().map_err(|e| e.to_string())?.take().ok_or("Check for updates first")?;
        updates.report(&app, json!({ "phase": "downloading", "progress": 0 }));
        let mut downloaded = 0u64;
        let bytes = update.download(|chunk, total| {
            downloaded += chunk as u64;
            updates.report(&app, json!({ "phase": "downloading",
                "progress": total.filter(|n| *n > 0).map(|n| (downloaded.saturating_mul(100) / n).min(100)) }));
        }, || {}).await.map_err(|e| e.to_string())?;
        updates.report(&app, json!({ "phase": "installing" }));
        update.install(bytes).map_err(|e| e.to_string())?;
        updates.report(&app, json!({ "phase": "restarting" }));
        Ok(())
    }.await;
    updates.finish(&app, &result);
    result
}

#[tauri::command]
pub async fn prepare_restart(app: tauri::AppHandle) -> Result<(), String> {
    if source_install().is_some() {
        return Err("Source builds cannot use release updates".into());
    }
    tauri::async_runtime::spawn_blocking(move || app.state::<Shell>().stop_for_restart(&app))
        .await.map_err(|e| e.to_string())
}

pub async fn run_server_update(app: tauri::AppHandle, install: bool) {
    let result = if install {
        async {
            install_update(app.clone()).await?;
            prepare_restart(app.clone()).await?;
            app.request_restart();
            Ok(())
        }
        .await
    } else {
        check_update(app.clone()).await
    };
    if let Err(error) = result {
        let updates = app.state::<Updates>();
        let reported = updates.status.lock().is_ok_and(|status| {
            status["phase"] == "failed" && status["message"].as_str() == Some(error.as_str())
        });
        if !reported {
            updates.report(&app, json!({ "phase": "failed", "message": error }));
        }
    }
}
