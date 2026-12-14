use crate::i18n::tr;
use crate::protocol::GenImage;
use crate::shell::Desktop;
use crate::theme::{Appearance, Palette, focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus}, tooltip::Tip};
use gpui::{
    AnyElement, App, AppContext as _, Asset, Bounds, ClipboardItem, Context, Entity, Global, Image, ImageCache,
    Empty, ImageCacheError, ImageCacheItem, ImageFormat, ImageSource, ImgResourceLoader,
    InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Pixels, Point, Render,
    RenderImage, Resource, Role, SharedString, Size, StatefulInteractiveElement, Styled, Subscription,
    StyledImage, TouchPhase, WeakEntity, Window, canvas, div, img, point, prelude::FluentBuilder, px,
};
#[cfg(not(windows))]
use gpui::{ExternalDragPayload, FileDragPaths};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use std::{
    cell::{Cell, OnceCell},
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

pub(crate) type ThumbnailBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

const PICTURE_MODES: [&str; 3] = ["picture-one", "picture-side", "picture-grid"];

impl Desktop {
    pub(crate) fn picture_gallery_mode(&self, id: &str) -> Option<usize> {
        let transcript = &self.store.active.transcript;
        let index = transcript.lookup(super::Kind::Tool, id)?;
        let open = &transcript.rows[index].open;
        PICTURE_MODES.iter().position(|key| open.contains(*key))
    }

    pub(crate) fn set_picture_gallery_mode(&mut self, id: &str, mode: usize, cx: &mut Context<Self>) {
        let transcript = &mut self.store.active.transcript;
        let Some(index) = transcript.lookup(super::Kind::Tool, id) else {
            return;
        };
        let open = &mut transcript.rows[index].open;
        for key in PICTURE_MODES {
            open.remove(key);
        }
        open.insert(PICTURE_MODES[mode].into());
        self.list.remeasure_items(index..index + 1);
        cx.notify();
    }
}
struct ConversationImageCache(Entity<Images>);

impl Global for ConversationImageCache {}

pub(crate) fn open_viewer(
    path: PathBuf,
    label: SharedString,
    desktop: WeakEntity<Desktop>,
    window: &mut Window,
    cx: &mut App,
) {
    super::open_image_focus(path, label, desktop, false, window, cx);
}

pub(crate) fn open_image_focus(
    path: PathBuf,
    label: SharedString,
    desktop: WeakEntity<Desktop>,
    full_bleed: bool,
    window: &mut Window,
    cx: &mut App,
) {
    ConversationImage::Local(path).open_with_fit(label, desktop, full_bleed, window, cx);
}

/// Give the button focus so Focus can restore it on close.
#[derive(IntoElement)]
pub(super) struct ViewerTrigger(pub gpui::ElementId, pub Button);

impl gpui::RenderOnce for ViewerTrigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.0, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let focus = handle.clone();
        self.1
            .track_focus(&handle)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| focus.focus(window, cx))
    }
}

#[derive(Clone)]
pub(crate) enum ConversationImage {
    Local(PathBuf),
    Remote(SharedString),
}

impl ConversationImage {
    pub(crate) fn picture(image: &GenImage, origin: Option<&str>, preview: bool) -> Self {
        let (src, _) = image.src.split_once('#').unwrap_or((&image.src, ""));
        if src.starts_with("/files/local/") {
            let url = if preview && !image.path.to_ascii_lowercase().ends_with(".gif") {
                format!("{src}?w=640")
            } else {
                src.to_owned()
            };
            if let Some(image) = super::markdown::browser_url(&url, origin)
                .and_then(|url| Self::remote(&url))
            {
                return image;
            }
        }
        Self::Local(PathBuf::from(&image.path))
    }

    pub(super) fn attachment(src: &str, web_url: Option<&str>) -> Option<Self> {
        let src = src.split('#').next()?;
        if let Some(path) = super::markdown::app_path(src, web_url)
            && path.starts_with("/files/")
            && let Some(url) = super::markdown::browser_url(path, web_url)
        {
            // The signed route waits for the server to finish writing a just-sent image.
            return Self::remote(&url);
        }
        super::markdown::local_image_path(src).map(Self::Local)
    }

    pub(super) fn remote(url: &str) -> Option<Self> {
        let uri = url.parse::<tungstenite::http::Uri>().ok()?;
        if !matches!(uri.scheme_str(), Some("http" | "https"))
            || uri.authority()?.as_str().contains('@')
        {
            return None;
        }
        Some(Self::Remote(url.into()))
    }

    pub(crate) fn thumbnail(&self) -> ImageSource {
        match self {
            Self::Local(path) => Images::thumbnail(path.clone()),
            Self::Remote(url) => {
                let url = url.clone();
                ImageSource::Custom(Arc::new(move |window, cx| {
                    use_remote(&url, window, cx).map(|data| data.map(|data| data.preview.clone()))
                }))
            }
        }
    }

    pub(super) fn open(
        &self,
        label: SharedString,
        desktop: WeakEntity<Desktop>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open_with_fit(label, desktop, false, window, cx);
    }

    pub(crate) fn open_with_fit(
        &self,
        label: SharedString,
        desktop: WeakEntity<Desktop>,
        full_bleed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        ImageViewer::open(Some(ViewerImage::Conversation(self.clone())), label, desktop, full_bleed, window, cx, None, None);
    }

