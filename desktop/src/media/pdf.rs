mod layout;
mod worker;

use crate::{
    conversation::images::ConversationImage,
    i18n::{tr, trf},
    theme::{
        Appearance, CODE_FONT, Palette,
        focus_overlay::{FocusMode, FocusOverlay, open_focus},
        tooltip::{media_icon, tip},
    },
};
use gpui::{prelude::*, *};
use gpui_component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use gpui_kit_assets::IconName;
use layout::{Layout, project};
use std::{
    cell::Cell,
    collections::HashMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};
use worker::{Event, MATCH_LIMIT, Match, Rect, Request, TextPoint, Tile};

const CACHE_BYTES: usize = 48 * 1024 * 1024;
static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    Card,
    Full,
    Thumbnail,
}

pub(crate) struct Unavailable;
impl EventEmitter<Unavailable> for NativePdf {}

struct CachedTile {
    image: Arc<RenderImage>,
    used: u64,
}

pub(crate) struct NativePdf {
    id: usize,
    mode: Mode,
    palette: Palette,
    focus: FocusHandle,
    query: Entity<InputState>,
    error: Option<&'static str>,
    pages: Vec<(f32, f32)>,
    layout: Layout,
    viewport: Bounds<Pixels>,
    density: f32,
    scroll: Point<Pixels>,
    zoom: u16,
    fit_width: bool,
    busy: bool,
    used: u64,
    cache: HashMap<Tile, CachedTile>,
    bytes: usize,
    glyphs: HashMap<usize, Vec<Option<Rect>>>,
    selection: Option<(TextPoint, TextPoint)>,
    selecting: bool,
    scrollbar_drag: bool,
    copied: bool,
    searching: bool,
    matches: Option<Vec<Match>>,
    active_match: usize,
    first_paint: Option<Instant>,
    rendered_pages: Cell<usize>,
    _events: Task<()>,
}

