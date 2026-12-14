use super::*;
use crate::{
    conversation::images::ConversationImage,
    live_frame::{Fit, LivePage, Mode, PageEvent, PageSpec, Staged},
    media::pdf::{Mode as NativeMode, NativePdf, Unavailable},
    protocol::GenImage,
    state::ConnectionState,
    theme::tooltip::{Tip, media_icon},
};
use gpui::{AnyView, AppContext, Context, Entity, Render};
use gpui_component::{
    Disableable, Selectable, Sizable,
    input::{Input, InputEvent, InputState},
};
use gpui_kit_assets::IconName;
use serde_json::json;
use std::sync::Arc;

const WIDTH: f32 = 660.;
const HEIGHT: f32 = 440.;
const PDF_ASSETS: &str = "/pdfjs";

#[derive(IntoElement)]
pub(super) struct PdfCard {
    key: SharedString,
    image: GenImage,
    target: Target,
    palette: Palette,
    full: bool,
}

impl PdfCard {
    pub(super) fn new(image: &GenImage, index: usize, target: Target, palette: Palette, full: bool) -> Self {
        Self {
            key: format!("pdf:{}:{}:{index}:{full}", target.session, target.id).into(),
            image: image.clone(),
            target,
            palette,
            full,
        }
    }
}

impl RenderOnce for PdfCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let view = window.use_keyed_state(self.key.clone(), cx, |window, cx| {
            let native = pdf_input(&self.target.desktop, &self.image.src, self.image.local_path.as_deref(), cx).map(|input| {
                let mode = if self.full { NativeMode::Full } else { NativeMode::Card };
                let native = cx.new(|cx| NativePdf::new(input, mode, palette, window, cx));
                // The PDF library is missing at runtime: offer the system viewer instead of a blank card.
                cx.subscribe(&native, |reader: &mut Reader, _, _: &Unavailable, cx| {
                    reader.native = None;
                    reader.unavailable = true;
                    cx.notify();
                }).detach();
                native
            });
            let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search in PDF")));
            cx.subscribe(&query, |reader, _, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    reader.search(cx);
                }
            }).detach();
            let mut reader = Reader {
                native,
                page: None,
                query,
                total: 0,
                current: 1,
                matches: None,
                searching: false,
                search_failed: false,
                zoom: 100,
                fit_width: false,
                error: None,
                unavailable: false,
                card: self,
            };
            if reader.native.is_none() {
                reader.start_legacy(cx);
            }
            reader
        });
        view.update(cx, |reader, _| reader.card.palette = palette);
        AnyView::from(view)
    }
}

struct Reader {
    native: Option<Entity<NativePdf>>,
    page: Option<Entity<LivePage>>,
    query: Entity<InputState>,
    total: u64,
    current: u64,
    matches: Option<(u64, u64)>,
    searching: bool,
    search_failed: bool,
    zoom: i16,
    fit_width: bool,
    error: Option<&'static str>,
    unavailable: bool,
    card: PdfCard,
}

impl Reader {
    fn start_legacy(&mut self, cx: &mut Context<Self>) {
        let card = &self.card;
        self.page = backend(&card.target.desktop, cx).filter(|_| {
            card.image.src.starts_with("/files/local/")
        }).map(|origin| {
            let page = live_frame::page_for(spec(card.key.clone(), &origin, &card.image.src, WIDTH, HEIGHT, false), cx);
            cx.subscribe(&page, Reader::on_page_event).detach();
            page
        });
    }

