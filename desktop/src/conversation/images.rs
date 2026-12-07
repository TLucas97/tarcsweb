use crate::i18n::tr;
use crate::shell::Desktop;
use crate::theme::{Appearance, Palette, focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus}};
use gpui::{
    App, AppContext as _, Asset, Bounds, Context, Entity, Global, Image, ImageCache,
    ImageCacheError, ImageCacheItem, ImageFormat, ImageSource, ImgResourceLoader,
    InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Pixels, Point, Render,
    RenderImage, Resource, Role, SharedString, Size, StatefulInteractiveElement, Styled,
    StyledImage, WeakEntity, Window, canvas, div, img, point, px,
};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};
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

    pub(super) fn thumbnail(&self) -> ImageSource {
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
        ImageViewer::open(ViewerImage::Conversation(self.clone()), label, desktop, full_bleed, window, cx);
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
    div()
        .id("thumbnail-actions")
        .absolute()
        .top(px(5.))
        .right(px(5.))
        .group_hover("attachable-image", |style| style.opacity(1.))
        .in_focus(|style| style.opacity(1.))
        .opacity(0.)
        .child(
            super::action("attach-thumbnail", "Attach image to message")
                .icon(gpui_kit_assets::IconName::ArrowUp)
                .tooltip(tr("Attach image to message"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    image.attach(None, &label, &desktop, window, cx);
                }),
        )
}

#[derive(Clone)]
enum ViewerImage {
    Conversation(ConversationImage),
    Drawing(Arc<Image>),
}

struct ImageViewer {
    image: ViewerImage,
    cache: Entity<gpui::RetainAllImageCache>,
    original: Option<Arc<Image>>,
    desktop: WeakEntity<Desktop>,
    label: SharedString,
    gesture: Viewport,
}

struct Viewport {
    bounds: Bounds<Pixels>,
    zoom: f32,
    offset: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            bounds: Bounds::default(),
            zoom: 1.,
            offset: point(px(0.), px(0.)),
            drag: None,
        }
    }
}

impl Viewport {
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
    ImageViewer::open(ViewerImage::Drawing(image), tr("Drawing for this explanation").into(), desktop, false, window, cx);
}

impl ImageViewer {
    fn open(
        image: ViewerImage,
        label: SharedString,
        desktop: WeakEntity<Desktop>,
        full_bleed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let label = if label.is_empty() { tr("Image").into() } else { label };
        let palette = desktop.upgrade().map_or_else(
            || Palette::new(Appearance::Light),
            |entity| entity.read(cx).palette,
        );
        // The viewer owns its full-size decode; closing it frees the texture.
        let cache = gpui::RetainAllImageCache::new(cx);
        let view = cx.new(|cx| {
            cx.on_release(|viewer: &mut ImageViewer, cx| {
                if let ViewerImage::Conversation(ConversationImage::Remote(url)) = &viewer.image {
                    cx.remove_asset::<RemoteOriginal>(url);
                }
                if let Some(original) = viewer.original.take() {
                    original.remove_asset(cx);
                }
            })
            .detach();
            ImageViewer {
                image,
                cache,
                original: None,
                desktop,
                label: label.clone(),
                gesture: Viewport::default(),
            }
        });
        let actions = view.downgrade();
        let overlay = FocusOverlay::new(
            label,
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
        ).actions(move |_, _| Self::attachment_button(actions.clone()));
        open_focus(overlay, window, cx);
    }
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let size = self.gesture.bounds.size;
        let weak = cx.weak_entity();
        let zoom = self.gesture.zoom;
        let offset = self.gesture.offset;
        // Never the conversation's `Images` cache: it serves every path as a 640 px thumbnail.
        let remote = match &self.image {
            ViewerImage::Conversation(ConversationImage::Remote(url)) => use_remote(url, window, cx).and_then(Result::ok),
            _ => None,
        };
        if let ViewerImage::Conversation(ConversationImage::Remote(url)) = &self.image
            && self.original.is_none()
        {
            self.original = window.use_asset::<RemoteOriginal>(url, cx).and_then(Result::ok);
        }
        let source: ImageSource = match &self.image {
            ViewerImage::Conversation(ConversationImage::Local(path)) => path.clone().into(),
            ViewerImage::Conversation(image @ ConversationImage::Remote(_)) => self
                .original
                .clone()
                .map_or_else(|| image.thumbnail(), Into::into),
            ViewerImage::Drawing(image) => image.clone().into(),
        };
        // The decoded size makes double-click land on the picture's own pixels, as on the web.
        let natural = match &self.image {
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
        div()
            .id("image-viewport")
            .relative()
            .w(size.width)
            .h(size.height)
            .overflow_hidden()
            .on_scroll(cx.listener(|view, event: &gpui::ScrollEvent, _, cx| {
                let dy = f32::from(event.delta.pixel_delta(px(16.)).y);
                let sensitivity = if event.modifiers.control { 0.01 } else { 0.002 };
                view.gesture
                    .zoom(view.gesture.zoom * (dy * sensitivity).exp(), event.position);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, _, _| {
                    if view.gesture.zoom > 1. {
                        view.gesture.drag = Some(event.position);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(last) = view.gesture.drag.replace(event.position)
                {
                    view.gesture.offset += event.position - last;
                    cx.notify();
                } else {
                    view.gesture.drag = None;
                }
            }))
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
                                .left(offset.x + size.width * (1. - zoom) / 2.)
                                .top(offset.y + size.height * (1. - zoom) / 2.)
                                .w(size.width * zoom)
                                .h(size.height * zoom)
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
    }
}

impl ImageViewer {
    fn attachment_button(view: WeakEntity<Self>) -> Button {
        Button::new("send-image-to-chat").cursor_pointer()
                    .small()
                    .ghost()
                    .icon(gpui_kit_assets::IconName::ArrowUp)
                    .label(tr("Attach to message"))
                    .on_click(move |_, window, cx| {
                        let Some(view) = view.upgrade() else { return; };
                        let view = view.read(cx);
                        let (desktop, attachment, original, label) = (
                            view.desktop.clone(), view.image.clone(), view.original.clone(), view.label.clone(),
                        );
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
    Ok(Arc::new(Image::from_bytes(kind, bytes)))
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