    pub(crate) fn tool_thumbnail(
        &self,
        id: gpui::ElementId,
        label: SharedString,
        desktop: WeakEntity<Desktop>,
    ) -> impl IntoElement + use<> {
        let source = self.thumbnail();
        let bounds = ThumbnailBounds::default();
        let measured = bounds.clone();
        let image = self.clone();
        let open_label = label.clone();
        let open_desktop = desktop.clone();
        let open = move |window: &mut Window, cx: &mut App| {
            ImageViewer::open(
                Some(ViewerImage::Conversation(image.clone())), open_label.clone(),
                open_desktop.clone(), false, window, cx, None, Some(bounds.clone()),
            );
        };
        let open_key = open.clone();
        div().id(id).relative().group("attachable-image").max_w_full()
            .rounded(px(10.)).overflow_hidden().cursor_pointer().role(Role::Button)
            .aria_label(label.clone()).focusable().tab_stop(true)
            .child(img(source).rounded(px(10.)).max_h(px(320.)).max_w_full()
                .object_fit(ObjectFit::Contain)
                .with_fallback(|| div().p(px(8.)).child(tr("The image could not be loaded.")).into_any_element()))
            .child(canvas(move |bounds, window, _| {
                measured.set(Some(bounds.intersect(&window.content_mask().bounds)));
            }, |_, (), _, _| {}).absolute().size_full())
            .child(thumbnail_action(self.clone(), label, desktop))
            .on_click(move |_, window, cx| open(window, cx))
            .on_key_down(move |event, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    open_key(window, cx);
                }
            })
    }

    pub(crate) fn copy_button(&self, desktop: WeakEntity<Desktop>) -> Tip {
        Tip::new("copy-image-tip", tr("Copy image"), self.copy_frame_button(desktop))
    }

    /// The bare button, for card frames that take kit buttons and their own tooltip.
    pub(crate) fn copy_frame_button(&self, desktop: WeakEntity<Desktop>) -> Button {
        let image = self.clone();
        copy_action().on_click(move |_, window, cx| {
            cx.stop_propagation();
            ViewerImage::Conversation(image.clone()).copy(None, desktop.clone(), window, cx);
        })
    }

    /// A remote image without `original` is downloaded again, then attached; that path returns false.
    pub(super) fn attach(
        &self,
        original: Option<Arc<Image>>,
        label: &str,
        desktop: &WeakEntity<Desktop>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match (self, original) {
            (Self::Local(path), _) => desktop
                .update(cx, |app, cx| app.attach_conversation_image(path.clone(), window, cx))
                .unwrap_or(false),
            (Self::Remote(_), Some(original)) => desktop
                .update(cx, |app, cx| app.attach_downloaded_image(original, label, window, cx))
                .unwrap_or(false),
            (Self::Remote(url), None) => {
                // The draft is the one open at click time, even if the user switches before the download ends.
                let Some(session) = desktop
                    .upgrade()
                    .and_then(|app| app.read(cx).store.current.clone().filter(|_| app.read(cx).can_write()))
                else {
                    return false;
                };
                let url = url.clone();
                let label = label.to_owned();
                let desktop = desktop.clone();
                let download = cx.background_executor().spawn(async move { download(&url) });
                window
                    .spawn(cx, async move |cx| {
                        let original = download.await;
                        cx.update(|window, cx| {
                            let _ = desktop.update(cx, |app, cx| match original {
                                Ok(original) => {
                                    app.attach_downloaded_image_to(session, original, &label, window, cx);
                                }
                                Err(_) => {
                                    app.store.notice = Some(tr("The image could not be loaded.").into());
                                    cx.notify();
                                }
                            });
                        })
                    })
                    .detach();
                false
            }
        }
    }
}

pub(super) fn attach_thumbnail(path: PathBuf, desktop: WeakEntity<Desktop>) -> impl IntoElement {
    thumbnail_action(ConversationImage::Local(path), tr("Image").into(), desktop)
}

pub(super) fn thumbnail_action(
    image: ConversationImage,
    label: SharedString,
    desktop: WeakEntity<Desktop>,
) -> impl IntoElement {
    let actions = div()
        .id("thumbnail-actions")
        .absolute()
        .top(px(5.))
        .right(px(5.))
        .group_hover("attachable-image", |style| style.opacity(1.))
        .in_focus(|style| style.opacity(1.))
        .opacity(0.)
        .flex()
        .gap(px(4.))
        .child(image.copy_button(desktop.clone()))
        .child(
            super::action("attach-thumbnail", "Attach image to message")
                .icon(gpui_kit_assets::IconName::ArrowUp)
                .tooltip(tr("Attach image to message"))
                .on_click({
                    let image = image.clone();
                    let label = label.clone();
                    move |_, window, cx| {
                        cx.stop_propagation();
                        image.attach(None, &label, &desktop, window, cx);
                    }
                }),
        );
    ImageDrag {
        image: ViewerImage::Conversation(image),
        original: None,
        label,
        surface: div().id("thumbnail-image-drag").absolute().inset_0().child(actions),
    }
}

#[derive(Clone)]
enum ViewerImage {
    Conversation(ConversationImage),
    Drawing(Arc<Image>),
}

const EXPORT_RETENTION: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(IntoElement)]
struct ImageDrag {
    image: ViewerImage,
    original: Option<Arc<Image>>,
    label: SharedString,
    surface: gpui::Stateful<gpui::Div>,
}

struct ExportAttempt {
    file: OnceCell<Option<ExportFile>>,
    finished: async_channel::Receiver<()>,
}

struct ExportFile {
    path: PathBuf,
    lease: Option<File>,
    executor: gpui::BackgroundExecutor,
}

impl Drop for ExportFile {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            // Give deferred readers the full retention period after the drag.
            self.executor.spawn(async move {
                let _ = lease.set_modified(SystemTime::now());
            }).detach();
        }
    }
}

pub(crate) struct ImageFileDrag {
    cached: Entity<Option<Rc<ExportAttempt>>>,
    active: OnceCell<Rc<ExportAttempt>>,
}

impl ImageFileDrag {
    pub(crate) fn attach(&self, app: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>) {
        let (Some(attempt), Some(session)) = (self.active.get().cloned(), app.store.current.clone()) else {
            return;
        };
        self.cached.update(cx, |cached, _| *cached = None);
        if let Some(file) = attempt.file.get() {
            if let Some(file) = file {
                app.attach_paths(vec![file.path.clone()], window, cx);
            }
            return;
        }

        cx.spawn_in(window, async move |desktop, cx| {
            let _ = attempt.finished.recv().await;
            let Some(Some(file)) = attempt.file.get() else { return };
            let path = file.path.clone();
            let image = cx.background_executor().spawn(async move {
                let name = path.file_name()?.to_string_lossy().into_owned();
                let format = path.extension()?.to_str()?.to_ascii_lowercase();
                let format = crate::composer::image_format(&format)?;
                let bytes = std::fs::read(&path).ok()?;
                Some((name, Arc::new(Image::from_bytes(format, bytes))))
            }).await;
            if let Some((name, image)) = image {
                let _ = desktop.update_in(cx, |app, window, cx| {
                    if app.store.roster.iter().any(|row| row.id == session) {
                        app.attach_downloaded_image_to(session, image, &name, window, cx);
                    }
                });
            }
        }).detach();
    }
}

