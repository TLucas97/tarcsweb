//! Draw on a composer image (pencil, arrow, rectangle, text); Save replaces the attachment in place.
use super::{File, Source, decode_base64};
use crate::i18n::{tr, trf};
use crate::shell::Desktop;
use gpui::{
    App, AppContext as _, Bounds, Context, DevicePixels, DispatchPhase, Entity, FocusHandle,
    Focusable, Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder,
    Pixels, Render, RenderImage, ScrollEvent, StatefulInteractiveElement as _, Styled as _,
    SvgRenderer, SvgSize, Task, WeakEntity, Window, canvas, div, img, point,
    px, rgb,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};
use std::{cell::Cell, fmt::Write as _, rc::Rc, sync::Arc, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Pencil,
    Arrow,
    Curve,
    Rect,
    Text,
}

impl Tool {
    /// Tools whose points are a polyline rather than two corners.
    fn freehand(self) -> bool {
        matches!(self, Tool::Pencil | Tool::Curve)
    }
}

const TOOLS: [(Tool, &str, &str, &str); 5] = [
    (Tool::Pencil, "Pencil", "p", "M10.6 2.6l2.8 2.8-7.9 7.9H2.7v-2.8zM9 4.2l2.8 2.8"),
    (Tool::Arrow, "Arrow", "a", "M3.5 12.5l8.5-8.5M6.5 3.5H12v5.5"),
    (Tool::Curve, "Freehand arrow", "f", "M2.5 13C4 9 7 12.5 8.5 9S11 5 12.5 3.5M8.5 3.5h4v4"),
    (Tool::Rect, "Rectangle", "r", "M3 4h10v8H3z"),
    (Tool::Text, "Text", "t", "M3.5 4V3h9v1M8 3v10M6.2 13h3.6"),
];
const COLORS: [(&str, u32); 4] = [
    ("Red", 0xe5484d),
    ("Yellow", 0xf5c400),
    ("Blue", 0x2f80ed),
    ("Green", 0x30a46c),
];
// Screen px presets, limits and the [ ] step, as on the web.
const SIZES: [(f32, &str, f32); 4] = [(2., "Thin", 1.2), (4., "Medium", 2.4), (8., "Thick", 4.5), (16., "Extra thick", 7.5)];
const SIZE_MIN: f32 = 2.;
const SIZE_MAX: f32 = 32.;
const SIZE_STEP: f32 = 1.25;
const MAX_SIDE: f32 = 2000.;
const MAX_ZOOM: f32 = 2.;
const LINE_H: f32 = 1.25;
const TEXT_K: f32 = 4.;
const TEXT_MIN: f32 = 12.;
const HALO: f32 = 0.11;
const TEXT_FONT: &str = "Noto Sans";
const OPEN_MS: f32 = 240.;
const CLOSE_MS: f32 = 180.;
const EASE: [f32; 4] = [0.23, 1., 0.32, 1.];

#[derive(Clone)]
struct Mark {
    tool: Tool,
    color: u32,
    w: f32,
    pts: Vec<f32>,
    text: String,
    fs: f32,
}

pub(crate) struct Annotator {
    desktop: WeakEntity<Desktop>,
    target: AnnotationTarget,
    name: String,
    image: Arc<RenderImage>,
    natural: (f32, f32),
    focus: FocusHandle,
    tool: Tool,
    color: u32,
    size: Option<f32>,
    marks: Vec<Mark>,
    past: Vec<Vec<Mark>>,
    live: Option<Mark>,
    draft: Option<(f32, f32, Entity<InputState>)>,
    confirm: bool,
    saving: bool,
    opened: Instant,
    closing: Option<Instant>,
    error: Option<String>,
    version: u64,
    layer: Option<(u64, Arc<RenderImage>)>,
    layer_task: Option<Task<()>>,
    scale: f32,
    stage: Rc<Cell<Option<Bounds<Pixels>>>>,
    frame: Rc<Cell<Option<Bounds<Pixels>>>>,
    hover: Option<(f32, f32)>,
    placing: bool,
    svg: SvgRenderer,
}

type CaptureSave = Box<dyn Fn(File, &mut Window, &mut App) -> bool>;

enum AnnotationTarget {
    Composer { session: String, key: u64 },
    Board { session: String },
    Capture(CaptureSave),
}

impl Desktop {
    pub(in crate::composer) fn open_annotator(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        let Some(file) = self.composer_ui.draft.tray.files.iter().find(|f| f.key == key) else {
            return;
        };
        let (data, name, mime) = (file.upload.data.clone(), file.upload.name.clone(), file.upload.mime.clone());
        self.show_annotator(Some((data, &mime)), name, AnnotationTarget::Composer { session, key }, window, cx);
    }