impl NativePdf {
    pub(crate) fn new(
        input: ConversationImage,
        mode: Mode,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = async_channel::unbounded();
        if !worker::send(id, Request::Open(input, tx.clone())) {
            let _ = tx.try_send(Event::Unavailable);
        }
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search in PDF")));
        cx.subscribe(&query, |reader, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                reader.search(cx);
            }
        })
        .detach();
        cx.on_release_in(window, |pdf, window, _| {
            for (_, tile) in pdf.cache.drain() {
                let _ = window.drop_image(tile.image);
            }
        })
        .detach();
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update_in(cx, |pdf, window, cx| pdf.on_event(event, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            id,
            mode,
            palette,
            focus: cx.focus_handle(),
            query,
            error: None,
            pages: Vec::new(),
            layout: Layout::default(),
            viewport: Bounds::default(),
            density: 1.,
            scroll: Point::default(),
            zoom: 100,
            fit_width: false,
            busy: false,
            used: 0,
            cache: HashMap::new(),
            bytes: 0,
            glyphs: HashMap::new(),
            selection: None,
            selecting: false,
            scrollbar_drag: false,
            copied: false,
            searching: false,
            matches: None,
            active_match: 0,
            first_paint: std::env::var_os("TARCSWEB_PDF_TIMING").map(|_| Instant::now()),
            rendered_pages: Cell::new(0),
            _events: events,
        }
    }

    pub(crate) fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette.surface != palette.surface || self.palette.muted != palette.muted {
            self.palette = palette;
            cx.notify();
        }
    }

    pub(crate) fn pages_rendered(&self) -> usize {
        self.rendered_pages.get()
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Unavailable => {
                self.error = Some("Could not open the PDF.");
                cx.emit(Unavailable);
            }
            Event::Failed(error) => self.error = Some(error),
            Event::Opened(mut pages) => {
                if self.mode == Mode::Thumbnail {
                    pages.truncate(1);
                }
                self.pages = pages;
                self.relayout();
            }
            Event::Tile(key, pixels) => {
                let cost = pixels.as_raw().len();
                while self.bytes + cost > CACHE_BYTES {
                    let Some(key) = self
                        .cache
                        .iter()
                        .min_by_key(|(_, tile)| tile.used)
                        .map(|(key, _)| *key)
                    else {
                        break;
                    };
                    let obsolete = self.cache.remove(&key).unwrap();
                    let (w, h) = key.size();
                    self.bytes -= (w * h * 4) as usize;
                    let _ = window.drop_image(obsolete.image);
                }
                self.bytes += cost;
                self.cache.insert(
                    key,
                    CachedTile {
                        image: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])),
                        used: self.used,
                    },
                );
                self.busy = false;
            }
            Event::Text(page, glyphs) => {
                self.glyphs.insert(page, glyphs);
                self.busy = false;
            }
            Event::Matches(matches) => {
                self.matches = Some(matches);
                self.searching = false;
                self.active_match = 0;
                self.reveal_match();
            }
            Event::Copied(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.copied = true;
            }
        }
        self.schedule();
        cx.notify();
    }

    fn current(&self) -> usize {
        self.layout.current(self.scroll.y + px(18.))
    }

    fn relayout(&mut self) {
        self.layout = Layout::new(
            &self.pages,
            self.viewport.size,
            self.fit_width,
            f32::from(self.zoom) / 100.,
        );
        self.set_scroll(self.scroll);
    }

    fn set_scroll(&mut self, scroll: Point<Pixels>) -> bool {
        let limit = self.layout.limit(self.viewport.size);
        let next = point(
            scroll.x.clamp(px(0.), limit.x),
            scroll.y.clamp(px(0.), limit.y),
        );
        let moved = next != self.scroll;
        self.scroll = next;
        moved
    }

    fn goto(&mut self, page: usize) {
        self.set_scroll(point(self.scroll.x, self.layout.page(page).top() - px(12.)));
    }

    fn zoom(&mut self, zoom: u16, fit_width: bool, anchor: Point<Pixels>) {
        let content = self.scroll + anchor;
        let page = self.layout.current(content.y);
        let before = self.layout.page(page);
        let x = (content.x - before.left()) / before.size.width;
        let y = (content.y - before.top()) / before.size.height;
        self.zoom = zoom.clamp(50, 200);
        self.fit_width = fit_width;
        self.relayout();
        let after = self.layout.page(page);
        self.set_scroll(after.origin + point(after.size.width * x, after.size.height * y) - anchor);
    }

    fn schedule(&mut self) {
        if self.pages.is_empty() || self.error.is_some() || self.viewport.size.width <= px(1.) {
            return;
        }
        let visible = self
            .layout
            .visible(self.scroll.y, self.viewport.size.height);
        let nearby: Vec<_> = self.layout.nearby(visible.clone()).collect();
        self.glyphs.retain(|page, _| nearby.contains(page));
        self.used += 1;
        let mut missing = None;
        let view = Bounds::new(self.scroll, self.viewport.size);
        for page in nearby {
            let mut region = view;
            let sheet = self.layout.page(page);
            if page >= visible.end {
                region.origin.y = sheet.top();
            } else if page < visible.start {
                region.origin.y = sheet.bottom() - region.size.height;
            }
            for key in self.layout.tiles(page, region, self.density) {
                if let Some(cached) = self.cache.get_mut(&key) {
                    cached.used = self.used;
                } else if missing.is_none() {
                    missing = Some(Request::Tile(key));
                }
            }
            if missing.is_none() && self.mode != Mode::Thumbnail && !self.glyphs.contains_key(&page)
            {
                missing = Some(Request::Text(page));
            }
        }
        if !self.busy
            && let Some(request) = missing
        {
            self.busy = worker::send(self.id, request);
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.pages.is_empty() || self.searching {
            return;
        }
        let term = self.query.read(cx).value();
        self.matches = None;
        if !term.trim().is_empty() {
            self.searching = worker::send(self.id, Request::Search(term.trim().to_owned()));
        }
        cx.notify();
    }

    fn reveal_match(&mut self) {
        let Some(hit) = self
            .matches
            .as_ref()
            .and_then(|hits| hits.get(self.active_match))
        else {
            return;
        };
        let sheet = self.layout.page(hit.page);
        let y = hit
            .boxes
            .first()
            .map_or(sheet.top(), |rect| project(sheet, *rect).top());
        self.set_scroll(point(self.scroll.x, y - px(32.)));
    }

    fn hit(&self, position: Point<Pixels>, dragging: bool) -> Option<TextPoint> {
        let point = position - self.viewport.origin + self.scroll;
        let page = self.layout.current(point.y);
        let sheet = self.layout.page(page);
        let x = (point.x - sheet.left()) / sheet.size.width;
        let y = (point.y - sheet.top()) / sheet.size.height;
        let distance = |[x0, y0, x1, y1]: Rect| {
            let dx = f32::from(sheet.size.width) * (x0 - x).max(x - x1).max(0.);
            let dy = f32::from(sheet.size.height) * (y0 - y).max(y - y1).max(0.);
            dx * dx + dy * dy
        };
        self.glyphs
            .get(&page)?
            .iter()
            .enumerate()
            .filter_map(|(index, rect)| Some((index, distance((*rect)?))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, distance)| dragging || *distance <= 36.)
            .map(|(index, _)| (page, index))
    }

    fn copy(&mut self) {
        if let Some((a, b)) = self.selection {
            worker::send(self.id, Request::Copy(a.min(b), a.max(b)));
        }
    }

    fn scroll_thumb(&self) -> Option<(Pixels, Pixels)> {
        let height = self.viewport.size.height - px(12.);
        let limit = self.layout.limit(self.viewport.size).y;
        if limit <= px(0.) || height <= px(24.) {
            return None;
        }
        let thumb = (height * (self.viewport.size.height / (limit + self.viewport.size.height)))
            .max(px(20.));
        Some((px(6.) + (height - thumb) * (self.scroll.y / limit), thumb))
    }

    fn drag_scrollbar(&mut self, y: Pixels) {
        if let Some((_, thumb)) = self.scroll_thumb() {
            let progress = (y - self.viewport.top() - px(6.) - thumb / 2.)
                / (self.viewport.size.height - px(12.) - thumb);
            let limit = self.layout.limit(self.viewport.size).y;
            self.set_scroll(point(self.scroll.x, limit * progress));
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) -> bool {
        let mut rendered_pages = 0;
        let to_window = bounds.origin - self.scroll;
        let active = self
            .matches
            .as_ref()
            .and_then(|matches| matches.get(self.active_match));
        let selection = self.selection.map(|(a, b)| (a.min(b), a.max(b)));
        for page in self.layout.visible(self.scroll.y, bounds.size.height) {
            let sheet = self.layout.page(page);
            let sheet = Bounds::new(sheet.origin + to_window, sheet.size);
            window.paint_quad(fill(sheet, rgb(0xffffff)));
            let width = (f32::from(sheet.size.width) * self.density).ceil() as i32;
            let height = (f32::from(sheet.size.height) * self.density).ceil() as i32;
            let lower = self
                .cache
                .iter()
                .filter(|(key, _)| key.page == page && (key.width != width || key.height != height))
                .max_by_key(|(_, cached)| cached.used)
                .map(|(key, _)| (key.width, key.height));
            let mut painted = false;
            for version in lower.into_iter().chain([(width, height)]) {
                for (key, cached) in &self.cache {
                    if key.page != page || (key.width, key.height) != version {
                        continue;
                    }
                    let (w, h) = key.size();
                    let rect = project(
                        sheet,
                        [
                            key.x as f32 / key.width as f32,
                            key.y as f32 / key.height as f32,
                            (key.x + w) as f32 / key.width as f32,
                            (key.y + h) as f32 / key.height as f32,
                        ],
                    );
                    if rect.intersects(&bounds) {
                        painted |= window
                            .paint_image(
                                rect,
                                rect,
                                Default::default(),
                                cached.image.clone(),
                                0,
                                false,
                            )
                            .is_ok();
                    }
                }
            }
            rendered_pages += usize::from(painted);
            if let Some(found) = active.filter(|hit| hit.page == page) {
                for rect in &found.boxes {
                    window.paint_quad(fill(project(sheet, *rect), rgba(0xffb82b85)));
                }
            }
            if let Some((a, b)) = selection
                && page >= a.0
                && page <= b.0
                && let Some(boxes) = self.glyphs.get(&page)
            {
                let range = if page == a.0 { a.1 } else { 0 }..if page == b.0 {
                    b.1 + 1
                } else {
                    boxes.len()
                };
                for rect in boxes.get(range).into_iter().flatten().flatten() {
                    window.paint_quad(fill(project(sheet, *rect), rgba(0x277dfa65)));
                }
            }
        }
        if self.mode != Mode::Thumbnail
            && let Some((top, height)) = self.scroll_thumb()
        {
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.right() - px(6.), bounds.top() + top),
                    size(px(3.), height),
                ),
                self.palette.faint,
            ));
        }
        self.rendered_pages.set(rendered_pages);
        rendered_pages > 0
    }
}