impl gpui::RenderOnce for ImageDrag {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key: SharedString = match &self.image {
            ViewerImage::Conversation(ConversationImage::Local(path)) => path.to_string_lossy().into_owned().into(),
            ViewerImage::Conversation(ConversationImage::Remote(url)) => url.clone(),
            ViewerImage::Drawing(image) => format!("drawing-{}", image.id).into(),
        };
        let cached = window.use_keyed_state((gpui::ElementId::from("image-export"), key), cx, |_, _| None);
        let payload = ImageFileDrag { cached, active: OnceCell::new() };
        let surface = self.surface
            .cursor_grab()
            .on_drag(payload, move |payload, _, window, cx| {
                let attempt = payload.cached.read(cx).as_ref()
                    .filter(|attempt| !matches!(attempt.file.get(), Some(None))).cloned()
                    .unwrap_or_else(|| {
                        let (done, finished) = async_channel::bounded(1);
                        let attempt = Rc::new(ExportAttempt { file: OnceCell::new(), finished });
                        let image = self.image.clone();
                        let original = self.original.clone();
                        let label = self.label.clone();
                        let executor = cx.background_executor().clone();
                        let stage = executor.spawn({
                            let executor = executor.clone();
                            async move { stage_export(image, original, &label, executor) }
                        });
                        let result = attempt.clone();
                        window.spawn(cx, async move |_| {
                            let _ = result.file.set(stage.await);
                            drop(done);
                        }).detach();
                        payload.cached.update(cx, |cached, _| *cached = Some(attempt.clone()));
                        attempt
                    });
                let _ = payload.active.set(attempt);
                cx.new(|_| Empty)
            });
        #[cfg(not(windows))]
        let surface = surface.external_drag_payload(|payload: &ImageFileDrag, _, cx| {
            let file = payload.active.get()?.file.get()?.as_ref()?;
            payload.cached.update(cx, |cached, _| *cached = None);
            Some(ExternalDragPayload::Files(FileDragPaths::new([(file.path.clone(), false)])))
        });
        #[cfg(windows)]
        let surface = surface.on_drag_move::<ImageFileDrag>(|event, window, cx| {
            if event.event.pressed_button != Some(gpui::MouseButton::Left)
                || Bounds::new(gpui::Point::default(), window.viewport_size()).contains(&event.event.position)
            {
                return;
            }
            let payload = event.drag(cx);
            let Some(attempt) = payload.active.get().cloned() else { return };
            if !matches!(attempt.file.get(), Some(Some(_))) {
                return;
            }
            payload.cached.clone().update(cx, |cached, _| *cached = None);
            cx.stop_active_drag(window);
            // The native drag runs its own message loop, so it starts from a task: inside a deferred effect the
            // App stays borrowed and any foreground task that loop dispatches would panic on update.
            cx.spawn(async move |_| {
                if let Some(Some(file)) = attempt.file.get() {
                    if let Err(error) = drag_windows_file(&file.path) {
                        eprintln!("Could not drag file: {error}");
                    }
                }
            })
            .detach();
        });
        surface
    }
}

#[cfg(windows)]
fn drag_windows_file(path: &Path) -> windows::core::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            System::{Com::IDataObject, Ole::DROPEFFECT_COPY},
            UI::{
                Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, VK_LBUTTON},
                Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop},
            },
        },
        core::PCWSTR,
    };

    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: GPUI initializes OLE on this thread. The path is NUL-terminated and COM owns both interfaces.
    unsafe {
        if GetAsyncKeyState(i32::from(VK_LBUTTON.0)) >= 0 {
            return Ok(());
        }
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None)?;
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        let _ = ReleaseCapture();
        SHDoDragDrop(None, &data, None, DROPEFFECT_COPY)?;
    }
    Ok(())
}

pub(crate) fn cache_home() -> Option<PathBuf> {
    let home = std::env::home_dir;
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").filter(|path| !path.is_empty()).map(PathBuf::from)
            .or_else(|| home().map(|path| path.join("AppData/Local")))
    } else if cfg!(target_os = "macos") {
        home().map(|path| path.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME").filter(|path| !path.is_empty()).map(PathBuf::from)
            .or_else(|| home().map(|path| path.join(".cache")))
    }
}

fn stage_export(
    image: ViewerImage, original: Option<Arc<Image>>, label: &str, executor: gpui::BackgroundExecutor,
) -> Option<ExportFile> {
    let root = cache_home()?.join("tarcsweb/export");
    std::fs::create_dir_all(&root).ok()?;
    for entry in std::fs::read_dir(&root).ok()?.flatten() {
        if entry.file_name().to_str().and_then(|name| name.strip_prefix("drag-"))
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            prune_export(&entry.path());
        }
    }
    let image = match image {
        ViewerImage::Conversation(ConversationImage::Remote(url)) => {
            let full_size = if url.contains("/files/local/") { url.trim_end_matches("?w=640") } else { &url };
            let image = match original.filter(|_| full_size == url.as_ref()) {
                Some(image) => image,
                None => download(full_size).ok()?,
            };
            ViewerImage::Drawing(image)
        }
        image => image,
    };
    let folder = root.join(format!("drag-{:016x}", rand::random::<u64>()));
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().mode(0o700).create(&folder)
    };
    #[cfg(not(unix))]
    let created = std::fs::create_dir(&folder);
    created.ok()?;
    let payload = (|| {
        let lease = File::create_new(folder.join(".lease")).ok()?;
        lease.try_lock().ok()?;
        let path = match image {
            ViewerImage::Conversation(ConversationImage::Local(source)) => {
                let path = folder.join(source.file_name()?);
                std::fs::copy(source, &path).ok()?;
                path
            }
            ViewerImage::Drawing(image) => {
                let extension = image.format.extension();
                let stem: String = label.trim().chars()
                    .filter(|ch| !ch.is_control() && !matches!(ch, '/' | '\\')
                        && (!cfg!(windows) || !matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*')))
                    .take(80).collect();
                let name = if stem.is_empty() {
                    format!("image.{extension}")
                } else if stem.ends_with(&format!(".{extension}")) {
                    stem
                } else {
                    format!("{stem}.{extension}")
                };
                let path = folder.join(name);
                std::fs::write(&path, &image.bytes).ok()?;
                path
            }
            ViewerImage::Conversation(ConversationImage::Remote(_)) => unreachable!(),
        };
        Some(ExportFile { path, lease: Some(lease), executor })
    })();
    if payload.is_none() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    payload
}

fn prune_export(folder: &Path) {
    let lease = match OpenOptions::new().read(true).write(true).open(folder.join(".lease")) {
        Ok(lease) if lease.try_lock().is_ok() => Some(lease),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        _ => return,
    };
    let metadata = match &lease {
        Some(lease) => lease.metadata(),
        None => std::fs::metadata(folder),
    };
    if metadata.and_then(|meta| meta.modified()).ok()
        .and_then(|date| date.elapsed().ok()).is_some_and(|age| age > EXPORT_RETENTION)
    {
        let _ = std::fs::remove_dir_all(folder);
    }
}

fn copy_action() -> Button {
    super::action("copy-image", "Copy image").icon(IconName::Copy)
}

impl ViewerImage {
    fn copy(
        self,
        original: Option<Arc<Image>>,
        desktop: WeakEntity<Desktop>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let svg = cx.svg_renderer();
        let prepare = cx.background_executor().spawn(async move {
            let image = match self {
                Self::Drawing(image) => image,
                Self::Conversation(ConversationImage::Remote(url)) => match original {
                    Some(image) => image,
                    None => download(&url).ok()?,
                },
                Self::Conversation(ConversationImage::Local(path)) => {
                    Arc::new(encoded_image(std::fs::read(path).ok()?))
                }
            };
            if image.format == ImageFormat::Png {
                return Some(image);
            }
            let decoded = image.to_image_data(svg).ok()?;
            let size = decoded.size(0);
            let mut rgba = decoded.as_bytes(0)?.to_vec();
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            let mut png = Vec::new();
            image::ImageEncoder::write_image(
                image::codecs::png::PngEncoder::new(&mut png),
                &rgba,
                size.width.0 as u32,
                size.height.0 as u32,
                image::ExtendedColorType::Rgba8,
            ).ok()?;
            Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
        });
        copy_prepared(prepare, desktop, window, cx);
    }
}

pub(crate) fn copy_png(
    render: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
    desktop: WeakEntity<Desktop>,
    window: &mut Window,
    cx: &mut App,
) {
    let prepare = cx.background_executor().spawn(async move {
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, render()?)))
    });
    copy_prepared(prepare, desktop, window, cx);
}