    pub(in crate::composer) fn open_drawing_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        self.show_annotator(None, "Drawing board".into(), AnnotationTarget::Board { session }, window, cx);
    }

    pub(crate) fn open_capture_annotator(
        &self,
        upload: &crate::protocol::Upload,
        save: impl Fn(crate::protocol::Upload, Arc<RenderImage>, &mut Window, &mut App) -> bool + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_annotator(
            Some((upload.data.clone(), &upload.mime)), upload.name.clone(),
            AnnotationTarget::Capture(Box::new(move |file, window, cx| {
                file.preview.is_some_and(|preview| save(file.upload, preview, window, cx))
            })), window, cx,
        );
    }

    fn show_annotator(
        &self, source: Option<(String, &str)>, name: String, target: AnnotationTarget,
        window: &mut Window, cx: &mut Context<Self>,
    ) {
        let source = match source {
            Some((data, mime)) => {
                let format = match mime {
                    "image/png" => ImageFormat::Png,
                    "image/jpeg" => ImageFormat::Jpeg,
                    "image/webp" => ImageFormat::Webp,
                    "image/gif" => ImageFormat::Gif,
                    _ => return,
                };
                Some((data, format))
            }
            None => None,
        };
        let svg = cx.svg_renderer();
        let decode = cx.background_executor().spawn({
            let svg = svg.clone();
            async move {
                let image = if let Some((data, format)) = source {
                    Image::from_bytes(format, decode_base64(&data)?)
                } else {
                    let paper = image::RgbaImage::from_pixel(1200, 800, image::Rgba([255; 4]));
                    let mut png = std::io::Cursor::new(Vec::new());
                    paper.write_to(&mut png, image::ImageFormat::Png).ok()?;
                    Image::from_bytes(ImageFormat::Png, png.into_inner())
                };
                image.to_image_data(svg).ok()
            }
        });
        let desktop = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            let Some(image) = decode.await else {
                return;
            };
            let _ = cx.update(|window, cx| {
                let size = image.size(0);
                let view = cx.new(|cx| Annotator {
                    desktop,
                    target,
                    name,
                    natural: (size.width.0.max(1) as f32, size.height.0.max(1) as f32),
                    image,
                    focus: cx.focus_handle(),
                    tool: Tool::Pencil,
                    color: COLORS[0].1,
                    size: None,
                    marks: Vec::new(),
                    past: Vec::new(),
                    live: None,
                    draft: None,
                    confirm: false,
                    saving: false,
                    opened: Instant::now(),
                    closing: None,
                    error: None,
                    version: 0,
                    layer: None,
                    layer_task: None,
                    scale: 1.,
                    stage: Rc::default(),
                    frame: Rc::default(),
                    hover: None,
                    placing: false,
                    svg,
                });
                let focus = view.read(cx).focus.clone();
                window.open_dialog(cx, move |dialog, window, _| {
                    dialog
                        .width(window.viewport_size().width - px(48.))
                        .margin_top(px(24.))
                        .close_button(false)
                        .keyboard(false)
                        .overlay_closable(false)
                        .child(view.clone())
                });
                focus.focus(window, cx);
            });
        })
        .detach();
    }
}

impl Focusable for Annotator {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Annotator {
    /// Thickness for new marks in image px: the size-based default, kept inside 2–32 px on screen.
    fn thick(&self) -> f32 {
        let k = self.scale;
        let (w, h) = self.natural;
        let default = (w.max(h) / 250.).round().max(3.).max(3. / k);
        self.size.unwrap_or(default).clamp(SIZE_MIN / k, SIZE_MAX / k)
    }

    fn font(&self) -> f32 {
        (self.thick() * TEXT_K).max(TEXT_MIN / self.scale)
    }

    fn commit(&mut self, marks: Vec<Mark>, cx: &mut Context<Self>) {
        self.past.push(std::mem::replace(&mut self.marks, marks));
        self.error = None;
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.version += 1;
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if !self.saving && let Some(previous) = self.past.pop() {
            self.marks = previous;
            self.changed(cx);
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.marks.is_empty() && !self.saving {
            self.commit(Vec::new(), cx);
        }
    }

    fn resize(&mut self, factor: f32, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let k = self.scale;
        self.size = Some((self.thick() * factor).clamp(SIZE_MIN / k, SIZE_MAX / k));
        cx.notify();
    }

    fn to_image(&self, position: gpui::Point<Pixels>) -> Option<(f32, f32)> {
        let frame = self.frame.get()?;
        let k = self.scale;
        Some((f32::from(position.x - frame.origin.x) / k, f32::from(position.y - frame.origin.y) / k))
    }

    fn pointer_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.live.is_some() || self.confirm || self.saving || self.closing.is_some() {
            return;
        }
        // A click while typing only ends the box.
        if self.draft.is_some() {
            self.end_draft(true, window, cx);
            return;
        }
        let Some((x, y)) = self.to_image(event.position) else {
            return;
        };
        // The text box opens on release, so the press does not take its focus away.
        if self.tool == Tool::Text {
            self.placing = true;
            return;
        }
        let pts = if self.tool.freehand() { vec![x, y] } else { vec![x, y, x, y] };
        self.live = Some(Mark { tool: self.tool, color: self.color, w: self.thick(), pts, text: String::new(), fs: 0. });
        cx.notify();
    }