    fn on_page_event(&mut self, page: Entity<LivePage>, event: &PageEvent, cx: &mut Context<Self>) {
        match event {
            PageEvent::Bridge(data) => {
                if let Some(total) = data["pages"].as_u64() {
                    self.total = total;
                }
                if let Some(current) = data["page"].as_u64() {
                    self.current = current;
                }
                if let Some(total) = data["matches"].as_u64() {
                    self.matches = Some((data["match"].as_u64().unwrap_or(0), total));
                    self.searching = false;
                }
                if data["searchError"] == true {
                    self.search_failed = true;
                    self.searching = false;
                }
                if let Some(error) = data["pdfError"].as_str() {
                    self.error = Some(if error == "password" {
                        "This PDF needs a password."
                    } else {
                        "Could not open the PDF."
                    });
                }
            }
            PageEvent::Ready if page.read(cx).failure().is_some() => {
                self.error = Some("Could not open the PDF.");
            }
            PageEvent::Ready => return,
        }
        cx.notify();
    }

    fn post(&self, command: Value, cx: &App) {
        if let Some(page) = &self.page {
            page.read(cx).post(command);
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.total == 0 || self.error.is_some() || self.searching {
            return;
        }
        let value = self.query.read(cx).value();
        self.matches = None;
        self.search_failed = false;
        self.searching = true;
        self.post(json!({ "search": value.trim() }), cx);
        cx.notify();
    }
}

impl Render for Reader {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.card.palette;
        if let Some(native) = &self.native {
            native.update(cx, |pdf, cx| pdf.set_palette(p, cx));
            return native.clone().into_any_element();
        }
        if self.unavailable {
            return self.unavailable_state().into_any_element();
        }
        let button = |id| Button::new(id).small().ghost().cursor_pointer();
        let icon_button = |id: &'static str, icon: IconName, label: &'static str| {
            button(id).icon(media_icon(icon)).accessibility_label(tr(label))
        };
        let tipped = |id: &'static str, label: &'static str, button: Button| {
            Tip::new(SharedString::from(format!("{id}-tip")), tr(label), button)
        };
        if let Some(error) = self.error.or(self.page.is_none().then_some("Could not open the PDF.")) {
            return message(p, tr(error), true).into_any_element();
        }
        let mode = if self.card.full { Mode::Full } else { Mode::Card };
        let stage = self.page.as_ref().map(|page| live_frame::surface(page.clone(), mode, Fit::Reflow));
        let pending = self.total == 0;
        let has_matches = self.matches.is_some_and(|(_, total)| total > 0);
        let counter = if pending {
            String::new()
        } else {
            trf("Page {n} of {total}", &[("n", &self.current), ("total", &self.total)])
        };
        let prev = icon_button("pdf-prev", IconName::ChevronLeft, "Previous page")
            .disabled(pending || self.current <= 1)
            .on_click(cx.listener(|reader, _, _, cx| reader.post(json!({ "step": -1 }), cx)));
        let next = icon_button("pdf-next", IconName::ChevronRight, "Next page")
            .disabled(pending || self.current >= self.total)
            .on_click(cx.listener(|reader, _, _, cx| reader.post(json!({ "step": 1 }), cx)));
        let zoom_button = |id, icon, label, step: i16| {
            icon_button(id, icon, label)
                .disabled(pending || !(50..=200).contains(&(self.zoom + step)))
                .on_click(cx.listener(move |reader, _, _, cx| {
                    reader.zoom += step;
                    reader.post(json!({ "zoom": reader.zoom, "fitWidth": reader.fit_width }), cx);
                    cx.notify();
                }))
        };
        let match_button = |id, icon, label, direction| {
            icon_button(id, icon, label).disabled(!has_matches || self.searching)
                .on_click(cx.listener(move |reader, _, _, cx| reader.post(json!({ "matchStep": direction }), cx)))
        };
        let status = if self.searching {
            Some(tr("Searching…").to_owned())
        } else if self.search_failed {
            Some(tr("Search unavailable").to_owned())
        } else {
            self.matches.map(|(index, total)| {
                if total == 0 {
                    tr("No matches").to_owned()
                } else {
                    format!("{index} / {total}{}", if total >= 1000 { "+" } else { "" })
                }
            })
        };
        div().w_full().when(self.card.full, |card| card.h_full())
            .flex().flex_col().bg(p.surface)
            .child(div().relative().w_full().overflow_hidden().bg(p.soft)
                .when(self.card.full, |stage| stage.flex_1().min_h_0())
                .children(stage)
                .children(pending.then(|| {
                    div().absolute().inset_0().flex().items_center().justify_center().bg(p.soft)
                        .child(muted(p, tr("Loading the PDF…")))
                })))
            .child(div().flex().flex_none().flex_wrap().items_center().gap(px(4.)).p(px(8.))
                .child(tipped("pdf-prev", "Previous page", prev))
                .child(muted(p, counter).font_family(CODE_FONT))
                .child(tipped("pdf-next", "Next page", next))
                .child(div().w(px(180.)).max_w_full().child(Input::new(&self.query).disabled(pending)))
                .child(tipped("pdf-search", "Search in PDF", icon_button("pdf-search", IconName::Search, "Search in PDF")
                    .disabled(pending || self.searching)
                    .on_click(cx.listener(|reader, _, _, cx| reader.search(cx)))))
                .children(status.map(|status| muted(p, status)))
                .children(self.matches.filter(|(_, total)| *total > 0).map(|_| {
                    div().flex()
                        .child(tipped("pdf-match-prev", "Previous match", match_button("pdf-match-prev", IconName::ChevronUp, "Previous match", -1)))
                        .child(tipped("pdf-match-next", "Next match", match_button("pdf-match-next", IconName::ChevronDown, "Next match", 1)))
                }))
                .child(div().flex_1())
                .child(tipped("pdf-zoom-out", "Zoom out", zoom_button("pdf-zoom-out", IconName::Minus, "Zoom out", -25)))
                .child(muted(p, format!("{}%", self.zoom)).font_family(CODE_FONT))
                .child(tipped("pdf-zoom-in", "Zoom in", zoom_button("pdf-zoom-in", IconName::Plus, "Zoom in", 25)))
                .child(tipped("pdf-fit", "Fit width", icon_button("pdf-fit", IconName::ArrowLeftRight, "Fit width")
                    .selected(self.fit_width && self.zoom == 100)
                    .disabled(pending).on_click(cx.listener(|reader, _, _, cx| {
                        reader.fit_width = !reader.fit_width || reader.zoom != 100;
                        reader.zoom = 100;
                        reader.post(json!({ "zoom": 100, "fitWidth": reader.fit_width }), cx);
                        cx.notify();
                    })))))
            .into_any_element()
    }
}

