use super::{Endpoint, ServerError, Socket, explicit_port, identifies, serves_web, websocket};
use crate::protocol::ClientMessage;
use async_channel::{Receiver, Sender};
use std::{
    env,
    net::{Ipv4Addr, TcpListener},
    path::{self, Path, PathBuf},
    process::Command,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tungstenite::WebSocket;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::JobChild as Child;
#[cfg(not(windows))]
use std::process::{Child, Stdio};

const PROBE_PORTS: [u16; 2] = [24817, 24816];

#[derive(Default)]
pub struct ServerRuntime {
    owned: Mutex<Option<OwnedServer>>,
    stopping: AtomicBool,
    pub(super) admission: Mutex<()>,
}

impl ServerRuntime {
    pub(crate) fn try_send(
        &self,
        outgoing: &Sender<ClientMessage>,
        request: ClientMessage,
    ) -> bool {
        let _admission = self
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        outgoing.try_send(request).is_ok()
    }

    #[cfg(windows)]
    pub(crate) fn spawn_browser_job(
        command: &Command,
        pipes: &[std::os::windows::io::BorrowedHandle<'_>],
    ) -> std::io::Result<(
        std::os::windows::io::OwnedHandle,
        std::os::windows::io::OwnedHandle,
    )> {
        Child::spawn(command, pipes).map(Child::into_handles)
    }

    pub(super) fn connect(
        &self,
        receiver: &Receiver<ClientMessage>,
    ) -> Result<(Endpoint, WebSocket<Socket>), ServerError> {
        let mut owned = self
            .owned
            .lock()
            .map_err(|_| "Server lifecycle lock failed")?;
        if self.stopping.load(Ordering::Acquire) {
            return Err("The application is closing".into());
        }
        if let Some(child) = owned.as_mut() {
            if child.child.try_wait()?.is_none() {
                return attach(child.port, true);
            }
            *owned = None;
        }
        if let Ok(url) = std::env::var("TARCSWEB_WS_URL") {
            return attach(explicit_port(&url)?, false);
        }
        let isolated = std::env::var("TARCSWEB_SERVER_PORT")
            .ok()
            .map(|port| port.parse::<u16>())
            .transpose()?;
        if isolated == Some(0) {
            return Err("TARCSWEB_SERVER_PORT must be a nonzero port".into());
        }
        let candidates = isolated
            .as_ref()
            .map_or(PROBE_PORTS.as_slice(), std::slice::from_ref);
        for &port in candidates {
            if let Ok(connection) = attach(port, false) {
                return Ok(connection);
            }
        }
        let port = if let Some(port) = isolated {
            port
        } else {
            (24816..=24836)
                .find(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok())
                .ok_or("No free tarcsweb port")?
        };
        if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err() {
            return Err(format!("Port {port} is in use by another listener").into());
        }
        let mut child = OwnedServer::spawn(port)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline
            && !receiver.is_closed()
            && !self.stopping.load(Ordering::Acquire)
        {
            if let Some(status) = child.child.try_wait()? {
                return Err(format!("Node exited before it was ready ({status})").into());
            }
            if let Ok(connection) = attach(port, true) {
                *owned = Some(child);
                return Ok(connection);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(format!("The server did not come up on port {port}").into())
    }

    // Another engine took over: leave the owned server running for it.
    pub fn release(&self) {
        if let Ok(mut owned) = self.owned.lock()
            && let Some(server) = owned.take()
        {
            #[cfg(windows)]
            if let Err(error) = server.leave_running() {
                eprintln!("Could not release the tarcsweb server: {error}");
            }
            #[cfg(not(windows))]
            std::mem::forget(server);
        }
    }

    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        if let Ok(mut child) = self.owned.lock() {
            drop(child.take());
        }
    }
}

fn attach(port: u16, owned: bool) -> Result<(Endpoint, WebSocket<Socket>), ServerError> {
    identifies(port)?;
    let socket = websocket(port, port).or_else(|error| {
        if port == 24817 {
            websocket(port, 24816)
        } else {
            Err(error)
        }
    })?;
    let web_port =
        if port == 24817 && !serves_web(port) && identifies(24816).is_ok() && serves_web(24816) {
            24816
        } else {
            port
        };
    Ok((
        Endpoint {
            port,
            web_port,
            owned,
        },
        socket,
    ))
}

struct OwnedServer {
    child: Child,
    port: u16,
    #[cfg(windows)]
    released: bool,
}

impl OwnedServer {
    fn spawn(port: u16) -> Result<Self, ServerError> {
        let executable = env::current_exe().ok();
        let beside_exe = executable.as_deref().and_then(Path::parent);
        let root = Self::server_root(beside_exe)?;
        let mut command = Command::new(Self::node_path(beside_exe)?);
        command
            .arg(root.join("server/boot.ts"))
            .current_dir(&root)
            .env("CW_PORT", port.to_string())
            .env(
                "CW_ORIGINS",
                format!("http://127.0.0.1:{port},http://localhost:{port}"),
            )
            .env("CW_SHELL", "service")
            .env_remove("CW_SHELL_TOKEN")
            .env_remove("CW_ACTIVATION_PIPE");
        #[cfg(not(windows))]
        command.stdin(Stdio::null());
        #[cfg(windows)]
        for (key, base, path) in [
            ("CW_CONFIG", "APPDATA", "tarcsweb/config.json"),
            ("CW_CACHE", "LOCALAPPDATA", "tarcsweb"),
        ] {
            if env::var_os(key).is_none()
                && let Some(base) = env::var_os(base)
            {
                command.env(key, PathBuf::from(base).join(path));
            }
        }
        let dist = root.join(env::var_os("CW_DIST").unwrap_or_else(|| "dist".into()));
        if dist.join("index.html").is_file() {
            command.env("CW_DIST", dist);
        } else {
            command.env_remove("CW_DIST");
            eprintln!(
                "Web assets are missing in {}. The native client can still connect.",
                dist.display()
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        #[cfg(windows)]
        let spawned = Child::spawn(&command, &[]);
        #[cfg(not(windows))]
        let spawned = command.spawn();
        let child = spawned.map_err(|error| {
            format!(
                "Could not start Node ({}): {error}",
                Path::new(command.get_program()).display()
            )
        })?;
        eprintln!(
            "Started owned tarcsweb server on port {port} (PID {})",
            child.id()
        );
        Ok(Self {
            child,
            port,
            #[cfg(windows)]
            released: false,
        })
    }

    #[cfg(windows)]
    fn leave_running(mut self) -> std::io::Result<()> {
        self.child.leave_running()?;
        self.released = true;
        Ok(())
    }

    fn server_root(beside_exe: Option<&Path>) -> Result<PathBuf, ServerError> {
        if let Some(root) = env::var_os("TARCSWEB_ROOT").filter(|value| !value.is_empty()) {
            let root = path::absolute(root)?;
            return if root.join("server/boot.ts").is_file() {
                Ok(root)
            } else {
                Err(format!(
                    "TARCSWEB_ROOT does not contain server/boot.ts: {}",
                    root.display()
                )
                .into())
            };
        }
        let current = env::current_dir().ok();
        if let Some(root) = [current.as_deref(), beside_exe]
            .into_iter()
            .flatten()
            .flat_map(Path::ancestors)
            .find(|root| root.join("server/boot.ts").is_file())
        {
            return Ok(root.to_path_buf());
        }
        Err("No tarcsweb server sources found. Set TARCSWEB_ROOT to the worktree or connect to a running server.".into())
    }

    fn node_path(beside_exe: Option<&Path>) -> Result<PathBuf, ServerError> {
        let selected = if let Some(path) = env::var_os("TARCSWEB_NODE").filter(|value| !value.is_empty()) {
            let path = PathBuf::from(path);
            if path.components().count() > 1 {
                path::absolute(path)?
            } else {
                path
            }
        } else {
            let (sidecar, node) = if cfg!(windows) {
                ("tarcsweb-node.exe", "node.exe")
            } else {
                ("tarcsweb-node", "node")
            };
            beside_exe
                .map(|parent| parent.join(sidecar))
                .filter(|path| path.is_file())
                .unwrap_or_else(|| PathBuf::from(node))
        };
        #[cfg(windows)]
        if !selected.is_absolute() {
            let executable = if selected.extension().is_none() {
                selected.with_extension("exe")
            } else {
                selected
            };
            return env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join(&executable))
                .find(|path| path.is_file())
                .ok_or_else(|| format!("{} was not found on PATH", executable.display()).into());
        }
        Ok(selected)
    }

    #[cfg(unix)]
    fn signal_group(&self, signal: libc::c_int) {
        // SAFETY: the child was started as the leader of its own process group.
        unsafe {
            libc::kill(-(self.child.id() as libc::pid_t), signal);
        }
    }
}

impl Drop for OwnedServer {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            self.signal_group(libc::SIGTERM);
            let deadline = Instant::now() + Duration::from_secs(35);
            while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(100));
            }
            self.signal_group(libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            if self.released {
                return;
            }
            let _ = self.child.kill();
        }
        #[cfg(not(any(unix, windows)))]
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