    fn pointer_move(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let (Some((x, y)), (nw, nh), k) = (self.to_image(position), self.natural, self.scale) else {
            return;
        };
        self.hover = Some((x, y));
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let pts = &mut live.pts;
        if live.tool.freehand() {
            let (lx, ly) = (pts[pts.len() - 2], pts[pts.len() - 1]);
            // Samples closer than half a screen pixel add nothing visible.
            if (x - lx).hypot(y - ly) >= 0.5 / k {
                pts.extend([x, y]);
            }
        } else {
            pts[2] = x.clamp(0., nw);
            pts[3] = y.clamp(0., nh);
        }
        cx.notify();
    }

    fn pointer_up(&mut self, position: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.placing) {
            if let Some((x, y)) = self.to_image(position) {
                self.open_draft(x, y, window, cx);
            }
            return;
        }
        let Some(mark) = self.live.take() else {
            return;
        };
        let p = &mark.pts;
        // A click with either arrow or the rectangle draws nothing.
        let keep = match mark.tool {
            Tool::Pencil => true,
            Tool::Curve => path_len(p) * self.scale >= 4.,
            _ => (p[2] - p[0]).hypot(p[3] - p[1]) * self.scale >= 4.,
        };
        if keep {
            let mut next = self.marks.clone();
            next.push(mark);
            self.commit(next, cx);
        } else {
            cx.notify();
        }
    }

    fn open_draft(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (nw, _) = self.natural;
        let font = self.font();
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&input, window, |view, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => view.end_draft(true, window, cx),
            InputEvent::Blur => view.end_draft(true, window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        // The click lands on the middle of the first line.
        self.draft = Some((x.clamp(0., nw - 1.), (y - font * LINE_H / 2.).max(0.), input));
        cx.notify();
    }

    fn end_draft(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((x, y, input)) = self.draft.take() else {
            return;
        };
        let text = input.read(cx).value().trim_end().to_owned();
        self.focus.focus(window, cx);
        if keep && !text.trim().is_empty() {
            let (fs, w) = (self.font(), self.thick());
            let (nw, nh) = self.natural;
            // The text slides left and up so it stays inside the picture.
            let at = ((nw - text.chars().count() as f32 * fs * 0.6).min(x).max(0.), (nh - fs * LINE_H).min(y).max(0.));
            let mut next = self.marks.clone();
            next.push(Mark { tool: Tool::Text, color: self.color, w, pts: vec![at.0, at.1], text, fs });
            self.commit(next, cx);
        } else {
            cx.notify();
        }
    }

    fn ask_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.closing.is_some() {
            return;
        }
        if self.marks.is_empty() {
            self.close(window, cx);
        } else {
            self.confirm = true;
            cx.notify();
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing.is_some() {
            return;
        }
        let animate = window.is_visible() && !cx.reduce_motion()
            && self.desktop.upgrade().is_some_and(|desktop| !desktop.read(cx).lite_mode());
        if animate {
            self.closing = Some(Instant::now());
            cx.notify();
            cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(Duration::from_millis(CLOSE_MS as u64)).await;
                let _ = view.update_in(cx, |view, window, cx| view.finish_close(window, cx));
            }).detach();
        } else {
            self.finish_close(window, cx);
        }
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.drop_image(self.image.clone(), Some(window));
        if let Some((_, layer)) = self.layer.take() {
            cx.drop_image(layer, Some(window));
        }
        window.close_dialog(cx);
        if matches!(self.target, AnnotationTarget::Composer { .. }) {
            let _ = self.desktop.update(cx, |app, cx| app.focus_composer(window, cx));
        } else if matches!(self.target, AnnotationTarget::Board { .. }) {
            let _ = self.desktop.update(cx, |app, cx| app.composer_triggers.add.focus(window, cx));
        }
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.is_some() {
            self.end_draft(false, window, cx);
        } else if self.live.take().is_some() {
            cx.notify();
        } else if self.confirm {
            self.confirm = false;
            cx.notify();
        } else {
            self.ask_close(window, cx);
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if self.draft.is_some() || self.confirm || self.saving || keys.modifiers.alt {
            return;
        }
        let modifier = keys.modifiers.control || keys.modifiers.platform;
        if modifier && keys.key == "z" && !keys.modifiers.shift {
            self.undo(cx);
            cx.stop_propagation();
            return;
        }
        if modifier {
            return;
        }
        match keys.key.as_str() {
            "[" => self.resize(1. / SIZE_STEP, cx),
            "]" => self.resize(SIZE_STEP, cx),
            key => {
                let digit = key.parse::<usize>().ok().filter(|n| (1..=TOOLS.len()).contains(n));
                if let Some((tool, ..)) = TOOLS
                    .iter()
                    .enumerate()
                    .find(|(i, (_, _, letter, _))| *letter == key || digit == Some(i + 1))
                    .map(|(_, tool)| *tool)
                {
                    self.tool = tool;
                    cx.notify();
                } else {
                    return;
                }
            }
        }
        cx.stop_propagation();
    }