fn copy_prepared(
    prepare: gpui::Task<Option<Arc<Image>>>,
    desktop: WeakEntity<Desktop>,
    window: &mut Window,
    cx: &mut App,
) {
    window.spawn(cx, async move |cx| {
        if let Some(image) = prepare.await {
            // GPUI writes PNG to the Windows clipboard and to the macOS pasteboard.
            if cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_image(&image))).is_err() {
                return;
            }
            #[cfg(target_os = "linux")]
            if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("WAYLAND_SOCKET").is_some() {
                // GPUI 0.3.12 advertises only text formats on Wayland.
                if cx.background_executor().spawn(async move { copy_wayland_png(&image.bytes) }).await {
                    return;
                }
            } else {
                return;
            }
            #[cfg(not(target_os = "linux"))]
            return;
        }
        let _ = cx.update(|_, cx| {
            let _ = desktop.update(cx, |app, cx| {
                app.store.notice = Some(tr("Couldn't copy the image").into());
                cx.notify();
            });
        });
    }).detach();
}

#[cfg(target_os = "linux")]
fn copy_wayland_png(bytes: &[u8]) -> bool {
    use std::io::Write as _;

    let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let written = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(bytes).is_ok());
    let copied = child.wait().is_ok_and(|status| status.success());
    written && copied
}

struct ImageViewer {
    image: Option<ViewerImage>,
    cache: Entity<gpui::RetainAllImageCache>,
    original: Option<Arc<Image>>,
    desktop: WeakEntity<Desktop>,
    label: SharedString,
    gesture: Viewport,
    pages: Option<ViewerPages>,
    key_subscription: Option<Subscription>,
    motion: Option<ViewerMotion>,
}

struct ViewerPages {
    items: Rc<[(GalleryItem, SharedString)]>,
    index: usize,
}

type GallerySlot = Rc<dyn Fn() -> AnyElement>;

#[derive(Clone)]
pub(crate) enum GalleryItem {
    Picture(ConversationImage),
    Media { body: GallerySlot, actions: Option<GallerySlot>, drag_to_page: bool },
}

impl GalleryItem {
    fn picture(&self) -> Option<ViewerImage> {
        match self {
            Self::Picture(image) => Some(ViewerImage::Conversation(image.clone())),
            Self::Media { .. } => None,
        }
    }
}

pub(crate) fn open_gallery(
    items: Rc<[(GalleryItem, SharedString)]>,
    index: usize,
    title: SharedString,
    desktop: WeakEntity<Desktop>,
    window: &mut Window,
    cx: &mut App,
    thumbnail: Option<ThumbnailBounds>,
) {
    let (image, label) = &items[index];
    ImageViewer::open(
        image.picture(), label.clone(), desktop, false, window, cx,
        Some((title, ViewerPages { items, index })), thumbnail,
    );
}

struct ViewerMotion {
    thumbnail: ThumbnailBounds,
    start: Instant,
    closing: bool,
}

struct Viewport {
    bounds: Bounds<Pixels>,
    zoom: f32,
    offset: Point<Pixels>,
    drag: Option<Point<Pixels>>,
    scroll_swipe: Option<(Instant, Point<Pixels>, bool)>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            bounds: Bounds::default(),
            zoom: 1.,
            offset: point(px(0.), px(0.)),
            drag: None,
            scroll_swipe: None,
        }
    }
}

impl Viewport {
    fn swipe(delta: Point<Pixels>) -> Option<isize> {
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);
        (dx.abs() > 40. && dx.abs() > 1.4 * dy.abs()).then_some(if dx < 0. { 1 } else { -1 })
    }

    fn zoom(&mut self, scale: f32, cursor: Point<Pixels>) {
        let zoom = scale.clamp(1., 12.);
        let relative = cursor - self.bounds.center();
        let ratio = zoom / self.zoom;
        self.offset = if zoom == 1. {
            point(px(0.), px(0.))
        } else {
            relative + (self.offset - relative) * ratio
        };
        self.zoom = zoom;
    }
}

pub(super) fn open_drawing(
    image: Arc<Image>,
    desktop: WeakEntity<Desktop>,
    window: &mut Window,
    cx: &mut App,
) {
    ImageViewer::open(Some(ViewerImage::Drawing(image)), tr("Drawing for this explanation").into(), desktop, false, window, cx, None, None);
}