impl Reader {
    // The PDF library is missing, so the file opens in the system viewer instead.
    fn unavailable_state(&self) -> impl IntoElement {
        let p = self.card.palette;
        let image = &self.card.image;
        let session = self.card.target.session.clone();
        let path = image.local_path.clone().unwrap_or_else(|| image.path.clone());
        let desktop = self.card.target.desktop.clone();
        let url = outside_target(image);
        let open = Button::new("pdf-system-viewer").cursor_pointer()
            .icon(IconName::ExternalLink)
            .label(tr("Open in system viewer"))
            .on_click(move |_, _, cx| {
                if cfg!(windows) && let Some(url) = &url {
                    cx.open_url(url);
                } else if !session.is_empty() {
                    let _ = desktop.update(cx, |app, _| {
                        app.request(ClientMessage::OpenLocal { session_id: session.clone(), path: path.clone() })
                    });
                } else if let Some(url) = &url {
                    cx.open_url(url);
                }
            });
        div().w_full()
            .when(self.card.full, |el| el.h_full())
            .when(!self.card.full, |el| el.h(px(HEIGHT)))
            .flex().flex_col().items_center().justify_center().gap(px(12.))
            .bg(p.soft)
            .child(media_icon(IconName::FileX).size(px(28.)).text_color(p.muted))
            .child(div().text_color(p.ink).child(tr("This PDF can't be shown here")))
            .child(open)
    }
}