    // A fresh capture can be attached as it is; editing an existing attachment needs a change.
    fn needs_mark(&self) -> bool {
        !matches!(self.target, AnnotationTarget::Capture(_))
    }

    fn export(&mut self, copy: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.end_draft(true, window, cx);
        if self.saving || self.closing.is_some() || self.marks.is_empty() && self.needs_mark() {
            return;
        }
        self.error = None;
        cx.notify();
        let (nw, nh) = self.natural;
        let k = (MAX_SIDE / nw.max(nh)).min(1.);
        let (ow, oh) = (((nw * k).round() as u32).max(1), ((nh * k).round() as u32).max(1));
        let marks_svg = svg_document(&self.marks, self.natural, (ow, oh));
        let (image, svg) = (self.image.clone(), self.svg.clone());
        if copy {
            crate::conversation::images::copy_png(
                move || flatten(&image, &marks_svg, (ow, oh), &svg),
                self.desktop.clone(), window, cx,
            );
            return;
        }
        self.saving = true;
        let name = format!("{}.png", self.name.rsplit_once('.').map_or(self.name.as_str(), |(stem, _)| stem));
        let render = cx.background_executor().spawn(async move {
            let png = flatten(&image, &marks_svg, (ow, oh), &svg)?;
            Source::NamedImage(Arc::new(Image::from_bytes(ImageFormat::Png, png)), name).read(&svg).ok()
        });
        cx.spawn_in(window, async move |view, cx| {
            let file = render.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.saving = false;
                let replaced = file.is_some_and(|file| match &view.target {
                    AnnotationTarget::Composer { session, key } => view.desktop
                        .update(cx, |app, cx| app.replace_attachment(session, *key, file, window, cx))
                        .unwrap_or(false),
                    AnnotationTarget::Board { session } => view.desktop
                        .update(cx, |app, cx| app.add_drawing_attachment(session, file, window, cx))
                        .unwrap_or(false),
                    AnnotationTarget::Capture(save) => save(file, window, cx),
                });
                if replaced {
                    view.close(window, cx);
                } else {
                    view.error = Some("Couldn't save the image".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Rasterizes the committed marks for the screen; the frame shows them once the version matches.
    fn refresh_layer(&mut self, frame: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        let version = self.version;
        if self.marks.is_empty() || self.layer.as_ref().is_some_and(|(v, _)| *v == version) || self.layer_task.is_some() {
            return;
        }
        let scale = window.scale_factor();
        let out = (((frame.0 * scale).round() as u32).max(1), ((frame.1 * scale).round() as u32).max(1));
        let document = svg_document(&self.marks, self.natural, out);
        let svg = self.svg.clone();
        let render = cx.background_executor().spawn(async move {
            let parsed = svg.parse_svg(document.as_bytes()).ok()?;
            let size = gpui::size(DevicePixels(out.0 as i32), DevicePixels(out.1 as i32));
            svg.render_parsed(&parsed, SvgSize::ExactSize(size)).ok()
        });
        self.layer_task = Some(cx.spawn_in(window, async move |view, cx| {
            let layer = render.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.layer_task = None;
                if let Some(layer) = layer
                    && let Some((_, old)) = view.layer.replace((version, layer))
                {
                    cx.drop_image(old, Some(window));
                }
                cx.notify();
            });
        }));
    }
}

impl Desktop {
    fn add_drawing_attachment(
        &mut self, session: &str, file: File, window: &mut Window, cx: &mut Context<Self>,
    ) -> bool {
        let tray = &mut self.composer_ui.draft_mut(session).tray;
        if tray.files.len() >= super::MAX_FILES {
            return false;
        }
        tray.files.push(file);
        if self.is_selected(session) {
            self.save_composer_draft(window, cx);
        } else {
            let snapshot = self.composer_ui.draft_mut(session).clone();
            self.composer_ui.persistence.enqueue(session.to_owned(), snapshot, cx);
        }
        cx.notify();
        true
    }

    fn replace_attachment(
        &mut self,
        session: &str,
        key: u64,
        mut file: File,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let tray = &mut self.composer_ui.draft_mut(session).tray;
        let Some(slot) = tray.files.iter_mut().find(|f| f.key == key) else {
            return false;
        };
        // Same key, so the chip number and the text links to it stay.
        file.key = key;
        *slot = file;
        if self.is_selected(session) {
            self.save_composer_draft(window, cx);
        } else {
            let snapshot = self.composer_ui.draft_mut(session).clone();
            self.composer_ui.persistence.enqueue(session.to_owned(), snapshot, cx);
        }
        cx.notify();
        true
    }
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

fn halo(color: u32) -> &'static str {
    let (r, g, b) = ((color >> 16) as f32, ((color >> 8) & 255) as f32, (color & 255) as f32);
    if 0.2126 * r + 0.7152 * g + 0.0722 * b > 153. { "rgba(0,0,0,0.6)" } else { "rgba(255,255,255,0.92)" }
}

fn svg_document(marks: &[Mark], natural: (f32, f32), out: (u32, u32)) -> String {
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}" fill="none" stroke-linecap="round" stroke-linejoin="round">"#,
        out.0, out.1, natural.0, natural.1
    );
    for mark in marks {
        let (c, w, p) = (hex(mark.color), mark.w, &mark.pts);
        let _ = match mark.tool {
            Tool::Pencil if p.len() == 2 => {
                write!(svg, r#"<circle cx="{}" cy="{}" r="{}" fill="{c}"/>"#, p[0], p[1], w / 2.)
            }
            Tool::Pencil => write!(svg, r#"<path d="{}" stroke="{c}" stroke-width="{w}"/>"#, smooth_path(p)),
            // A press without a drag has no direction yet.
            Tool::Curve if p.len() < 4 => Ok(()),
            Tool::Curve => {
                let (shaft, head) = curve_arrow(p, w);
                write!(
                    svg,
                    r#"<path d="{}" stroke="{c}" stroke-width="{w}"/><path d="M{} {} L{} {} L{} {} Z" fill="{c}" stroke="{c}" stroke-width="{w}"/>"#,
                    smooth_path(&shaft), head[0], head[1], head[2], head[3], head[4], head[5]
                )
            }
            Tool::Rect => write!(
                svg,
                r#"<rect x="{}" y="{}" width="{}" height="{}" stroke="{c}" stroke-width="{w}"/>"#,
                p[0].min(p[2]),
                p[1].min(p[3]),
                (p[2] - p[0]).abs(),
                (p[3] - p[1]).abs()
            ),
            Tool::Arrow => {
                let [shaft, head] = arrow(p, w);
                write!(
                    svg,
                    r#"<path d="M{} {} L{} {}" stroke="{c}" stroke-width="{w}"/><path d="M{} {} L{} {} L{} {} Z" fill="{c}" stroke="{c}" stroke-width="{w}"/>"#,
                    shaft[0], shaft[1], shaft[2], shaft[3], head[0], head[1], head[2], head[3], head[4], head[5]
                )
            }
            Tool::Text => {
                let (fs, lh) = (mark.fs, mark.fs * LINE_H);
                let _ = write!(
                    svg,
                    r#"<text font-family="{TEXT_FONT}, sans-serif" font-weight="600" font-size="{fs}" fill="{c}" stroke="{}" stroke-width="{}" paint-order="stroke">"#,
                    halo(mark.color),
                    fs * HALO
                );
                for (i, line) in mark.text.lines().enumerate() {
                    let _ = write!(svg, r#"<tspan x="{}" y="{}">{}</tspan>"#, p[0], p[1] + fs + i as f32 * lh, escape(line));
                }
                write!(svg, "</text>")
            }
        };
    }
    svg.push_str("</svg>");
    svg
}

/// The shaft stops inside the head, so its round cap never shows past the tip.
fn arrow(p: &[f32], w: f32) -> [[f32; 6]; 2] {
    let (x1, y1, x2, y2) = (p[0], p[1], p[2], p[3]);
    let a = (y2 - y1).atan2(x2 - x1);
    let head = (w * 4.5).min((x2 - x1).hypot(y2 - y1) * 0.6);
    [
        [x1, y1, x2 - a.cos() * head * 0.6, y2 - a.sin() * head * 0.6, 0., 0.],
        [
            x2,
            y2,
            x2 - head * (a - 0.45).cos(),
            y2 - head * (a - 0.45).sin(),
            x2 - head * (a + 0.45).cos(),
            y2 - head * (a + 0.45).sin(),
        ],
    ]
}

/// Quadratic curves through the midpoints keep corners round between samples.
fn smooth_path(p: &[f32]) -> String {
    let mut d = format!("M{} {}", p[0], p[1]);
    let mut i = 2;
    while i + 3 < p.len() {
        let _ = write!(d, " Q{} {} {} {}", p[i], p[i + 1], (p[i] + p[i + 2]) / 2., (p[i + 1] + p[i + 3]) / 2.);
        i += 2;
    }
    let _ = write!(d, " L{} {}", p[p.len() - 2], p[p.len() - 1]);
    d
}

fn path_len(p: &[f32]) -> f32 {
    p.windows(4).step_by(2).map(|s| (s[2] - s[0]).hypot(s[3] - s[1])).sum()
}

/// A freehand arrow's shaft and head. The head aims from the last sample at least `reach` back from the tip,
/// so a jittery final point cannot twist it; the shaft drops the samples under the head and ends inside it.
fn curve_arrow(p: &[f32], w: f32) -> (Vec<f32>, [f32; 6]) {
    let n = p.len();
    let (tx, ty) = (p[n - 2], p[n - 1]);
    let head = (w * 4.5).min(path_len(p) * 0.6);
    let far = |i: usize, d: f32| (p[i] - tx).hypot(p[i + 1] - ty) >= d;
    let mut i = n - 4;
    while i > 0 && !far(i, head.max(w * 2.)) {
        i -= 2;
    }
    let a = (ty - p[i + 1]).atan2(tx - p[i]);
    let cut = head * 0.6;
    let mut j = n - 2;
    while j > 0 && !far(j, cut) {
        j -= 2;
    }
    let mut shaft = p[..j + 2].to_vec();
    shaft.extend([tx - a.cos() * cut, ty - a.sin() * cut]);
    let tip = [
        tx,
        ty,
        tx - head * (a - 0.45).cos(),
        ty - head * (a - 0.45).sin(),
        tx - head * (a + 0.45).cos(),
        ty - head * (a + 0.45).sin(),
    ];
    (shaft, tip)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The picture scaled to the output size with the marks drawn over it, as PNG bytes.
fn flatten(image: &RenderImage, marks: &str, (ow, oh): (u32, u32), svg: &SvgRenderer) -> Option<Vec<u8>> {
    use image::{ImageEncoder as _, codecs::png::PngEncoder, imageops::FilterType};
    let size = image.size(0);
    let (w, h) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
    let mut rgba = image.as_bytes(0)?.to_vec();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let base = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut out = if (w, h) == (ow, oh) { base } else { image::imageops::resize(&base, ow, oh, FilterType::Triangle) };
    let parsed = svg.parse_svg(marks.as_bytes()).ok()?;
    let layer = svg
        .render_parsed(&parsed, SvgSize::ExactSize(gpui::size(DevicePixels(ow as i32), DevicePixels(oh as i32))))
        .ok()?;
    let ink = layer.as_bytes(0)?;
    for (pixel, mark) in out.pixels_mut().zip(ink.chunks_exact(4)) {
        let a = f32::from(mark[3]) / 255.;
        if a == 0. {
            continue;
        }
        let under = f32::from(pixel[3]) / 255.;
        let alpha = a + under * (1. - a);
        for (channel, value) in [(0, mark[2]), (1, mark[1]), (2, mark[0])] {
            let blended = (f32::from(value) * a + f32::from(pixel[channel]) * under * (1. - a)) / alpha;
            pixel[channel] = blended.round() as u8;
        }
        pixel[3] = (alpha * 255.).round() as u8;
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(out.as_raw(), ow, oh, image::ExtendedColorType::Rgba8).ok()?;
    Some(png)
}

fn line_icon(path: &str) -> gpui_component::Icon {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    gpui_component::Icon::empty().data(svg.as_bytes())
}

/// Paints a mark with GPUI paths: the stroke in progress, and committed marks until their layer is ready.
fn paint_mark(mark: &Mark, origin: gpui::Point<Pixels>, k: f32, window: &mut Window) {
    let color: Hsla = rgb(mark.color).into();
    let at = |x: f32, y: f32| point(origin.x + px(x * k), origin.y + px(y * k));
    let w = (mark.w * k).max(1.);
    let p = &mark.pts;
    let dot = |x: f32, y: f32, window: &mut Window| {
        let mut path = PathBuilder::fill();
        let r = px(w / 2.);
        path.move_to(at(x, y) - point(r, px(0.)));
        path.arc_to(point(r, r), px(0.), false, true, at(x, y) + point(r, px(0.)));
        path.arc_to(point(r, r), px(0.), false, true, at(x, y) - point(r, px(0.)));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    match mark.tool {
        Tool::Pencil => {
            if p.len() > 2 {
                let mut path = PathBuilder::stroke(px(w));
                path.move_to(at(p[0], p[1]));
                for pair in p[2..].chunks_exact(2) {
                    path.line_to(at(pair[0], pair[1]));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
            dot(p[0], p[1], window);
            dot(p[p.len() - 2], p[p.len() - 1], window);
        }
        Tool::Rect => {
            let mut path = PathBuilder::stroke(px(w));
            path.add_polygon(&[at(p[0], p[1]), at(p[2], p[1]), at(p[2], p[3]), at(p[0], p[3])], true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
        Tool::Arrow | Tool::Curve => {
            let (shaft, head) = if mark.tool == Tool::Curve {
                if p.len() < 4 {
                    return;
                }
                curve_arrow(p, mark.w)
            } else {
                let [shaft, head] = arrow(p, mark.w);
                (shaft[..4].to_vec(), head)
            };
            let mut path = PathBuilder::stroke(px(w));
            path.move_to(at(shaft[0], shaft[1]));
            for pair in shaft[2..].chunks_exact(2) {
                path.line_to(at(pair[0], pair[1]));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
            dot(shaft[0], shaft[1], window);
            let mut tip = PathBuilder::fill();
            tip.add_polygon(&[at(head[0], head[1]), at(head[2], head[3]), at(head[4], head[5])], true);
            if let Ok(tip) = tip.build() {
                window.paint_path(tip, color);
            }
        }
        Tool::Text => {}
    }
}

impl Render for Annotator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.desktop.upgrade().map(|d| d.read(cx).palette);
        let animate = window.is_visible() && !cx.reduce_motion()
            && self.desktop.upgrade().is_some_and(|desktop| !desktop.read(cx).lite_mode());
        let opacity = if animate {
            let elapsed = self.closing.unwrap_or(self.opened).elapsed().as_secs_f32() * 1000.;
            let duration = if self.closing.is_some() { CLOSE_MS } else { OPEN_MS };
            if elapsed < duration {
                window.request_animation_frame();
            }
            let t = crate::theme::bezier(EASE, (elapsed / duration).min(1.));
            if self.closing.is_some() { 1. - t } else { t }
        } else if self.closing.is_some() {
            0.
        } else {
            1.
        };
        let (ink, muted, line, soft, surface) = palette.map_or(
            (gpui::white(), gpui::white().opacity(0.6), gpui::white().opacity(0.1), gpui::white().opacity(0.06), gpui::black()),
            |p| (p.ink, p.muted, p.line, p.soft, p.surface),
        );
        let viewport = window.viewport_size();
        let stage = self.stage.get().map_or(
            (f32::from(viewport.width) - 96., f32::from(viewport.height) - 190.),
            |b| (f32::from(b.size.width), f32::from(b.size.height)),
        );
        let (nw, nh) = self.natural;
        // One px on each side is left for the ring that marks the picture's edge.
        let k = ((stage.0 - 2.) / nw).min((stage.1 - 2.) / nh).min(MAX_ZOOM).max(0.01);
        if (k - self.scale).abs() > f32::EPSILON {
            self.scale = k;
            self.version += 1;
        }
        let frame = (nw * k, nh * k);
        self.refresh_layer(frame, window, cx);
        let layer = self
            .layer
            .as_ref()
            .filter(|(v, _)| *v == self.version)
            .map(|(_, image)| image.clone());
        let thick = self.thick();
        let on_screen = (thick * k).round();
        let busy = self.saving;

        let tool_buttons = TOOLS.iter().enumerate().map(|(i, &(tool, label, letter, icon))| {
            Button::new(("annotate-tool", i)).cursor_pointer()
                .small()
                .ghost()
                .size(px(30.))
                .icon(line_icon(icon))
                .selected(self.tool == tool)
                .accessibility_label(tr(label))
                .tooltip(trf("{label} · {number} or {letter}", &[("label", &tr(label)), ("number", &(i + 1)), ("letter", &letter.to_uppercase())]))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.tool = tool;
                    view.focus.focus(window, cx);
                    cx.notify();
                }))
        });
        let swatches = COLORS.iter().map(|&(name, color)| {
            Button::new(("annotate-color", color as usize)).cursor_pointer()
                .small()
                .ghost()
                .size(px(30.))
                .selected(self.color == color)
                .accessibility_label(tr(name))
                .tooltip(tr(name))
                .child(div().size(px(14.)).rounded_full().bg(rgb(color)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.color = color;
                    cx.notify();
                }))
        });
        let sizes = SIZES.iter().map(|&(screen, label, stroke)| {
            Button::new(("annotate-size", screen as usize)).cursor_pointer()
                .small()
                .ghost()
                .size(px(30.))
                .selected(on_screen == screen)
                .accessibility_label(tr(label))
                .tooltip(trf("{label} · {screen} px · [ or ]", &[("label", &tr(label)), ("screen", &screen)]))
                .child(div().w(px(14.)).h(px(stroke)).rounded_full().bg(ink))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.size = Some(screen / view.scale);
                    cx.notify();
                }))
        });
        let divider = || div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(line);
        let actions = if self.confirm {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_color(ink).child(tr("Discard changes?")))
                .child(Button::new("annotate-keep").cursor_pointer().ghost().label(tr("Keep editing")).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.confirm = false;
                        view.focus.focus(window, cx);
                        cx.notify();
                    },
                )))
                .child(Button::new("annotate-discard").cursor_pointer().danger().label(tr("Discard")).on_click(cx.listener(
                    |view, _, window, cx| view.close(window, cx),
                )))
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(self.error.clone().map(|error| div().text_color(muted).child(error)))
                .child(
                    Button::new("annotate-cancel").cursor_pointer()
                        .ghost()
                        .label(tr("Cancel"))
                        .tooltip(tr("Cancel (Esc)"))
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, window, cx| view.ask_close(window, cx))),
                )
                .child(
                    Button::new("annotate-copy").cursor_pointer()
                        .ghost()
                        .label(tr("Copy"))
                        .disabled(busy || self.marks.is_empty() && self.draft.is_none() && self.needs_mark())
                        .on_click(cx.listener(|view, _, window, cx| view.export(true, window, cx))),
                )
                .child(
                    Button::new("annotate-save").cursor_pointer()
                        .primary()
                        .label(if busy { tr("Saving…") } else { tr("Save") })
                        .tooltip(if matches!(self.target, AnnotationTarget::Capture(_)) {
                            tr("Attach the image")
                        } else if self.marks.is_empty() {
                            tr("Draw something to save")
                        } else if matches!(self.target, AnnotationTarget::Board { .. }) {
                            tr("Attach the drawing")
                        } else {
                            tr("Replace the attachment with this drawing")
                        })
                        .disabled(busy || self.marks.is_empty() && self.draft.is_none() && self.needs_mark())
                        .on_click(cx.listener(|view, _, window, cx| view.export(false, window, cx))),
                )
        };
        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .id("annotate-tools")
                    .role(gpui::Role::Toolbar)
                    .aria_label(tr("Drawing tools"))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded(px(10.))
                    .bg(soft)
                    .children(tool_buttons)
                    .child(divider())
                    .children(swatches)
                    .child(divider())
                    .children(sizes)
                    .child(div().px(px(4.)).text_size(px(12.)).text_color(muted).child(format!("{on_screen} px")))
                    .child(divider())
                    .child(
                        Button::new("annotate-undo").cursor_pointer()
                            .small()
                            .ghost()
                            .size(px(30.))
                            .icon(line_icon("M5.5 3.5 2.5 6.5l3 3M2.5 6.5h7a4 4 0 0 1 0 8H7"))
                            .accessibility_label(tr("Undo"))
                            .tooltip(tr("Undo (Ctrl+Z)"))
                            .disabled(self.past.is_empty() || busy)
                            .on_click(cx.listener(|view, _, _, cx| view.undo(cx))),
                    )
                    .child(
                        Button::new("annotate-clear").cursor_pointer()
                            .small()
                            .ghost()
                            .size(px(30.))
                            .icon(line_icon("M2.5 4.5h11M6 4.5V3h4v1.5M4 4.5l.7 8.3c0 .4.4.7.8.7h5c.4 0 .8-.3.8-.7l.7-8.3"))
                            .accessibility_label(tr("Clear drawing"))
                            .tooltip(tr("Clear drawing (Undo brings it back)"))
                            .disabled(self.marks.is_empty() || busy)
                            .on_click(cx.listener(|view, _, _, cx| view.clear(cx))),
                    ),
            )
            .child(actions);

        let frame_bounds = self.frame.clone();
        let stage_bounds = self.stage.clone();
        let pending: Vec<Mark> = if layer.is_some() { Vec::new() } else { self.marks.clone() };
        let live = self.live.clone();
        let weak = cx.weak_entity();
        let painter = canvas(
            move |bounds, _, _| frame_bounds.set(Some(bounds)),
            move |bounds, (), window, _| {
                for mark in pending.iter().chain(live.iter()) {
                    paint_mark(mark, bounds.origin, k, window);
                }
                // Strokes keep tracking past the frame's edge until the button is released.
                let moving = weak.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        let _ = moving.update(cx, |view, cx| view.pointer_move(event.position, cx));
                    }
                });
                let releasing = weak.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        let _ = releasing.update(cx, |view, cx| view.pointer_up(event.position, window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        let text_box = self.draft.as_ref().map(|(x, y, input)| {
            let fs = self.font() * k;
            div()
                .absolute()
                .left(px(x * k))
                .top(px(y * k))
                .min_w(px(fs * 2.))
                .child(
                    Input::new(input)
                        .appearance(false)
                        .aria_label(tr("Text"))
                        .text_size(px(fs))
                        .font_family(TEXT_FONT)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(self.color))
                        .p_0(),
                )
        });
        let image_frame = div()
            .id("annotate-frame")
            .relative()
            .flex_none()
            .w(px(frame.0))
            .h(px(frame.1))
            .cursor(if self.tool == Tool::Text { gpui::CursorStyle::IBeam } else { gpui::CursorStyle::Crosshair })
            .role(gpui::Role::Image)
            .aria_label(tr("Drawing area"))
            .child(img(self.image.clone()).absolute().inset_0().size_full())
            .children(layer.map(|layer| img(layer).absolute().inset_0().size_full()))
            .child(painter)
            // A crisp ring just outside the picture, so it is clear where drawing lands.
            .child(div().absolute().inset(px(-1.)).border_1().border_color(ink.opacity(0.45)))
            .children(text_box)
            .on_mouse_down(MouseButton::Left, cx.listener(|view, event: &MouseDownEvent, window, cx| {
                view.pointer_down(event, window, cx);
            }))
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, cx| {
                if !event.modifiers.control || view.confirm {
                    return;
                }
                let dy = f32::from(event.delta.pixel_delta(px(33.)).y);
                view.resize(SIZE_STEP.powf(dy / 100.).clamp(1. / SIZE_STEP, SIZE_STEP), cx);
                cx.stop_propagation();
            }));
        div()
            .id("annotator")
            .role(gpui::Role::Dialog)
            .aria_label(trf("Draw on {name}", &[("name", &self.name)]))
            .track_focus(&self.focus)
            .key_context("Annotator")
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    view.escape(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(Self::key_down))
            .flex()
            .flex_col()
            .gap(px(10.))
            .h(viewport.height - px(120.))
            .opacity(opacity)
            .bg(surface)
            .child(toolbar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if stage_bounds.replace(Some(bounds)).map(|b| b.size) != Some(bounds.size) {
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(image_frame),
            )
    }
}
