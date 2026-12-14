//! The transcript's top and bottom fades. gpui has no masks, so each fade covers the text with the backdrop itself:
//! the theme's base (sheen, grain) from a raster that ramps to clear, then its grid lines and glows painted live in
//! thin strips that ramp the same way.
use super::{
    Palette,
    backdrop::{Backdrop, Look, Pass, base_color},
};
use gpui::{Bounds, ContentMask, Corners, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, RgbaImage};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
};

/// One transcript edge: the band its fade covers, opaque at the top edge or at the bottom one.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Edge {
    pub(crate) band: Bounds<Pixels>,
    pub(crate) opaque_top: bool,
}

/// The backdrop's live layer as the window paints it this frame.
#[derive(Clone, Copy)]
pub(crate) struct Live {
    pub(crate) kind: Backdrop,
    pub(crate) cell: usize,
}

/// Strip height for the live strokes; their opacity steps once per strip.
const STRIP: f32 = 3.;

#[derive(Default, Clone)]
pub(crate) struct EdgeFades {
    // One raster per edge, rebuilt when its band, the window, the scale or the look changes.
    bases: Rc<RefCell<[Option<Base>; 2]>>,
}

struct Base {
    key: (Bounds<Pixels>, Bounds<Pixels>, u32, usize, Backdrop),
    image: Arc<RenderImage>,
}

impl EdgeFades {
    /// Paints `edge` over the text below it; `effects` adds the grid's glow and streaks to one strip at an opacity.
    pub(crate) fn paint(
        &self,
        edge: Edge,
        root: Bounds<Pixels>,
        p: Palette,
        live: Option<Live>,
        effects: &dyn Fn(Bounds<Pixels>, f32, &mut Window),
        window: &mut Window,
    ) {
        let band = edge.band;
        if band.size.width <= px(0.) || band.size.height <= px(0.) {
            return;
        }
        let scale = window.scale_factor();
        let kind = live.map_or(Backdrop::Plain, |live| live.kind);
        let key = (band, root, scale.to_bits(), p.appearance as usize, kind);
        let slot = usize::from(!edge.opaque_top);
        let mut bases = self.bases.borrow_mut();
        if bases[slot].as_ref().is_none_or(|base| base.key != key) {
            let Some(image) = raster(p, root, band, scale, edge.opaque_top, kind) else {
                return;
            };
            if let Some(previous) = bases[slot].replace(Base { key, image }) {
                let _ = window.drop_image(previous.image);
            }
        }
        if let Some(base) = bases[slot].as_ref() {
            let _ = window.paint_image(band, band, Corners::default(), base.image.clone(), 0, false);
        }
        drop(bases);
        let Some(live) = live.filter(|live| live.kind == Backdrop::Grid) else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
            let height = f32::from(band.size.height);
            let count = (height / STRIP).ceil() as usize;
            for index in 0..count {
                let top = index as f32 * STRIP;
                let strip = Bounds::new(
                    band.origin + point(px(0.), px(top)),
                    size(band.size.width, px(STRIP.min(height - top))),
                );
                let t = (top + STRIP / 2.).min(height) / height;
                let alpha = if edge.opaque_top { 1. - t } else { t };
                window.with_content_mask(Some(ContentMask { bounds: strip }), |window| {
                    live.kind.paint(p, live.cell, root, Pass::Faded(alpha), window);
                    effects(strip, alpha, window);
                });
            }
        });
    }
}

/// The base under `band` (sheen or flat bg, plus the texture), in straight-alpha BGRA ramping to clear.
fn raster(
    p: Palette,
    root: Bounds<Pixels>,
    band: Bounds<Pixels>,
    scale: f32,
    opaque_top: bool,
    kind: Backdrop,
) -> Option<Arc<RenderImage>> {
    let left = (f32::from(band.left()) * scale).round();
    let top = (f32::from(band.top()) * scale).round();
    let columns = ((f32::from(band.right()) * scale).round() - left) as u32;
    let rows = ((f32::from(band.bottom()) * scale).round() - top) as u32;
    let (width, height) = (f32::from(root.size.width), f32::from(root.size.height));
    if columns == 0 || rows == 0 || width <= 0. || height <= 0. {
        return None;
    }
    let texture = kind.texture(Look::of(p));
    let paint = |column: u32, row: u32| {
        let x = (left + column as f32 + 0.5) / scale - f32::from(root.left());
        let y = (top + row as f32 + 0.5) / scale - f32::from(root.top());
        let color = base_color(p, x / width, y / height);
        let t = (row as f32 + 0.5) / rows as f32;
        let alpha = if opaque_top { 1. - t } else { t };
        let mut bgra = [color.b, color.g, color.r, alpha].map(|v| (v * 255.).round().clamp(0., 255.) as u8);
        if let Some(texture) = texture {
            texture.blend(&mut bgra, x, y, width, height);
        }
        bgra
    };
    let stride = columns as usize * 4;
    let mut buffer = vec![0; stride * rows as usize];
    // Bands of rows on every core: a resize rebuilds this raster each frame.
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(rows as usize);
    let chunk = (rows as usize).div_ceil(threads);
    std::thread::scope(|scope| {
        for (index, part) in buffer.chunks_mut(chunk * stride).enumerate() {
            let paint = &paint;
            scope.spawn(move || {
                for (offset, line) in part.chunks_exact_mut(stride).enumerate() {
                    let row = (index * chunk + offset) as u32;
                    for (column, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        *out = paint(column as u32, row);
                    }
                }
            });
        }
    });
    Some(Arc::new(RenderImage::new([Frame::new(RgbaImage::from_raw(columns, rows, buffer)?)])))
}