pub(super) fn open(image: &GenImage, index: usize, title: SharedString, target: Target, palette: Palette, window: &mut Window, cx: &mut App) {
    let outside = image.clone();
    let image = image.clone();
    let overlay = FocusOverlay::new(title, palette, FocusMode::Fill, move |_, _, _| {
        PdfCard::new(&image, index, target.clone(), palette, true)
    }).actions(move |_, _| div().children(outside_button(&outside)));
    open_focus(overlay, window, cx);
}

pub(super) fn full_button(image: &GenImage, title: SharedString, target: Target, palette: Palette) -> Tip {
    let image = image.clone();
    let button = Button::new("pdf-full").small().ghost().cursor_pointer().icon(IconName::Maximize)
        .accessibility_label(tr("Full screen"))
        .on_click(move |_, window, cx| open(&image, 0, title.clone(), target.clone(), palette, window, cx));
    Tip::new("pdf-full-tip", tr("Full screen"), button)
}

pub(super) fn outside_button(image: &GenImage) -> Option<Tip> {
    let url = outside_target(image)?;
    let button = Button::new("pdf-outside").small().ghost().cursor_pointer()
        .icon(IconName::ExternalLink).accessibility_label(tr("Open outside"))
        .on_click(move |_, _, cx| cx.open_url(&url));
    Some(Tip::new("pdf-outside-tip", tr("Open outside"), button))
}

fn outside_target(image: &GenImage) -> Option<String> {
    let (_, path) = image.src.strip_prefix("/files/local/")?.split_once('/')?;
    #[cfg(windows)]
    {
        // ShellExecute accepts a native path and resolves the file association.
        let path = path.replace("%3A", ":").replace("%5C", "/").replace("%2F", "/");
        let path = path.strip_prefix("//").map_or_else(|| format!("/{path}"), str::to_owned);
        let file = gpui::http_client::Url::parse(&format!("file://{path}")).ok()?.to_file_path().ok()?;
        file.is_absolute().then(|| file.to_string_lossy().into_owned())
    }
    #[cfg(not(windows))]
    Some(format!("file:///{path}"))
}

#[derive(IntoElement)]
pub(super) struct PdfTile {
    src: String,
    local_path: Option<String>,
    key: SharedString,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    strip: bool,
    height: f32,
}

pub(super) fn tile(image: &GenImage, index: usize, target: &Target, palette: Palette, strip: bool, height: f32) -> PdfTile {
    PdfTile {
        src: image.src.clone(),
        local_path: image.local_path.clone(),
        key: format!("pdf-tile:{}:{}:{index}:{strip}", target.session, target.id).into(),
        desktop: target.desktop.clone(),
        palette,
        strip,
        height,
    }
}

impl RenderOnce for PdfTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let view = window.use_keyed_state(self.key.clone(), cx, |window, cx| {
            let input = pdf_input(&self.desktop, &self.src, self.local_path.as_deref(), cx);
            let native = input.map(|input| {
                let native = cx.new(|cx| NativePdf::new(input, NativeMode::Thumbnail, palette, window, cx));
                cx.subscribe(&native, |preview: &mut Preview, _, _: &Unavailable, cx| {
                    preview.native = None;
                    preview.unavailable = true;
                    cx.notify();
                }).detach();
                native
            });
            let mut preview = Preview { tile: self, native, page: None, unavailable: false };
            if preview.native.is_none() {
                preview.start_legacy(cx);
            }
            preview
        });
        view.update(cx, |preview, _| preview.tile.palette = palette);
        AnyView::from(view)
    }
}

struct Preview {
    tile: PdfTile,
    native: Option<Entity<NativePdf>>,
    page: Option<Entity<LivePage>>,
    unavailable: bool,
}

impl Preview {
    fn dimensions(&self) -> (f32, f32) {
        if self.tile.strip { (54., 54.) } else { (self.tile.height * 0.82, self.tile.height) }
    }