impl ImageViewer {
    fn open(
        image: Option<ViewerImage>,
        label: SharedString,
        desktop: WeakEntity<Desktop>,
        full_bleed: bool,
        window: &mut Window,
        cx: &mut App,
        gallery: Option<(SharedString, ViewerPages)>,
        thumbnail: Option<ThumbnailBounds>,
    ) {
        let label = if label.is_empty() { tr("Image").into() } else { label };
        let is_gallery = gallery.is_some();
        let (title, pages) = gallery.map_or_else(
            || (label.clone(), None),
            |(title, pages)| (title, Some(pages)),
        );
        let palette = desktop.upgrade().map_or_else(
            || Palette::new(Appearance::Light),
            |entity| entity.read(cx).palette,
        );
        // The viewer owns its full-size decode; closing it frees the texture.
        let cache = gpui::RetainAllImageCache::new(cx);
        let motion = thumbnail.filter(|bounds| {
            image.is_some() && !cx.reduce_motion() && bounds.get().is_some_and(|b| !b.is_empty())
        }).map(|thumbnail| ViewerMotion { thumbnail, start: Instant::now(), closing: false });
        let view = cx.new(|cx| {
            cx.on_release(|viewer: &mut ImageViewer, cx| {
                viewer.release_original(cx);
            })
            .detach();
            ImageViewer {
                image,
                cache,
                original: None,
                desktop,
                label: label.clone(),
                gesture: Viewport::default(),
                pages,
                key_subscription: None,
                motion,
            }
        });
        let actions = view.downgrade();
        let keys = actions.clone();
        let viewer = actions.clone();
        let dismiss = actions.clone();
        let overlay = FocusOverlay::new(
            title,
            palette,
            FocusMode::Image { natural: None, full_bleed },
            move |stage, _, cx| {
                view.update(cx, |view, _| {
                    if view.gesture.bounds.size != stage.size {
                        view.gesture = Viewport::default();
                        view.gesture.bounds.size = stage.size;
                    }
                });
                view.clone()
            },
        ).actions(move |_, cx| {
            let Some(view) = actions.upgrade() else { return div().into_any_element(); };
            let view = view.read(cx);
            if let Some(GalleryItem::Media { actions, .. }) = view.gallery_item() {
                return div().children(actions.as_ref().map(|build| build())).into_any_element();
            }
            let actions = actions.clone();
            let copy = actions.clone();
            div().flex().items_center().gap(px(4.))
                .child(Tip::new("viewer-copy-tip", tr("Copy image"), copy_action().on_click(move |_, window, cx| {
                    let Some(view) = copy.upgrade() else { return };
                    let view = view.read(cx);
                    if let Some(image) = view.image.clone() {
                        image.copy(view.original.clone(), view.desktop.clone(), window, cx);
                    }
                })))
                .child(Tip::new("viewer-attach-tip", tr("Attach to message"), Self::attachment_button(actions.clone())))
                .into_any_element()
        }).on_cancel(move |window, cx| {
            dismiss.update(cx, |view, cx| view.dismiss(window, cx)).unwrap_or(true)
        });
        open_focus(overlay, window, cx);
        if is_gallery && let Some(focus) = window.focused(cx) {
            let subscription = cx.intercept_keystrokes(move |event, window, cx| {
                let step = match event.keystroke.key.as_str() {
                    "left" => -1,
                    "right" => 1,
                    _ => return,
                };
                if focus.contains_focused(window, cx) && keys.upgrade().is_some_and(|view| {
                    view.read(cx).image.is_some() || focus.is_focused(window)
                }) {
                    let _ = keys.update(cx, |view, cx| view.page(step, window, cx));
                    cx.stop_propagation();
                }
            });
            let _ = viewer.update(cx, |view, _| view.key_subscription = Some(subscription));
        }
    }

    fn release_original(&mut self, cx: &mut App) {
        if let Some(ViewerImage::Conversation(ConversationImage::Remote(url))) = &self.image {
            cx.remove_asset::<RemoteOriginal>(url);
        }
        if let Some(original) = self.original.take() {
            original.remove_asset(cx);
        }
    }

    fn gallery_item(&self) -> Option<&GalleryItem> {
        let pages = self.pages.as_ref()?;
        Some(&pages.items[pages.index].0)
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(motion) = &mut self.motion else { return true };
        if cx.reduce_motion() || !motion.thumbnail.get().is_some_and(|bounds| !bounds.is_empty()) {
            return true;
        }
        if !motion.closing {
            motion.closing = true;
            motion.start = Instant::now();
            let focus = window.focused(cx);
            cx.notify();
            window.spawn(cx, async move |cx| {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let _ = cx.update(|window, cx| {
                    if focus.is_some_and(|focus| focus.contains_focused(window, cx)) {
                        close_focus(window, cx);
                    }
                });
            }).detach();
        }
        false
    }

    fn page(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.motion.as_ref().is_some_and(|motion| motion.closing) { return; }
        let Some(pages) = &mut self.pages else { return };
        let Some(index) = pages.index.checked_add_signed(step) else { return };
        let Some((image, label)) = pages.items.get(index).cloned() else { return };
        pages.index = index;
        self.release_original(cx);
        self.image = image.picture();
        self.label = label;
        self.cache = gpui::RetainAllImageCache::new(cx);
        let bounds = self.gesture.bounds;
        self.gesture = Viewport { bounds, scroll_swipe: self.gesture.scroll_swipe, ..Viewport::default() };
        self.motion = None;
        cx.notify();
        window.refresh();
    }

    fn scroll_swipe(&mut self, event: &gpui::ScrollEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pages.is_none() || self.gesture.zoom > 1. || event.modifiers.control
            || !event.delta.precise()
        {
            return false;
        }
        let delta = event.delta.pixel_delta(px(16.));
        let now = Instant::now();
        let active = self.gesture.scroll_swipe
            .filter(|(last, _, _)| now.duration_since(*last) < Duration::from_millis(150)
                && event.touch_phase != TouchPhase::Started);
        if delta.x.abs() <= delta.y.abs() && active.is_none() {
            self.gesture.scroll_swipe = None;
            return false;
        }
        let (_, previous, turned) = active.unwrap_or((now, Point::default(), false));
        let delta = previous + delta;
        let step = (!turned).then(|| Viewport::swipe(delta)).flatten();
        self.gesture.scroll_swipe = match event.touch_phase {
            TouchPhase::Ended | TouchPhase::Cancelled => None,
            _ => Some((now, delta, turned || step.is_some())),
        };
        if let Some(step) = step.filter(|_| event.touch_phase != TouchPhase::Cancelled) {
            self.page(step, window, cx);
        }
        true
    }
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let mut size = self.gesture.bounds.size;
        if self.pages.is_some() {
            size.height = (size.height - px(40.)).max(px(0.));
        }
        let viewport = match &self.image {
            Some(image) => self.picture_viewport(image.clone(), size, window, cx),
            None => {
                let Some(GalleryItem::Media { body, drag_to_page, .. }) = self.gallery_item() else {
                    return div().into_any_element();
                };
                let Some(pages) = &self.pages else { return div().into_any_element(); };
                let weak = cx.weak_entity();
                let drag_to_page = *drag_to_page;
                div().id(("viewer-media", pages.index))
                    .w(size.width).h(size.height).overflow_hidden()
                    .child(canvas(|_, _, _| {}, move |bounds, (), window, _| {
                        let weak = weak.clone();
                        window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture && bounds.contains(&event.position)
                                && weak.update(cx, |view, cx| view.scroll_swipe(event, window, cx)).unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                        });
                    }).absolute().size_full())
                    .when(drag_to_page, |media| media
                        .on_mouse_down(MouseButton::Left, cx.listener(|view, event: &gpui::MouseDownEvent, _, _| {
                            view.gesture.drag = Some(event.position);
                        }))
                        .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_swipe)))
                    .child(body())
                    .into_any_element()
            }
        };
        let Some(pages) = &self.pages else {
            return viewport;
        };
        let button = |step| {
            let previous = step < 0;
            let title = tr(if previous { "Previous image" } else { "Next image" });
            let button = Button::new(if previous { "viewer-prev" } else { "viewer-next" })
                .size(px(36.))
                .rounded_full()
                .icon(if previous { IconName::ChevronLeft } else { IconName::ChevronRight })
                .accessibility_label(title)
                .on_click(cx.listener(move |view, _, window, cx| view.page(step, window, cx)));
            let button = Tip::new(if previous { "viewer-prev-tip" } else { "viewer-next-tip" }, title, button);
            let slot = div().absolute().occlude().top(size.height / 2. - px(18.));
            if previous { slot.left(px(12.)) } else { slot.right(px(12.)) }.child(button)
        };
        div()
            .relative()
            .w(size.width)
            .child(viewport)
            .child(
                div().flex().h(px(40.)).items_center().justify_center().gap(px(10.))
                    .child(format!("{} / {}", pages.index + 1, pages.items.len()))
                    .child(div().max_w(px(320.)).truncate().child(self.label.clone())),
            )
            .children((pages.index > 0).then(|| button(-1)))
            .children((pages.index + 1 < pages.items.len()).then(|| button(1)))
            .into_any_element()
    }
}

