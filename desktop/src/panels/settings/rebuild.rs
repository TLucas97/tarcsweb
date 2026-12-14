use crate::i18n::{tr, trf};
use super::*;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};
use tungstenite::{Message, client::IntoClientRequest};

#[derive(Default)]
pub(super) struct DesktopUpdates {
    endpoint: Option<(u16, u16)>,
    commands: Option<async_channel::Sender<&'static str>>,
    snapshot: Option<DesktopSnapshot>,
    disconnected: bool,
    _task: Option<gpui::Task<()>>,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum DesktopUpdateEvent {
    #[serde(rename = "desktop-shell")]
    Snapshot(DesktopSnapshot),
    #[serde(rename = "desktop-shell-unavailable")]
    Unavailable,
}

#[derive(Deserialize)]
struct DesktopSnapshot {
    build: DesktopBuild,
    status: DesktopStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesktopBuild {
    version: String,
    kind: BuildKind,
    can_rebuild: bool,
    parts: HashMap<String, PartVersion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum BuildKind {
    Source,
    Release,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PartVersion {
    commit: String,
    dirty: bool,
    built_at: String,
}

#[derive(Deserialize)]
#[serde(tag = "phase", rename_all = "lowercase")]
enum DesktopStatus {
    Idle,
    Checking,
    Available { version: String },
    Latest,
    Building,
    Downloading { progress: Option<u32> },
    Installing,
    Restarting,
    Failed { message: Option<String> },
}

impl DesktopUpdates {
    fn listen(
        port: u16,
        web_port: u16,
        commands: async_channel::Receiver<&'static str>,
        events: async_channel::Sender<DesktopUpdateEvent>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let timeout = Duration::from_secs(3);
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&address, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let mut request = format!("ws://127.0.0.1:{port}/ws?desktop-install=1").into_client_request()?;
        request.headers_mut().insert("Origin", format!("http://127.0.0.1:{web_port}").parse()?);
        let (mut socket, _) = tungstenite::client(request, stream)?;
        socket.get_ref().set_read_timeout(Some(Duration::from_millis(100)))?;
        socket.send(Message::Text(json!({ "type": "desktop-shell-status" }).to_string().into()))?;
        while !commands.is_closed() {
            if let Ok(command) = commands.try_recv() {
                socket.send(Message::Text(json!({ "type": command }).to_string().into()))?;
            }
            match socket.read() {
                Ok(Message::Text(frame)) => {
                    let event = serde_json::from_str(&frame)?;
                    let unavailable = matches!(event, DesktopUpdateEvent::Unavailable);
                    if events.send_blocking(event).is_err() || unavailable {
                        return Ok(());
                    }
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(err))
                    if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok(())
    }
}

impl SettingsDialog {
    pub(super) fn connect_desktop_updates(&mut self, cx: &mut Context<Self>) {
        let connection = self.desktop.read(cx).store.connection;
        let crate::state::ConnectionState::Connected { port, web_port, .. } = connection else {
            self.desktop_updates.commands = None;
            self.desktop_updates._task = None;
            self.desktop_updates.endpoint = None;
            self.desktop_updates.disconnected = self.desktop_updates.snapshot.is_some();
            return;
        };
        if self.desktop_updates.endpoint == Some((port, web_port)) {
            return;
        }
        let (commands, receive_commands) = async_channel::bounded(1);
        let (events, receive_events) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = DesktopUpdates::listen(port, web_port, receive_commands, events);
        });
        self.desktop_updates = DesktopUpdates {
            endpoint: Some((port, web_port)),
            commands: Some(commands),
            _task: Some(cx.spawn(async move |view, cx| {
                while let Ok(event) = receive_events.recv().await {
                    let DesktopUpdateEvent::Snapshot(snapshot) = event else { return };
                    if view.update(cx, |view, cx| {
                        view.desktop_updates.snapshot = Some(snapshot);
                        cx.notify();
                    }).is_err() {
                        return;
                    }
                }
                let _ = view.update(cx, |view, cx| {
                    view.desktop_updates.commands = None;
                    view.desktop_updates.disconnected = true;
                    cx.notify();
                });
            })),
            ..DesktopUpdates::default()
        };
    }

    pub(super) fn desktop_updates_section(&self, app: &Desktop, cx: &Context<Self>) -> gpui::Div {
        let updates = &self.desktop_updates;
        let Some(DesktopSnapshot { build, status }) = &updates.snapshot else {
            #[cfg(target_os = "linux")]
            if let Some(source) = self.rebuild_section(app) {
                return source;
            }
            return panes::card(app)
                .child(trf("Version {version}", &[("version", &env!("CARGO_PKG_VERSION"))]));
        };
        let source = matches!(build.kind, BuildKind::Source);
        let (label, pending, feedback) = match status {
            DesktopStatus::Idle if source => (tr("Rebuild from source").into(), false, None),
            DesktopStatus::Idle => (tr("Check for updates").into(), false, None),
            DesktopStatus::Checking => (tr("Checking…").into(), true, None),
            DesktopStatus::Available { version } => (
                tr("Update and restart").into(), false, Some(trf("Version {version} available", &[("version", &version)])),
            ),
            DesktopStatus::Latest => (tr("Check for updates").into(), false, Some(tr("Up to date").into())),
            DesktopStatus::Building => (tr("Rebuilding…").into(), true, None),
            DesktopStatus::Downloading { progress } => (
                progress.map_or_else(|| tr("Downloading…").into(), |p| trf("Downloading… {n}%", &[("n", &p)])),
                true, None,
            ),
            DesktopStatus::Installing => (tr("Installing…").into(), true, None),
            DesktopStatus::Restarting => (tr("Restarting…").into(), true, None),
            DesktopStatus::Failed { message } => (
                tr("Try again").into(), false, Some(message.clone().unwrap_or_else(|| {
                    if source { tr("Rebuild failed") } else { tr("Update failed") }.into()
                })),
            ),
        };
        let command = if source {
            "desktop-shell-rebuild"
        } else if matches!(status, DesktopStatus::Available { .. }) {
            "desktop-shell-install-update"
        } else {
            "desktop-shell-check-update"
        };
        let disconnected = updates.disconnected && !matches!(status, DesktopStatus::Restarting);
        let feedback = if disconnected { Some(tr("Disconnected").into()) } else { feedback };
        let view = cx.weak_entity();
        panes::card(app)
            .when(!build.version.is_empty(), |card| card.child(
                trf("Version {version}", &[("version", &build.version)]),
            ))
            .when(!source || (cfg!(target_os = "linux") && build.can_rebuild), |card| {
                // The row keeps the button at its content width; the default size keeps it from looking squashed.
                card.child(div().flex().child(
                    Button::new("desktop-update")
                        .outline()
                        .px(px(14.))
                        .label(label)
                        .disabled(pending || disconnected)
                        .when(!pending && !disconnected, |button| button.cursor_pointer())
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, _| {
                                if let Some(commands) = &view.desktop_updates.commands {
                                    let _ = commands.try_send(command);
                                }
                            });
                        }),
                ))
            })
            .children(feedback.map(|message| {
                panes::hint(app, message)
                    .id("desktop-update-status")
                    .role(Role::Status)
                    .when(disconnected || matches!(status, DesktopStatus::Failed { .. }), |status| {
                        status.text_color(app.palette.red)
                    })
            }))
            .child(build.versions(app))
    }
}

impl DesktopBuild {
    fn versions(&self, app: &Desktop) -> gpui::Div {
        let mut records = self.parts.values();
        let mismatch = records.next().is_some_and(|first| {
            records.any(|part| part.commit != first.commit || part.dirty != first.dirty)
        });
        let row = |name: &str, commit: String, date: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(panes::hint(app, name.to_owned()).w(px(86.)).flex_shrink_0())
                .child(panes::hint(app, commit).flex_1())
                .child(panes::hint(app, date).w(px(130.)).flex_shrink_0())
        };
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .when(mismatch, |list| {
                list.child(panes::hint(app, tr("Versions differ")).text_color(app.palette.red))
            })
            .child(row(tr("Component"), tr("Commit").into(), tr("Built (UTC)").into()))
            .children([
                ("server", tr("Server")),
                ("web", tr("Web")),
                ("tauri", "Tauri"),
                ("native", tr("Native")),
            ].into_iter().map(|(key, name)| {
                let Some(part) = self.parts.get(key) else {
                    return row(name, tr("Unknown").into(), String::new());
                };
                let mut commit: String = part.commit.chars().take(12).collect();
                if part.dirty {
                    commit.push_str(tr(" · Modified"));
                }
                let date: String = part.built_at.chars().take(16).collect();
                row(name, commit, date.replace('T', " "))
            }))
    }
}

