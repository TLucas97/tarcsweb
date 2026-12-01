use super::Draft;
use crate::shell::Desktop;
use gpui::{App, Context, Task, Window};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Write as _},
    path::{Path, PathBuf},
    time::Duration,
};

const DRAFT_LIMIT: usize = 40;

enum Save {
    Draft(String, Draft),
    Flush(async_channel::Sender<()>),
}

#[derive(Default)]
pub(crate) struct DraftPersistence {
    timer: Option<Task<()>>,
    writer: Option<async_channel::Sender<Save>>,
}

impl DraftPersistence {
    pub(crate) fn directory() -> Option<PathBuf> {
        #[cfg(windows)]
        if let Some(data) = std::env::var_os("LOCALAPPDATA").filter(|path| !path.is_empty()) {
            return Some(PathBuf::from(data).join("tarcsweb/desktop-drafts"));
        }
        #[cfg(target_os = "macos")]
        if let Some(home) = std::env::home_dir() {
            return Some(home.join("Library/Application Support/tarcsweb/desktop-drafts"));
        }
        Self::legacy_directory()
    }

    fn legacy_directory() -> Option<PathBuf> {
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))?;
        Some(data.join("tarcsweb").join("desktop-drafts"))
    }

    fn path(session: &str) -> Option<PathBuf> {
        if session.is_empty()
            || !session
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return None;
        }
        Some(Self::directory()?.join(format!("{session}.json")))
    }

    pub(super) fn read(session: &str) -> Option<Draft> {
        let path = Self::path(session)?;
        let file = match File::open(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                File::open(Self::legacy_directory()?.join(path.file_name()?)).ok()?
            }
            result => result.ok()?,
        };
        serde_json::from_reader(BufReader::new(file)).ok()
    }

    fn write(session: &str, draft: &Draft) -> io::Result<()> {
        let Some(path) = Self::path(session) else {
            return Ok(());
        };
        let legacy = Self::legacy_directory()
            .map(|dir| dir.join(format!("{session}.json")))
            .filter(|legacy| legacy != &path);
        if draft.text.trim().is_empty() && draft.tray.is_empty() && draft.skills.is_empty() {
            for path in legacy.into_iter().chain([path]) {
                if let Err(error) = fs::remove_file(path)
                    && error.kind() != io::ErrorKind::NotFound
                {
                    return Err(error);
                }
            }
            return Ok(());
        }
        let directory = path.parent().expect("draft path includes a directory");
        fs::create_dir_all(directory)?;
        let created = !path.exists();
        Self::replace(&path, draft)?;
        if let Some(legacy) = legacy {
            let _ = fs::remove_file(legacy);
        }
        if created {
            let mut files = fs::read_dir(directory)?
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
                .collect::<Vec<_>>();
            files.sort_by_cached_key(|entry| {
                std::cmp::Reverse(entry.metadata().and_then(|m| m.modified()).ok())
            });
            for file in files.into_iter().skip(DRAFT_LIMIT) {
                let _ = fs::remove_file(file.path());
            }
        }
        Ok(())
    }

    pub(crate) fn replace(path: &Path, value: &impl serde::Serialize) -> io::Result<()> {
        let temp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let result = (|| {
            let mut writer = BufWriter::new(options.open(&temp)?);
            serde_json::to_writer(&mut writer, value)?;
            writer.flush()?;
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(super) fn enqueue(&mut self, session: String, draft: Draft, cx: &App) {
        let writer = self.writer.get_or_insert_with(|| {
            let (send, recv) = async_channel::unbounded::<Save>();
            cx.background_executor()
                .spawn(async move {
                    while let Ok(save) = recv.recv().await {
                        match save {
                            Save::Draft(id, draft) => {
                                let _ = Self::write(&id, &draft);
                            }
                            Save::Flush(done) => {
                                let _ = done.try_send(());
                            }
                        }
                    }
                })
                .detach();
            send
        });
        let _ = writer.try_send(Save::Draft(session, draft));
    }

    pub(super) fn drain(&self) -> Option<async_channel::Receiver<()>> {
        let (sent, received) = async_channel::bounded(1);
        self.writer.as_ref()?.try_send(Save::Flush(sent)).ok()?;
        Some(received)
    }
}

impl Desktop {
    pub(super) fn save_composer_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stress.is_some() || self.composer_ui.owner.is_none() {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(300));
        self.composer_ui.persistence.timer = Some(cx.spawn_in(window, async move |weak, cx| {
            timer.await;
            let _ = weak.update_in(cx, |app, _, cx| {
                if let Some(id) = app.composer_ui.owner.clone() {
                    let draft = app.composer_snapshot(cx);
                    app.composer_ui.persistence.enqueue(id, draft, cx);
                }
            });
        }));
    }

    pub(super) fn flush_composer_draft(&mut self, cx: &App) {
        self.composer_ui.persistence.timer = None;
        if let Some(id) = self
            .composer_ui
            .owner
            .clone()
            .filter(|_| self.stress.is_none())
        {
            let draft = self.composer_snapshot(cx);
            self.composer_ui.persistence.enqueue(id, draft, cx);
        }
    }

    fn composer_snapshot(&self, cx: &App) -> Draft {
        let editor = self.composer.read(cx);
        Draft {
            text: editor.value(),
            selection: editor.selected_range(),
            ..self.composer_ui.draft.clone()
        }
    }
}