    fn start_legacy(&mut self, cx: &mut Context<Self>) {
        let tile = &self.tile;
        let (width, height) = self.dimensions();
        self.page = backend(&tile.desktop, cx).filter(|_| tile.src.starts_with("/files/local/")).map(|origin| {
            let page = live_frame::page_for(spec(tile.key.clone(), &origin, &tile.src, width, height, true), cx);
            cx.subscribe(&page, |_, page, event, cx| {
                if matches!(event, PageEvent::Bridge(data) if data["painted"] == true) {
                    page.update(cx, |page, cx| page.snapshot(cx));
                }
            }).detach();
            page
        });
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.tile.palette;
        let (width, height) = self.dimensions();
        div().absolute().inset_0().flex().items_center().justify_center().bg(palette.surface)
            .children(self.native.as_ref().map(|native| {
                native.update(cx, |pdf, cx| pdf.set_palette(palette, cx));
                div().w(px(width)).h(px(height)).max_w_full().max_h_full().child(native.clone())
            }))
            .children(self.page.as_ref().map(|page| {
                live_frame::surface(page.clone(), Mode::Card, Fit::Reflow).inert(true)
                    .staged(Staged { width, height, radius: 6. })
            }))
            .children(self.unavailable.then(|| {
                media_icon(IconName::FileX).size(px(if self.tile.strip { 16. } else { 24. })).text_color(palette.muted)
            }))
            .children((!self.tile.strip).then(|| {
                tag(palette, tr("PDF"), "neutral").absolute().bottom(px(5.)).right(px(5.))
            }))
    }
}

fn backend(desktop: &WeakEntity<Desktop>, cx: &App) -> Option<String> {
    let desktop = desktop.upgrade()?;
    match desktop.read(cx).store.connection {
        ConnectionState::Connected { port, .. } => Some(format!("http://127.0.0.1:{port}")),
        _ => None,
    }
}

fn pdf_input(desktop: &WeakEntity<Desktop>, src: &str, local_path: Option<&str>, cx: &App) -> Option<ConversationImage> {
    if desktop.upgrade()?.read(cx).offline_replay
        && let Some(path) = local_path.map(std::path::Path::new).filter(|path| path.is_absolute())
    {
        return Some(ConversationImage::Local(path.to_owned()));
    }
    src.strip_prefix("/files/local/")?;
    let origin = backend(desktop, cx)?;
    Some(ConversationImage::Remote(format!("{origin}{src}").into()))
}

fn spec(key: SharedString, origin: &str, src: &str, width: f32, height: f32, tile: bool) -> PageSpec {
    let config = json!({
        "src": format!("{origin}{src}"), "assets": format!("{origin}{PDF_ASSETS}"), "tile": tile,
        "thumbnails": tr("Page thumbnails")
    });
    let config = config.to_string().replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    PageSpec {
        key,
        html: Arc::from(format!("<!doctype html><meta charset=\"utf-8\"><body data-pdf=\"{config}\">{PDF_HTML}")),
        title: tr("PDF").into(),
        width,
        height,
        interactive: !tile,
        theme: None,
        still: None,
        bridge: false,
        origin: None,
        composed: true,
    }
}

const PDF_HTML: &str = r#"
<style>
html { color-scheme: dark; background: #212121; }
body { margin: 0; display: flex; height: 100vh; }
#thumbs { flex: 0 0 88px; overflow: auto; background: #282828; padding: 8px 4px; }
#thumbs button { display: flex; flex-direction: column; align-items: center; gap: 4px; width: 100%; margin-bottom: 8px;
    border: 1px solid transparent; border-radius: 4px; padding: 4px; background: transparent; cursor: pointer; }
#thumbs button[aria-current="page"] { border-color: #d9aa50; }
#thumbs figure { width: 100%; background: white; margin: 0; }
#reader { flex: 1; min-width: 0; overflow: auto; scrollbar-gutter: stable; }
#pages { position: relative; display: grid; justify-items: center; gap: 12px; width: max-content; min-width: 100%;
    box-sizing: border-box; padding: 8px; }
