use super::backdrop::{Backdrop, Look};
use gpui::{Bounds, Corners, ImageId, Pixels, RenderImage, Styled, Window, canvas};
use image::{Frame, RgbaImage};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Backdrops kept for recent window sizes, so resizing back or restoring skips the raster.
const KEEP: usize = 3;

#[derive(Default, Clone)]
pub(crate) struct CarbonBackground {
    /// Newest first; the first one is on screen and the only one in the sprite atlas.
    root: Rc<RefCell<Vec<Raster>>>,
    // Top and bottom transcript fades, painted from the same pixels so they blend into the backdrop.
    fades: Rc<RefCell<[Option<Fade>; 2]>>,
}

struct Raster {
    bounds: Bounds<Pixels>,
    scale: f32,
    backdrop: Backdrop,
    image: Arc<RenderImage>,
}

struct Fade {
    band: Bounds<Pixels>,
    source: ImageId,
    scale: f32,
    image: Arc<RenderImage>,
}

impl CarbonBackground {
    pub(crate) fn layer(&self, backdrop: Backdrop) -> impl gpui::IntoElement {
        let cached = Rc::clone(&self.root);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let scale = window.scale_factor();
                let mut cached = cached.borrow_mut();
                let hit = cached
                    .iter()
                    .position(|raster| raster.bounds == bounds && raster.scale == scale && raster.backdrop == backdrop);
                if hit != Some(0) {
                    let next = match hit {
                        Some(index) => cached.remove(index),
                        None => {
                            let Some(image) = raster(bounds, bounds, scale, backdrop, None, None) else {
                                return;
                            };
                            Raster { bounds, scale, backdrop, image }
                        }
                    };
                    if let Some(previous) = cached.first() {
                        let _ = window.drop_image(previous.image.clone());
                    }
                    cached.insert(0, next);
                    cached.truncate(KEEP);
                }
                if let Some(raster) = cached.first() {
                    let _ = window.paint_image(
                        bounds,
                        bounds,
                        Corners::default(),
                        raster.image.clone(),
                        0,
                        false,
                    );
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Paints `band` with the backdrop's own pixels, fading to clear; false until the backdrop has painted once.
    pub(crate) fn paint_fade(&self, band: Bounds<Pixels>, opaque_top: bool, window: &mut Window) -> bool {
        let roots = self.root.borrow();
        let Some(current) = roots.first() else {
            return false;
        };
        let root = current.bounds;
        let scale = window.scale_factor();
        let slot = usize::from(!opaque_top);
        let mut fades = self.fades.borrow_mut();
        if fades[slot]
            .as_ref()
            .is_none_or(|fade| fade.band != band || fade.source != current.image.id || fade.scale != scale)
        {
            let source = (current.scale == scale).then_some(&*current.image);
            let Some(image) = raster(root, band, scale, current.backdrop, Some(opaque_top), source) else {
                return false;
            };
            if let Some(previous) = fades[slot].replace(Fade { band, source: current.image.id, scale, image }) {
                let _ = window.drop_image(previous.image);
            }
        }
        if let Some(fade) = fades[slot].as_ref() {
            let _ = window.paint_image(band, band, Corners::default(), fade.image.clone(), 0, false);
        }
        true
    }
}

/// Rasterizes `area` of the backdrop laid out over `root`; `fade` ramps alpha to clear (Some(true) = opaque at top).
/// `source`, the backdrop already rasterized over all of `root`, lends its pixels when it covers `area`.
fn raster(
    root: Bounds<Pixels>,
    area: Bounds<Pixels>,
    scale: f32,
    backdrop: Backdrop,
    fade: Option<bool>,
    source: Option<&RenderImage>,
) -> Option<Arc<RenderImage>> {
    let width = f32::from(root.size.width);
    let height = f32::from(root.size.height);
    let left = (f32::from(area.left()) * scale).round();
    let top = (f32::from(area.top()) * scale).round();
    let columns = ((f32::from(area.right()) * scale).round() - left) as u32;
    let rows = ((f32::from(area.bottom()) * scale).round() - top) as u32;
    if columns == 0 || rows == 0 || width <= 0. || height <= 0. {
        return None;
    }
    let origin_x = left - (f32::from(root.left()) * scale).round();
    let origin_y = top - (f32::from(root.top()) * scale).round();
    // Straight alpha: gpui premultiplies sprite samples itself.
    let alpha = move |row: u32| {
        fade.map_or(255, |opaque_top| {
            let t = (row as f32 + 0.5) / rows as f32;
            ((if opaque_top { 1. - t } else { t }) * 255.).round() as u8
        })
    };
    let stride = columns as usize * 4;
    let mut buffer = vec![0; stride * rows as usize];

    let covered = source.filter(|source| {
        let size = source.size(0);
        origin_x >= 0. && origin_y >= 0.
            && origin_x as u32 + columns <= size.width.0 as u32
            && origin_y as u32 + rows <= size.height.0 as u32
    });
    if let Some((bytes, pitch)) = covered.and_then(|source| Some((source.as_bytes(0)?, source.size(0).width.0 as usize * 4))) {
        for (row, line) in buffer.chunks_exact_mut(stride).enumerate() {
            let start = (origin_y as usize + row) * pitch + origin_x as usize * 4;
            line.copy_from_slice(&bytes[start..start + stride]);
            let alpha = alpha(row as u32);
            line.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel[3] = alpha);
        }
        return Some(Arc::new(RenderImage::new([Frame::new(RgbaImage::from_raw(columns, rows, buffer)?)])));
    }

    let (base_x, base_up) = 165_f32.to_radians().sin_cos();
    let (grain_x, grain_up) = 115_f32.to_radians().sin_cos();
    let base_length = base_x * width - base_up * height;
    let pixel = 1. / scale;
    // Compose the texture here so the transcript fades can copy the finished surface.
    let texture = backdrop.texture(Look::Carbon);
    let paint = move |column: u32, row: u32| {
        let device_x = origin_x as i32 + column as i32;
        let device_y = origin_y as i32 + row as i32;
        let x = (device_x as f32 + 0.5) * pixel;
        let y = (device_y as f32 + 0.5) * pixel;
        let base = (base_x * x - base_up * y) / base_length;
        let before = (base / 0.45).min(1.);
        let after = ((base - 0.45) / 0.55).max(0.);
        let grain = (grain_x * x - grain_up * y).rem_euclid(3.) < 1.;
        let radius_x = (x / width - 0.5) / 1.2;
        let radius_y = (y / height + 0.1) / 0.7;
        let radius = (radius_x * radius_x + radius_y * radius_y).sqrt();
        let light = 0.07 * (1. - radius / 0.6).max(0.);

        // Dither each layer before the next blend to keep the faint ramps visible in 8 bits.
        let dither = [[-0.375, 0.375], [0.125, -0.125]]
            [device_y.rem_euclid(2) as usize][device_x.rem_euclid(2) as usize];
        let channel = |top: f32, middle: f32, bottom: f32, glow: f32| {
            let base = top + (middle - top) * before + (bottom - middle) * after;
            let mut color = (base + dither).round();
            if grain {
                color = (color + (255. - color) * 0.012 + dither).round();
            }
            if light > 0. {
                color = (color + (glow - color) * light + dither).round();
            }
            color as u8
        };
        let mut bgra = [
            channel(20., 13., 16., 210.),
            channel(17., 11., 13., 190.),
            channel(15., 10., 12., 170.),
            alpha(row),
        ];
        if let Some(texture) = texture {
            texture.blend(&mut bgra, x, y, width, height);
        }
        bgra
    };
    // Bands of rows on every core: a full-window raster blocks the frame it is drawn in.
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(rows as usize);
    let band = (rows as usize).div_ceil(threads);
    std::thread::scope(|scope| {
        for (index, chunk) in buffer.chunks_mut(band * stride).enumerate() {
            let paint = &paint;
            scope.spawn(move || {
                for (offset, line) in chunk.chunks_exact_mut(stride).enumerate() {
                    let row = (index * band + offset) as u32;
                    for (column, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        *out = paint(column as u32, row);
                    }
                }
            });
        }
    });
    Some(Arc::new(RenderImage::new([Frame::new(RgbaImage::from_raw(columns, rows, buffer)?)])))
}
