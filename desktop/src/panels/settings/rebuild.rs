use super::*;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

const SOURCE_DIR: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Default)]
pub(in crate::panels) struct Rebuild {
    checkout: Option<Checkout>,
    phase: Phase,
    log: Option<PathBuf>,
}

struct Checkout {
    commit: Option<String>,
    dirty: bool,
}

impl Checkout {
    fn read() -> Option<Self> {
        let source = Path::new(SOURCE_DIR);
        let checkout = source.parent().filter(|_| source.is_dir())?;
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(checkout)
                .args(args)
                .output()
                .ok()?;
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        Some(Self {
            commit: git(&["rev-parse", "--short", "HEAD"]),
            dirty: git(&["status", "--porcelain"]).is_some_and(|status| !status.is_empty()),
        })
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Building(String),
    Restarting,
    Failed(String),
}

impl Phase {
    fn pending(&self) -> bool {
        matches!(self, Self::Building(_) | Self::Restarting)
    }
}

enum Update {
    Log(PathBuf),
    Phase(Phase),
}

impl Desktop {
    pub(super) fn refresh_rebuild_info(&self, cx: &mut Context<Self>) {
        let read = cx.background_spawn(async { Checkout::read() });
        cx.spawn(async move |desktop, cx| {
            let checkout = read.await;
            let _ = desktop.update(cx, |app, cx| {
                app.panel_ui.rebuild.checkout = checkout;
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
        rebuild.phase = Phase::Building("Starting build…".into());
        rebuild.log = None;
        self.refresh_rebuild_info(cx);
        cx.notify();

        let (send, receive) = async_channel::unbounded();
        let background = cx.background_executor().clone();
        let work = cx.background_spawn(async move {
            if let Err(error) = Rebuild::run(&send, &background).await {
                let _ = send.try_send(Update::Phase(Phase::Failed(error.to_string())));
            }
        });
        cx.spawn(async move |desktop, cx| {
            let _work = work;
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

impl Rebuild {
    async fn run(
        send: &async_channel::Sender<Update>,
        background: &gpui::BackgroundExecutor,
    ) -> io::Result<()> {
        let cache = env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::home_dir().map(|home| home.join(".cache")))
            .ok_or_else(|| io::Error::other("Could not find the desktop cache directory"))?;
        let logs = cache.join("tarcsweb-desktop").join("logs");
        let log_path = logs.join(format!("rebuild-{}.log", std::process::id()));
        let _ = send.try_send(Update::Log(log_path.clone()));
        fs::create_dir_all(logs)?;
        let log = File::create(&log_path)?;
        let mut reader = File::open(&log_path)?;

        let lock_dir = env::home_dir().map(|home| home.join("tarcsweb-worktrees"));
        let mut command = if let Some(dir) = lock_dir.filter(|dir| dir.is_dir()) {
            let mut command = Command::new("flock");
            command
                .arg("--no-fork")
                .arg(dir.join(".gpui-build.lock"))
                .arg("cargo");
            command
        } else {
            Command::new("cargo")
        };
        let mut child = command
            .current_dir(SOURCE_DIR)
            .args(["build", "--release", "--locked", "-j", "2"])
            .env("CARGO_TERM_COLOR", "never")
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .map_err(|error| io::Error::other(format!("Could not start rebuild: {error}")))?;
        let mut last = String::new();
        loop {
            let status = child.try_wait()?;
            if let Ok(line) = Self::last_log_line(&mut reader)
                && !line.is_empty()
                && line != last
            {
                last = line.clone();
                let _ = send.try_send(Update::Phase(Phase::Building(line)));
            }
            if let Some(status) = status {
                if !status.success() {
                    return Err(io::Error::other(format!("Rebuild exited with {status}")));
                }
                break;
            }
            background.timer(Duration::from_millis(250)).await;
        }

        let _ = send.try_send(Update::Phase(Phase::Restarting));
        background.timer(Duration::from_millis(200)).await;
        crate::live_frame::stop();
        Err(io::Error::other(format!(
            "Could not restart the desktop app: {}",
            crate::single::relaunch()
        )))
    }

    fn last_log_line(file: &mut File) -> io::Result<String> {
        let length = file.metadata()?.len();
        const TAIL_BYTES: u64 = 8 * 1024;
        file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))?;
        let mut bytes = Vec::new();
        file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
        let tail = String::from_utf8_lossy(&bytes);
        let line = tail
            .rsplit(['\n', '\r'])
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        Ok(line.chars().take(1000).collect())
    }
}

impl SettingsDialog {
    pub(super) fn rebuild_section(&self, app: &Desktop) -> Option<gpui::Div> {
        let rebuild = &app.panel_ui.rebuild;
        let checkout = rebuild.checkout.as_ref()?;
        let commit = checkout.commit.as_deref().unwrap_or("Commit unavailable");
        let dirty = if checkout.dirty {
            " with uncommitted changes"
        } else {
            ""
        };
        let pending = rebuild.phase.pending();
        let (label, status) = match &rebuild.phase {
            Phase::Idle => ("Rebuild from source", None),
            Phase::Building(line) => ("Rebuilding…", Some(line.as_str())),
            Phase::Restarting => (
                "Restarting…",
                Some("The desktop app is restarting with the new build."),
            ),
            Phase::Failed(error) => ("Try again", Some(error.as_str())),
        };
        let desktop = self.desktop.downgrade();
        Some(
            panes::card(app)
                .child(panes::hint(
                    app,
                    concat!("Version ", env!("CARGO_PKG_VERSION")),
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Button::new("rebuild-desktop")
                                .small()
                                .outline()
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
                        .map(|path| panes::hint(app, format!("Log: {}", path.display()))),
                ),
        )
    }
}