impl ImageViewer {
    fn finish_swipe(&mut self, event: &gpui::MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(start) = self.gesture.drag.take()
            && self.gesture.zoom == 1.
            && let Some(step) = Viewport::swipe(event.position - start)
        {
            self.page(step, window, cx);
            cx.stop_propagation();
        }
    }

    fn picture_viewport(&mut self, image: ViewerImage, size: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let zoom = self.gesture.zoom;
        let offset = self.gesture.offset;
        // Never the conversation's `Images` cache: it serves every path as a 640 px thumbnail.
        let remote = match &image {
            ViewerImage::Conversation(ConversationImage::Remote(url)) => use_remote(url, window, cx).and_then(Result::ok),
            _ => None,
        };
        if let ViewerImage::Conversation(ConversationImage::Remote(url)) = &image
            && self.original.is_none()
        {
            self.original = window.use_asset::<RemoteOriginal>(url, cx).and_then(Result::ok);
        }
        let mut source: ImageSource = match &image {
            ViewerImage::Conversation(ConversationImage::Local(path)) => path.clone().into(),
            ViewerImage::Conversation(image @ ConversationImage::Remote(_)) => self
                .original
                .clone()
                .map_or_else(|| image.thumbnail(), Into::into),
            ViewerImage::Drawing(image) => image.clone().into(),
        };
        // The decoded size makes double-click land on the picture's own pixels, as on the web.
        let natural = match &image {
            ViewerImage::Conversation(ConversationImage::Local(path)) => self
                .cache
                .update(cx, |cache, cx| cache.load(&Resource::Path(path.as_path().into()), window, cx))
                .and_then(Result::ok)
                .map(|image| image.size(0)),
            ViewerImage::Conversation(ConversationImage::Remote(_)) => remote.map(|data| data.natural),
            ViewerImage::Drawing(_) => None,
        };
        if let Some(natural) = natural {
            let packed = (natural.width.0 as u64) << 32 | natural.height.0 as u64;
            crate::composer::VIEWER_DECODED.store(packed, std::sync::atomic::Ordering::Relaxed);
        }
        let one_to_one = natural.map_or(2., |natural| {
            let (w, h) = (natural.width.0 as f32, natural.height.0 as f32);
            let fitted = f32::from(size.width).min(f32::from(size.height) * w / h.max(1.));
            let real = w / fitted.max(1.);
            if real > 1.05 { real } else { 2. }
        });
        let (mut left, mut top) = (offset.x + size.width * (1. - zoom) / 2.,
            offset.y + size.height * (1. - zoom) / 2.);
        let (mut width, mut height) = (size.width * zoom, size.height * zoom);
        let mut moving = false;
        if let Some(motion) = &self.motion
            && !cx.reduce_motion()
            && let Some(bounds) = motion.thumbnail.get().filter(|b| !b.is_empty())
        {
            let duration = if motion.closing { 200. } else { 240. };
            let elapsed = motion.start.elapsed().as_secs_f32() * 1000.;
            if elapsed < duration || motion.closing {
                moving = true;
                if let ViewerImage::Conversation(image) = &image {
                    source = image.thumbnail();
                }
                let fraction = crate::theme::bezier([0.22, 1., 0.36, 1.], (elapsed / duration).min(1.));
                let from_thumb = if motion.closing { fraction } else { 1. - fraction };
                let start = bounds.origin - self.gesture.bounds.origin;
                left += (start.x - left) * from_thumb;
                top += (start.y - top) * from_thumb;
                width += (bounds.size.width - width) * from_thumb;
                height += (bounds.size.height - height) * from_thumb;
                if elapsed < duration {
                    window.request_animation_frame();
                }
            }
        }
        let drag_surface = if zoom == 1. && self.pages.is_none() {
            div().id("viewer-image-drag").absolute().left(left).top(top).w(width).h(height)
        } else {
            let p = self.desktop.upgrade().map_or_else(
                || Palette::new(Appearance::Light),
                |desktop| desktop.read(cx).palette,
            );
            div().id("viewer-image-drag").absolute().bottom(px(12.)).right(px(12.))
                .p(px(7.)).rounded(px(7.)).bg(p.bg).text_color(p.ink)
                .tooltip(|window, cx| crate::theme::Tip::new(tr("Drag image")).build(window, cx))
                .child(crate::dock::chrome_icon(IconName::Grip))
        };
        div()
            .id("image-viewport")
            .relative()
            .w(size.width)
            .h(size.height)
            .when(!moving, Styled::overflow_hidden)
            .on_scroll(cx.listener(|view, event: &gpui::ScrollEvent, window, cx| {
                if !view.scroll_swipe(event, window, cx) {
                    let dy = f32::from(event.delta.pixel_delta(px(16.)).y);
                    let sensitivity = if event.modifiers.control { 0.01 } else { 0.002 };
                    view.gesture.zoom(view.gesture.zoom * (dy * sensitivity).exp(), event.position);
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|view, event: &gpui::PinchEvent, _, cx| {
                view.gesture.zoom(view.gesture.zoom * event.delta.exp(), event.position);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, _, _| {
                    view.gesture.drag = Some(event.position);
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                if view.gesture.zoom > 1. && event.pressed_button == Some(MouseButton::Left)
                    && let Some(last) = view.gesture.drag
                {
                    view.gesture.drag = Some(event.position);
                    view.gesture.offset += event.position - last;
                    cx.notify();
                } else if event.pressed_button != Some(MouseButton::Left) {
                    view.gesture.drag = None;
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_swipe))
            .on_click(cx.listener(move |view, event: &gpui::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    let scale = if view.gesture.zoom == 1. { one_to_one } else { 1. };
                    view.gesture.zoom(scale, event.position());
                    cx.notify();
                }
            }))
            .child(
                gpui::image_cache(self.cache.clone()).size_full().child(
                    div()
                        .id("viewer-image")
                        .role(Role::Image)
                        .aria_label(self.label.clone())
                        .size_full()
                        .child(
                            img(source)
                                .absolute()
                                .left(left)
                                .top(top)
                                .w(width)
                                .h(height)
                                .object_fit(ObjectFit::Contain)
                                .rounded(px(8.))
                                .with_fallback(|| {
                                    div()
                                        .p(px(12.))
                                        .child(tr("The image could not be loaded."))
                                        .into_any_element()
                                }),
                        ),
                ),
            )
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let _ =
                            weak.update(cx, |view, _| view.gesture.bounds.origin = bounds.origin);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(ImageDrag {
                image,
                original: self.original.clone(),
                label: self.label.clone(),
                surface: drag_surface,
            })
            .into_any_element()
    }

    fn attachment_button(view: WeakEntity<Self>) -> Button {
        Button::new("send-image-to-chat").cursor_pointer()
                    .small()
                    .ghost()
                    .icon(gpui_kit_assets::IconName::ArrowUp)
                    .accessibility_label(tr("Attach to message"))
                    .on_click(move |_, window, cx| {
                        let Some(view) = view.upgrade() else { return; };
                        let view = view.read(cx);
                        let (desktop, Some(attachment), original, label) = (
                            view.desktop.clone(), view.image.clone(), view.original.clone(), view.label.clone(),
                        ) else { return };
                        let attached = match attachment {
                            ViewerImage::Conversation(image) => image.attach(original, &label, &desktop, window, cx),
                            ViewerImage::Drawing(image) => desktop.update(cx, |app, cx| {
                                app.attach_downloaded_image(image, &label, window, cx)
                            }).unwrap_or(false),
                        };
                        if attached {
                            close_focus(window, cx);
                            let _ = desktop.update(cx, |app, cx| app.focus_composer(window, cx));
                        }
                    })
    }
}

fn use_remote(
    url: &SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Option<Result<Arc<RemoteData>, ImageCacheError>> {
    let data = window.use_asset::<RemoteImage>(url, cx);
    Budget::touch(Key::Remote(url.clone()), window, cx);
    data
}

struct RemoteImage;

/// Only the preview stays cached; the viewer and attach download the original again.
struct RemoteData {
    preview: Arc<RenderImage>,
    natural: Size<gpui::DevicePixels>,
}

impl Asset for RemoteImage {
    type Source = SharedString;
    type Output = Result<Arc<RemoteData>, ImageCacheError>;

    fn load(
        url: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let svg = cx.svg_renderer();
        let load = cx.background_executor().spawn(async move {
            let full = download(&url)?.to_image_data(svg.clone())?;
            let natural = full.size(0);
            let preview = match thumbnail_bitmap(&full) {
                Some(bitmap) => Image::from_bytes(ImageFormat::Bmp, bitmap).to_image_data(svg)?,
                None => full,
            };
            Ok(Arc::new(RemoteData { preview, natural }))
        });
        async move { load.await }
    }
}

struct RemoteOriginal;

impl Asset for RemoteOriginal {
    type Source = SharedString;
    type Output = Result<Arc<Image>, ImageCacheError>;

    fn load(
        url: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let load = cx.background_executor().spawn(async move { download(&url) });
        async move { load.await }
    }
}

fn download(url: &str) -> Result<Arc<Image>, ImageCacheError> {
    let failed = || ImageCacheError::Asset(tr("The image could not be downloaded.").into());
    let output = Command::new("curl")
        .args([
            "-q",
            "--silent",
            "--fail",
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-time",
            "12",
            "--connect-timeout",
            "4",
            "--max-filesize",
            "16000000",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| failed())?;
    let bytes = output.stdout;
    if !output.status.success() || bytes.is_empty() || bytes.len() > 16_000_000 {
        return Err(failed());
    }
    Ok(Arc::new(encoded_image(bytes)))
}

fn encoded_image(bytes: Vec<u8>) -> Image {
    let kind = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ImageFormat::Jpeg
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ImageFormat::Gif
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        ImageFormat::Webp
    } else if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else {
        ImageFormat::Svg
    };
    Image::from_bytes(kind, bytes)
}

fn image_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame))
        .map(<[u8]>::len)
        .sum()
}

#[derive(Clone, PartialEq)]
enum Key {
    Thumbnail(Arc<Path>),
    Remote(SharedString),
    Item(Resource),
}

struct Entry {
    key: Key,
    item: Option<ImageCacheItem>,
    bytes: usize,
    // The load finished (decoded or failed), so `bytes` is final.
    resolved: bool,
    used: u64,
}

impl Entry {
    /// Reads the load's result without starting one; GPUI holds the decode from here on, drawn or not.
    fn resolve(&mut self, cx: &mut App) {
        let state = match &self.key {
            Key::Thumbnail(path) => cx.fetch_asset::<Thumbnail>(path).map(|r| r.map(|i| image_bytes(&i))),
            Key::Remote(url) => cx.fetch_asset::<RemoteImage>(url).map(|r| r.map(|d| image_bytes(&d.preview))),
            Key::Item(_) => self.item.as_ref().and_then(ImageCacheItem::get).map(|r| r.map(|i| image_bytes(&i))),
        };
        if let Some(state) = state {
            self.bytes = state.unwrap_or(0);
            self.resolved = true;
        }
    }