impl Drop for NativePdf {
    fn drop(&mut self) {
        worker::send(self.id, Request::Close);
    }
}

impl Render for NativePdf {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.weak_entity();
        let old = self.viewport;
        let density = self.density;
        let stage = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                if bounds != old || scale != density {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |pdf, cx| {
                            pdf.viewport = bounds;
                            pdf.density = scale;
                            if bounds.size != old.size {
                                pdf.relayout();
                            }
                            pdf.schedule();
                            cx.notify();
                        });
                    });
                }
                entity
            },
            |bounds, entity, window, cx| {
                let Some(entity) = entity.upgrade() else {
                    return;
                };
                let pdf = entity.read(cx);
                let painted = pdf.paint(bounds, window);
                let first_page_ready = painted
                    && pdf.first_paint.is_some()
                    && pdf
                        .layout
                        .tiles(0, Bounds::new(pdf.scroll, bounds.size), pdf.density)
                        .iter()
                        .all(|tile| pdf.cache.contains_key(tile));
                if first_page_ready {
                    window.defer(cx, move |_, cx| {
                        entity.update(cx, |pdf, _| {
                            if let Some(start) = pdf.first_paint.take() {
                                eprintln!(
                                    "pdf-first-paint-ms {:.2}",
                                    start.elapsed().as_secs_f64() * 1000.
                                );
                            }
                        });
                    });
                }
            },
        )
        .size_full();
        let loading = self.pages.is_empty();
        let thumbnail = self.mode == Mode::Thumbnail;
        let viewport = div()
            .id("native-pdf-viewport")
            .w_full()
            .overflow_hidden()
            .bg(self.palette.soft)
            .when(self.mode == Mode::Card, |div| div.h(px(440.)))
            .when(self.mode != Mode::Card, |div| div.flex_1().min_h_0())
            .when(!loading && !thumbnail, |div| {
                div.track_focus(&self.focus)
                    .cursor(CursorStyle::IBeam)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|pdf, event: &MouseDownEvent, window, cx| {
                            pdf.focus.focus(window, cx);
                            if event.position.x >= pdf.viewport.right() - px(10.)
                                && pdf.scroll_thumb().is_some()
                            {
                                pdf.scrollbar_drag = true;
                                pdf.drag_scrollbar(event.position.y);
                                pdf.schedule();
                            } else {
                                pdf.selection =
                                    pdf.hit(event.position, false).map(|hit| (hit, hit));
                                pdf.selecting = pdf.selection.is_some();
                                pdf.copied = false;
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|pdf, event: &MouseMoveEvent, _, cx| {
                        if pdf.scrollbar_drag {
                            pdf.drag_scrollbar(event.position.y);
                            pdf.schedule();
                            cx.notify();
                        } else if pdf.selecting
                            && let Some(end) = pdf.hit(event.position, true)
                            && let Some((start, _)) = pdf.selection
                        {
                            pdf.selection = Some((start, end));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|pdf, _, _, cx| {
                            pdf.selecting = false;
                            pdf.scrollbar_drag = false;
                            if pdf.selection.is_some_and(|(a, b)| a == b) {
                                pdf.selection = None;
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|pdf, _, _, _| {
                            pdf.selecting = false;
                            pdf.scrollbar_drag = false;
                        }),
                    )
                    .on_scroll(cx.listener(|pdf, event: &ScrollEvent, _, cx| {
                        let mut delta = event.delta.pixel_delta(px(24.));
                        if event.modifiers.shift && delta.x == px(0.) {
                            delta = point(delta.y, px(0.));
                        }
                        if event.modifiers.secondary(cx) && delta.y != px(0.) {
                            let zoom = if delta.y > px(0.) {
                                pdf.zoom + 25
                            } else {
                                pdf.zoom - 25
                            };
                            pdf.zoom(zoom, pdf.fit_width, event.position - pdf.viewport.origin);
                        } else if !pdf.set_scroll(pdf.scroll - delta) {
                            return;
                        }
                        pdf.schedule();
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|pdf, event: &KeyDownEvent, _, cx| {
                        let height = pdf.viewport.size.height;
                        let limit = pdf.layout.limit(pdf.viewport.size);
                        match event.keystroke.key.as_str() {
                            "c" if event.keystroke.modifiers.secondary(cx)
                                && pdf.selection.is_some() =>
                            {
                                pdf.copy()
                            }
                            "home" => {
                                pdf.set_scroll(point(pdf.scroll.x, px(0.)));
                            }
                            "end" => {
                                pdf.set_scroll(point(pdf.scroll.x, limit.y));
                            }
                            "pageup" => {
                                pdf.set_scroll(pdf.scroll - point(px(0.), height));
                            }
                            "pagedown" => {
                                pdf.set_scroll(pdf.scroll + point(px(0.), height));
                            }
                            _ => return,
                        }
                        pdf.schedule();
                        cx.stop_propagation();
                        cx.notify();
                    }))
            })
            .child(stage)
            .children((loading || self.error.is_some()).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(self.palette.muted)
                    .text_sm()
                    .child(tr(self.error.unwrap_or("Loading the PDF…")))
            }));
        div()
            .w_full()
            .when(self.mode != Mode::Card, |div| div.h_full())
            .flex()
            .flex_col()
            .bg(self.palette.surface)
            .child(viewport)
            .children((!thumbnail).then(|| self.toolbar(window, cx)))
    }
}

impl NativePdf {
    fn toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let button = |id: &'static str| Button::new(id).small().ghost().cursor_pointer();
        let icon = |id, icon: IconName, title| {
            button(id)
                .icon(media_icon(icon))
                .accessibility_label(tr(title))
        };
        let muted = |text: String| div().text_color(self.palette.muted).text_xs().child(text);
        let disabled = self.pages.is_empty() || self.error.is_some();
        let current = self.current();
        let page_step = |id, image, label, step: isize, at_end| {
            icon(id, image, label)
                .disabled(disabled || at_end)
                .on_click(cx.listener(move |pdf, _, _, cx| {
                    let next = (pdf.current() as isize + step) as usize;
                    pdf.goto(next);
                    pdf.schedule();
                    cx.notify();
                }))
        };
        let zoom_step = |id, image, label, step: i16| {
            icon(id, image, label)
                .disabled(disabled || !(50..=200).contains(&(self.zoom as i16 + step)))
                .on_click(cx.listener(move |pdf, _, _, cx| {
                    pdf.zoom(
                        (pdf.zoom as i16 + step) as u16,
                        pdf.fit_width,
                        point(pdf.viewport.size.width / 2., px(12.)),
                    );
                    pdf.schedule();
                    cx.notify();
                }))
        };
        let fit = |id, glyph, title, width| {
            icon(id, glyph, title)
                .disabled(disabled)
                .selected(self.fit_width == width && self.zoom == 100)
                .on_click(cx.listener(move |pdf, _, _, cx| {
                    pdf.zoom(100, width, point(pdf.viewport.size.width / 2., px(12.)));
                    pdf.schedule();
                    cx.notify();
                }))
        };
        let match_step = |id, image, label, step: isize| {
            icon(id, image, label).on_click(cx.listener(move |pdf, _, _, cx| {
                if let Some(matches) = &pdf.matches
                    && !matches.is_empty()
                {
                    pdf.active_match = (pdf.active_match as isize + step)
                        .rem_euclid(matches.len() as isize)
                        as usize;
                    pdf.reveal_match();
                    pdf.schedule();
                    cx.notify();
                }
            }))
        };
        let status = if self.searching {
            Some(tr("Searching…").to_owned())
        } else {
            self.matches.as_ref().map(|hits| match hits.len() {
                0 => tr("No matches").to_owned(),
                count => format!(
                    "{} / {count}{}",
                    self.active_match + 1,
                    if count == MATCH_LIMIT { "+" } else { "" }
                ),
            })
        };
        let counter = if disabled {
            String::new()
        } else {
            trf(
                "Page {n} of {total}",
                &[("n", &(current + 1)), ("total", &self.pages.len())],
            )
        };
        let has_matches = self.matches.as_ref().is_some_and(|hits| !hits.is_empty());
        let copy_label = if self.copied { "Copied" } else { "Copy" };
        // (id, label, button) for every control, built before `tip` needs `cx` mutably.
        let prev = ("pdf-prev", "Previous page", page_step("pdf-prev", IconName::ChevronLeft, "Previous page", -1, current == 0));
        let next = (
            "pdf-next",
            "Next page",
            page_step("pdf-next", IconName::ChevronRight, "Next page", 1, current + 1 >= self.pages.len()),
        );
        let search = (
            "pdf-search",
            "Search in PDF",
            icon("pdf-search", IconName::Search, "Search in PDF")
                .disabled(disabled || self.searching)
                .on_click(cx.listener(|pdf, _, _, cx| pdf.search(cx))),
        );
        let matches = has_matches.then(|| {
            [
                ("pdf-match-prev", "Previous match", match_step("pdf-match-prev", IconName::ChevronUp, "Previous match", -1)),
                ("pdf-match-next", "Next match", match_step("pdf-match-next", IconName::ChevronDown, "Next match", 1)),
            ]
        });
        let zoom_out = ("pdf-out", "Zoom out", zoom_step("pdf-out", IconName::Minus, "Zoom out", -25));
        let zoom_in = ("pdf-in", "Zoom in", zoom_step("pdf-in", IconName::Plus, "Zoom in", 25));
        let fit_width = ("pdf-fit-width", "Fit width", fit("pdf-fit-width", IconName::ArrowLeftRight, "Fit width", true));
        let fit_page = ("pdf-fit-page", "Fit page", fit("pdf-fit-page", IconName::Scan, "Fit page", false));
        let copy = self.selection.map(|_| {
            let glyph = if self.copied { IconName::CopyCheck } else { IconName::Copy };
            ("pdf-copy", copy_label, icon("pdf-copy", glyph, copy_label).on_click(cx.listener(|pdf, _, _, cx| {
                pdf.copy();
                cx.notify();
            })))
        });
        let mut tipped = |(id, label, button): (&'static str, &'static str, Button)| {
            tip(SharedString::from(format!("{id}-tip")), tr(label), p, button, window, cx)
        };
        let prev = tipped(prev);
        let next = tipped(next);
        let search = tipped(search);
        let matches = matches.map(|pair| pair.map(&mut tipped));
        let zoom_out = tipped(zoom_out);
        let zoom_in = tipped(zoom_in);
        let fit_width = tipped(fit_width);
        let fit_page = tipped(fit_page);
        let copy = copy.map(&mut tipped);
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .p(px(8.))
            .child(prev)
            .child(muted(counter).font_family(CODE_FONT))
            .child(next)
            .child(
                div()
                    .w(px(150.))
                    .max_w_full()
                    .child(Input::new(&self.query).disabled(disabled)),
            )
            .child(search)
            .children(status.map(muted))
            .children(matches.map(|pair| div().flex().children(pair)))
            .child(div().flex_1())
            .child(zoom_out)
            .child(muted(format!("{}%", self.zoom)).font_family(CODE_FONT))
            .child(zoom_in)
            .child(fit_width)
            .child(fit_page)
            .children(copy)
    }
}