.sheet { position: relative; background: white; }
canvas { display: block; width: 100%; height: 100%; }
.text-layer { position: absolute; inset: 0; overflow: clip; line-height: 1; transform-origin: 0 0; }
.text-layer[data-main-rotation="90"] { transform: rotate(90deg) translateY(-100%); }
.text-layer[data-main-rotation="180"] { transform: rotate(180deg) translate(-100%, -100%); }
.text-layer[data-main-rotation="270"] { transform: rotate(270deg) translateX(-100%); }
.text-layer span {
    position: absolute; color: transparent; white-space: pre; transform-origin: 0 0;
    font-size: calc(var(--text-scale-factor) * var(--font-height));
    transform: rotate(var(--rotate, 0deg)) scaleX(var(--scale-x, 1)) scale(calc(1 / var(--min-font-size)));
}
.text-layer ::selection { background: #277dfa57; color: transparent; }
::highlight(pdf-match) { background: #ffb82b95; color: transparent; }
body[data-tile="true"] { display: grid; place-items: center; }
body[data-tile="true"] > canvas { width: auto; height: auto; }
</style>
<script>
const {src, assets, tile, thumbnails} = JSON.parse(document.body.dataset.pdf);
document.body.dataset.tile = tile;
const report = payload => window.__protoHost?.(JSON.stringify(payload));
const sheets = [], rail = [];
const papers = new Map(), thumbs = new Map();
let engine, pdf, firstSize, reader, pages, nav, readerWidth, readerHeight;
let current = 1, zoom = 100, fitWidth = false;
let matches = [], matchIndex = 0;

async function textLayer(page, scaled) {
    const container = document.createElement('div');
    container.className = 'text-layer';
    container.style.cssText = '--total-scale-factor:' + scaled.scale * page.userUnit +
        ';--scale-round-x:1px;--scale-round-y:1px;--text-scale-factor:calc(var(--total-scale-factor)*var(--min-font-size))';
    const content = await page.getTextContent();
    const layer = new engine.TextLayer({container, viewport: scaled, textContentSource: content});
    await layer.render();
    return {container, divs: layer.textDivs, items: content.items};
}

function highlight(reveal) {
    const hit = matches[matchIndex];
    const text = hit && papers.get(hit.page)?.text;
    CSS.highlights.delete('pdf-match');
    if (!text) return;
    const ranges = [];
    let offset = 0;
    text.items.forEach((item, index) => {
        const node = text.divs[index]?.firstChild;
        const end = offset + item.str.length;
        if (node && end > hit.offset && offset < hit.end) {
            const range = new Range();
            range.setStart(node, Math.max(0, hit.offset - offset));
            range.setEnd(node, Math.min(item.str.length, hit.end - offset));
            ranges.push(range);
        }
        offset = end + (item.hasEOL ? 1 : 0);
    });
    CSS.highlights.set('pdf-match', new Highlight(...ranges));
    if (reveal && ranges[0]) {
        reader.scrollTop += ranges[0].getBoundingClientRect().top - reader.getBoundingClientRect().top - 32;
    }
}

function fit(natural, boxWidth, boxHeight) {
    const width = Math.max(1, boxWidth) / natural.width;
    const height = Math.max(1, boxHeight) / natural.height;
    return (fitWidth ? width : Math.min(width, height)) * zoom / 100;
}

function paperSize(sheet) {
    const natural = sheet.natural ?? firstSize;
    const scale = fit(natural, readerWidth - 16, readerHeight - 16);
    sheet.style.width = natural.width * scale + 'px';
    sheet.style.height = natural.height * scale + 'px';
    return scale;
}

async function paint(number, small) {
    const cache = small ? thumbs : papers;
    if (cache.has(number)) return cache.get(number).done;
    const view = {};
    cache.set(number, view);
    view.done = draw(view, cache, number, small);
    return view.done;
}

async function draw(view, cache, number, small) {
    const page = await pdf.getPage(number);
    if (cache.get(number) !== view) return;
    const natural = page.getViewport({scale: 1});
    const sheet = tile ? document.body : small ? rail[number - 1].firstElementChild : sheets[number - 1];
    sheet.natural = natural;
    const scale = tile ? fit(natural, innerWidth - 8, innerHeight - 8)
        : small ? sheet.clientWidth / natural.width : paperSize(sheet);
    if (small) sheet.style.aspectRatio = natural.width / natural.height;
    const canvas = document.createElement('canvas');
    const density = small ? 1 : Math.min(window.devicePixelRatio, 2);
    const scaled = page.getViewport({scale: scale * density});
    canvas.width = Math.ceil(scaled.width);
    canvas.height = Math.ceil(scaled.height);
    view.job = page.render({canvas, viewport: scaled, background: '#fff'});
    try {
        await view.job.promise;
    } catch (error) {
        if (error.name === 'RenderingCancelledException') return;
        throw error;
    }
    if (cache.get(number) !== view) return;
    if (tile) {
        canvas.style.width = scaled.width / density + 'px';
        canvas.style.height = scaled.height / density + 'px';
        sheet.append(canvas);
        report({painted: true});
        return;
    }
    sheet.replaceChildren(canvas);
    if (!small) {
        const text = await textLayer(page, page.getViewport({scale}));
        if (cache.get(number) !== view) return;
        sheet.append(text.container);
        view.text = text;
        if (matches[matchIndex]?.page === number) highlight(false);
    }
    page.cleanup();
}

function discard(cache, number, element, clear) {
    cache.get(number)?.job?.cancel();
    cache.delete(number);
    if (clear) element.replaceChildren();
}

function setCurrent(number) {
    if (number === current) return;
    rail[current - 1].removeAttribute('aria-current');
    current = number;
    rail[current - 1].setAttribute('aria-current', 'page');
    const button = rail[current - 1];
    if (button.offsetTop < nav.scrollTop || button.offsetTop + button.offsetHeight > nav.scrollTop + nav.clientHeight) {
        nav.scrollTop = button.offsetTop - 8;
    }
    report({page: current});
}

async function showPage(number, revealMatch = false) {
    if (number < 1 || number > pdf.numPages) return;
    setCurrent(number);
    reader.scrollTop = sheets[number - 1].offsetTop - 8;
    if (revealMatch) {
        await paint(number, false);
        if (matches[matchIndex]?.page === number) highlight(true);
    }
}

async function showMatch() {
    report({matches: matches.length, match: matches.length && matchIndex + 1});
    if (matches.length) await showPage(matches[matchIndex].page, true);
    else highlight(false);
}

async function search(query) {
    matches = [];
    matchIndex = 0;
    if (query) {
        const pattern = new RegExp(RegExp.escape(query), 'giu');
        for (let number = 1; number <= pdf.numPages && matches.length < 1000; number++) {
            const page = await pdf.getPage(number);
            const content = await page.getTextContent();
            const text = content.items.map(item => item.str + (item.hasEOL ? ' ' : '')).join('');
            for (const hit of text.matchAll(pattern)) {
                matches.push({page: number, offset: hit.index, end: hit.index + hit[0].length});
                if (matches.length >= 1000) break;
            }
            page.cleanup();
        }
    }
    await showMatch();
}

function failed(error) {
    report({pdfError: error.name === 'PasswordException' ? 'password' : 'load'});
}

function observe(root, small) {
    const cache = small ? thumbs : papers;
    return new IntersectionObserver(entries => {
        for (const entry of entries) {
            const number = Number(entry.target.dataset.page);
            if (entry.isIntersecting) paint(number, small).catch(failed);
            else discard(cache, number, small ? entry.target.firstElementChild : entry.target, true);
        }
    }, {root, rootMargin: '50% 0px'});
}

function resize() {
    const anchor = sheets[current - 1];
    const offset = reader.scrollTop - anchor.offsetTop;
    const previousHeight = anchor.offsetHeight || 1;
    const active = [...papers.keys()];
    readerWidth = reader.clientWidth;
    readerHeight = reader.clientHeight;
    for (const sheet of sheets) paperSize(sheet);
    reader.scrollTop = anchor.offsetTop + offset * anchor.offsetHeight / previousHeight;
    for (const number of active) {
        discard(papers, number, sheets[number - 1], false);
        paint(number, false).catch(failed);
    }
}

async function start() {
    engine = await import(assets + '/pdf.mjs');
    engine.GlobalWorkerOptions.workerSrc = assets + '/pdf.worker.mjs';
    pdf = await engine.getDocument({url: src, isEvalSupported: false, useWasm: false}).promise;
    if (tile) {
        await paint(1, false);
        await pdf.destroy();
        return;
    }
    firstSize = (await pdf.getPage(1)).getViewport({scale: 1});
    nav = document.createElement('nav');
    nav.id = 'thumbs';
    nav.style.position = 'relative';
    nav.setAttribute('aria-label', thumbnails);
    reader = document.createElement('div');
    reader.id = 'reader';
    pages = document.createElement('div');
    pages.id = 'pages';
    reader.append(pages);
    document.body.append(nav, reader);
    readerWidth = reader.clientWidth;
    readerHeight = reader.clientHeight;
    const pageObserver = observe(reader, false), thumbObserver = observe(nav, true);
    for (let number = 1; number <= pdf.numPages; number++) {
        const sheet = document.createElement('div');
        sheet.className = 'sheet';
        sheet.dataset.page = number;
        paperSize(sheet);
        sheets.push(sheet);
        pages.append(sheet);
        pageObserver.observe(sheet);
        const button = document.createElement('button');
        button.dataset.page = number;
        const figure = document.createElement('figure');
        figure.style.aspectRatio = firstSize.width / firstSize.height;
        button.append(figure, String(number));
        button.onclick = () => showPage(number).catch(failed);
        rail.push(button);
        nav.append(button);
        thumbObserver.observe(button);
    }
    rail[0].setAttribute('aria-current', 'page');
    let scrollFrame = 0;
    reader.addEventListener('scroll', () => {
        if (scrollFrame) return;
        scrollFrame = requestAnimationFrame(() => {
            scrollFrame = 0;
            if (reader.scrollTop > 0 && reader.scrollTop + reader.clientHeight >= reader.scrollHeight - 1) {
                setCurrent(sheets.length);
                return;
            }
            const line = reader.scrollTop + Math.min(120, reader.clientHeight * 0.3);
            let lo = 0, hi = sheets.length - 1;
            while (lo < hi) {
                const mid = Math.ceil((lo + hi) / 2);
                if (sheets[mid].offsetTop <= line) lo = mid;
                else hi = mid - 1;
            }
            setCurrent(lo + 1);
        });
    }, {passive: true});
    report({pages: pdf.numPages, page: 1});
    addEventListener('resize', resize);
    addEventListener('message', async event => {
        if (event.source !== window) return;
        const command = event.data;
        try {
            if (command.step) await showPage(current + command.step);
            if (command.zoom) {
                zoom = command.zoom;
                fitWidth = command.fitWidth === true;
                resize();
            }
            if (command.matchStep && matches.length) {
                matchIndex = (matchIndex + command.matchStep + matches.length) % matches.length;
                await showMatch();
            }
            if (typeof command.search === 'string') {
                try {
                    await search(command.search);
                } catch {
                    report({searchError: true});
                }
            }
        } catch (error) {
            failed(error);
        }
    });
}
start().catch(failed);
</script>
"#;