#[cfg(target_os = "linux")]
use std::{
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
};

#[cfg(target_os = "linux")]
fn build_status() -> Option<serde_json::Value> {
    let path = env::var_os("TARCSWEB_BUILD_STATUS")?;
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[derive(Default)]
#[cfg(target_os = "linux")]
pub(in crate::panels) struct Rebuild {
    checkout: Option<Checkout>,
    phase: Phase,
    log: Option<PathBuf>,
}

#[cfg(target_os = "linux")]
struct Checkout {
    commit: Option<String>,
    dirty: bool,
}

#[cfg(target_os = "linux")]
impl Checkout {
    fn read() -> Option<Self> {
        let socket = env::var_os("TARCSWEB_LAUNCH_SOCKET")?;
        if !std::path::Path::new(&socket).exists() {
            return None;
        }
        let path = PathBuf::from(env::var_os("TARCSWEB_INSTALL")?).join("versions.json");
        let versions: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let version = &versions["native"];
        Some(Self {
            commit: version["commit"].as_str().map(|commit| commit.chars().take(12).collect()),
            dirty: version["dirty"].as_bool().unwrap_or(false),
        })
    }
}

#[derive(Default)]
#[cfg(target_os = "linux")]
enum Phase {
    #[default]
    Idle,
    Building(String),
    Restarting,
    Failed(String),
}

#[cfg(target_os = "linux")]
impl Phase {
    fn pending(&self) -> bool {
        matches!(self, Self::Building(_) | Self::Restarting)
    }
}

#[cfg(target_os = "linux")]
enum Update {
    Log(PathBuf),
    Phase(Phase),
}

#[cfg(target_os = "linux")]
impl Desktop {
    pub(super) fn refresh_rebuild_info(&self, cx: &mut Context<Self>) {
        let read = cx.background_spawn(async { (Checkout::read(), build_status()) });
        cx.spawn(async move |desktop, cx| {
            let (checkout, status) = read.await;
            let _ = desktop.update(cx, |app, cx| {
                let rebuild = &mut app.panel_ui.rebuild;
                rebuild.checkout = checkout;
                if matches!(rebuild.phase, Phase::Idle)
                    && let Some(status) = status.filter(|status| status["phase"] == "failed")
                {
                    rebuild.phase = Phase::Failed(status["message"].as_str().unwrap_or(tr("Rebuild failed")).into());
                    rebuild.log = status["logPath"].as_str().map(PathBuf::from);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rebuild_from_source(&mut self, cx: &mut Context<Self>) {
        let rebuild = &mut self.panel_ui.rebuild;
        if rebuild.checkout.is_none() || rebuild.phase.pending() {
            return;
        }
        rebuild.phase = Phase::Building(tr("Starting build…").into());
        rebuild.log = None;
        cx.notify();

        let (send, receive) = async_channel::unbounded();
        std::thread::spawn(move || {
            if let Err(error) = Rebuild::run(&send) {
                let _ = send.try_send(Update::Phase(Phase::Failed(error.to_string())));
            }
        });
        cx.spawn(async move |desktop, cx| {
            while let Ok(update) = receive.recv().await {
                if desktop
                    .update(cx, |app, cx| {
                        let rebuild = &mut app.panel_ui.rebuild;
                        match update {
                            Update::Log(path) => rebuild.log = Some(path),
                            Update::Phase(phase) => rebuild.phase = phase,
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
impl Rebuild {
    fn run(send: &async_channel::Sender<Update>) -> io::Result<()> {
        let path = env::var_os("TARCSWEB_LAUNCH_SOCKET")
            .ok_or_else(|| io::Error::other(tr("Launch tarcsweb from the source launcher to rebuild")))?;
        let mut socket = UnixStream::connect(path)?;
        socket.write_all(b"rebuild\n")?;
        for line in BufReader::new(socket).lines() {
            let status: serde_json::Value = serde_json::from_str(&line?)?;
            if let Some(path) = status["logPath"].as_str() {
                let _ = send.try_send(Update::Log(path.into()));
            }
            let message = status["message"].as_str();
            match status["phase"].as_str() {
                Some("building") => {
                    let _ = send.try_send(Update::Phase(Phase::Building(message.unwrap_or(tr("Building…")).into())));
                }
                Some("restarting") => {
                    let _ = send.try_send(Update::Phase(Phase::Restarting));
                    return Ok(());
                }
                Some("failed") => return Err(io::Error::other(message.unwrap_or(tr("Rebuild failed")))),
                _ => {}
            }
        }
        Err(io::Error::other(tr("Launcher closed the rebuild request")))
    }
}

#[cfg(target_os = "linux")]
impl SettingsDialog {
    pub(super) fn rebuild_section(&self, app: &Desktop) -> Option<gpui::Div> {
        let rebuild = &app.panel_ui.rebuild;
        let checkout = rebuild.checkout.as_ref()?;
        let commit = checkout.commit.as_deref().unwrap_or(tr("Commit unavailable"));
        let dirty = if checkout.dirty {
            tr(" with uncommitted changes")
        } else {
            ""
        };
        let pending = rebuild.phase.pending();
        let (label, status) = match &rebuild.phase {
            Phase::Idle => (tr("Rebuild from source"), None),
            Phase::Building(line) => (tr("Rebuilding…"), Some(line.as_str())),
            Phase::Restarting => (
                tr("Restarting…"),
                Some(tr("The desktop app is restarting with the new build.")),
            ),
            Phase::Failed(error) => (tr("Try again"), Some(error.as_str())),
        };
        let desktop = self.desktop.downgrade();
        Some(
            panes::card(app)
                .child(trf("Version {version}", &[("version", &env!("CARGO_PKG_VERSION"))]))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Button::new("rebuild-desktop")
                                .outline()
                                .px(px(14.))
                                .label(label)
                                .disabled(pending)
                                .when(!pending, |button| button.cursor_pointer())
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        desktop.update(cx, |app, cx| app.rebuild_from_source(cx));
                                }),
                        )
                        .child(panes::hint(app, format!("{commit}{dirty}"))),
                )
                .children(status.map(|message| {
                    panes::hint(app, message.to_owned())
                        .id("rebuild-status")
                        .role(Role::Status)
                        .when(matches!(rebuild.phase, Phase::Failed(_)), |status| {
                            status.text_color(app.palette.red)
                        })
                }))
                .children(
                    rebuild
                        .log
                        .as_ref()
                        .map(|path| panes::hint(app, trf("Log: {path}", &[("path", &path.display())]))),
                ),
        )
    }
}