    fn release(self, window: &mut Window, cx: &mut App) {
        match self.key {
            Key::Thumbnail(path) => {
                if let Some(Ok(image)) = window.get_asset::<Thumbnail>(&path, cx) {
                    cx.drop_image(image, Some(window));
                }
                cx.remove_asset::<Thumbnail>(&path);
            }
            Key::Remote(url) => {
                if let Some(Ok(data)) = window.get_asset::<RemoteImage>(&url, cx) {
                    cx.drop_image(data.preview.clone(), Some(window));
                }
                cx.remove_asset::<RemoteImage>(&url);
            }
            Key::Item(_) => {
                if let Some(Ok(image)) = self.item.and_then(|item| item.get()) {
                    cx.drop_image(image, Some(window));
                }
            }
        }
    }
}

/// Decoded conversation images share one pixel budget. The oldest go first, but never one
/// drawn in this frame or the last, so a screen with many images does not thrash.
/// One epoch for the app is enough: only the main window (main.rs) draws conversation images.
#[derive(Default)]
struct Budget {
    entries: Vec<Entry>,
    epoch: u64,
    epoch_scheduled: bool,
    // The epoch whose pass left every entry resolved; until a new entry or epoch, another pass changes nothing.
    settled: Option<u64>,
}

impl Global for Budget {}

impl Budget {
    const BYTES: usize = 80 << 20;