pub(crate) fn open_dev(arg: &str, window: &mut Window, cx: &mut App) {
    let path = Path::new(arg);
    if !path.is_absolute() {
        return;
    }
    let palette = Palette::new(Appearance::from_env());
    let inline = std::env::var("TARCSWEB_GPUI_MEDIA_STATE").as_deref() == Ok("inline");
    let mode = if inline { Mode::Card } else { Mode::Full };
    let input = ConversationImage::Local(path.to_path_buf());
    let pdf = cx.new(|cx| NativePdf::new(input, mode, palette, window, cx));
    let title = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let url = format!("file://{arg}");
    let overlay = FocusOverlay::new(title, palette, FocusMode::Fill, move |_, _, _| {
        div()
            .size_full()
            .flex()
            .justify_center()
            .when(inline, |div| div.items_center())
            .child(
                div()
                    .when(inline, |div| div.w(px(660.)).max_w_full())
                    .when(!inline, |div| div.size_full())
                    .child(pdf.clone()),
            )
    })
    .actions(move |window, cx| {
        let url = url.clone();
        let button = Button::new("pdf-open-outside")
            .small()
            .ghost()
            .icon(IconName::ExternalLink)
            .accessibility_label(tr("Open outside"))
            .on_click(move |_, _, cx| cx.open_url(&url));
        tip("pdf-open-outside-tip", tr("Open outside"), palette, button, window, cx)
    });
    open_focus(overlay, window, cx);
}