    /// Marks the image drawn this frame, settles sizes of finished loads, then evicts.
    fn touch(key: Key, window: &mut Window, cx: &mut App) {
        let budget = cx.default_global::<Self>();
        let epoch = budget.epoch;
        let added = match budget.entries.iter_mut().find(|entry| entry.key == key) {
            Some(entry) => {
                entry.used = epoch;
                false
            }
            None => {
                budget.entries.push(Entry { key, item: None, bytes: 0, resolved: false, used: epoch });
                true
            }
        };
        if !std::mem::replace(&mut budget.epoch_scheduled, true) {
            window.on_next_frame(|_, cx| {
                let budget = cx.default_global::<Self>();
                budget.epoch += 1;
                budget.epoch_scheduled = false;
            });
        }
        if !added && budget.settled == Some(epoch) {
            return;
        }
        let mut entries = std::mem::take(&mut budget.entries);
        for entry in entries.iter_mut().filter(|entry| !entry.resolved) {
            entry.resolve(cx);
        }
        // Off-screen loads still running, and failures, hold nothing worth keeping.
        let (mut kept, mut evicted): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|entry| entry.bytes > 0 || entry.used + 1 >= epoch);
        let mut total: usize = kept.iter().map(|entry| entry.bytes).sum();
        while total > Self::BYTES {
            let Some(index) = kept
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.used + 1 < epoch)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(index, _)| index)
            else {
                break;
            };
            let entry = kept.swap_remove(index);
            total -= entry.bytes;
            evicted.push(entry);
        }
        let budget = cx.default_global::<Self>();
        budget.settled = kept.iter().all(|entry| entry.resolved).then_some(epoch);
        budget.entries = kept;
        for entry in evicted {
            entry.release(window, cx);
        }
    }
}

#[derive(Default)]
pub(super) struct Images;

impl Images {
    pub(super) fn entity(cx: &mut App) -> Entity<Self> {
        if let Some(cache) = cx.try_global::<ConversationImageCache>() {
            return cache.0.clone();
        }
        let cache = cx.new(|_| Self::default());
        cx.set_global(ConversationImageCache(cache.clone()));
        cache
    }

    pub(super) fn thumbnail(path: PathBuf) -> ImageSource {
        let path: Arc<Path> = path.into();
        ImageSource::Custom(Arc::new(move |window, cx| {
            Self::load_thumbnail(&path, window, cx)
        }))
    }

    fn load_thumbnail(
        path: &Arc<Path>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let image = window.use_asset::<Thumbnail>(path, cx);
        Budget::touch(Key::Thumbnail(path.clone()), window, cx);
        image
    }
}

struct Thumbnail;

impl Asset for Thumbnail {
    type Source = Arc<Path>;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let svg = cx.svg_renderer();
        let load = ImgResourceLoader::load(Resource::Path(source), cx);
        async move {
            let image = load.await?;
            if let Some(bitmap) = thumbnail_bitmap(&image) {
                Ok(Image::from_bytes(ImageFormat::Bmp, bitmap).to_image_data(svg)?)
            } else {
                Ok(image)
            }
        }
    }
}

fn thumbnail_bitmap(image: &RenderImage) -> Option<Vec<u8>> {
    const LONGEST_SIDE: usize = 640;
    const HEADER: usize = 122;
    let size = image.size(0);
    let width = usize::try_from(size.width.0).ok()?;
    let height = usize::try_from(size.height.0).ok()?;
    let longest = width.max(height);
    if width == 0 || height == 0 || longest <= LONGEST_SIDE {
        return None;
    }
    let w = (width * LONGEST_SIDE / longest).max(1);
    let h = (height * LONGEST_SIDE / longest).max(1);
    let pixels = image.as_bytes(0)?;
    // A top-down BGRA bitmap lets GPUI reuse its decoder and preserve transparency.
    let mut bitmap = vec![0; HEADER + w * h * 4];
    bitmap[0..2].copy_from_slice(b"BM");
    let len = bitmap.len();
    for (at, value) in [
        (2, len as u32),
        (10, HEADER as u32),
        (14, 108),
        (18, w as u32),
        (22, (-(h as i32)) as u32),
        (26, 1 | (32 << 16)),
        (30, 3),
        (34, (w * h * 4) as u32),
        (54, 0x00ff0000),
        (58, 0x0000ff00),
        (62, 0x000000ff),
        (66, 0xff000000),
        (70, 0x73524742),
    ] {
        bitmap[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (y, row) in bitmap[HEADER..].chunks_exact_mut(w * 4).enumerate() {
        let src = (y * height / h) * width;
        for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
            let at = (src + x * width / w) * 4;
            pixel.copy_from_slice(pixels.get(at..at + 4)?);
        }
    }
    Some(bitmap)
}

impl ImageCache for Images {
    fn load(
        &mut self,
        source: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        if let Resource::Path(path) = source {
            return Self::load_thumbnail(path, window, cx);
        }
        let key = Key::Item(source.clone());
        let cached = cx
            .default_global::<Budget>()
            .entries
            .iter()
            .find(|entry| entry.key == key)
            .and_then(|entry| entry.item.as_ref().map(|item| item.use_image(window)));
        let image = cached.unwrap_or_else(|| {
            let item = ImageCacheItem::new(source, cx);
            let image = item.use_image(window);
            let entry = Entry { key: key.clone(), item: Some(item), bytes: 0, resolved: false, used: 0 };
            let budget = cx.default_global::<Budget>();
            budget.entries.push(entry);
            budget.settled = None;
            image
        });
        Budget::touch(key, window, cx);
        image
    }
}
