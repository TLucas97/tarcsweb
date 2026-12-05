use gpui::{Bounds, Corners, Pixels, RenderImage, Styled, Window, canvas};
use image::{Frame, Rgba, RgbaImage};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Default, Clone)]
pub(crate) struct CarbonBackground {
    root: Rc<RefCell<Option<Raster>>>,
    // Top and bottom transcript fades, painted from the same pixels so they blend into the backdrop.
    fades: Rc<RefCell<[Option<Fade>; 2]>>,
}

struct Raster {
    bounds: Bounds<Pixels>,
    scale: f32,
    image: Arc<RenderImage>,
}

struct Fade {
    band: Bounds<Pixels>,
    root: Bounds<Pixels>,
    scale: f32,
    image: Arc<RenderImage>,
}

impl CarbonBackground {
    pub(crate) fn layer(&self) -> impl gpui::IntoElement {
        let cached = Rc::clone(&self.root);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let scale = window.scale_factor();
                let mut cached = cached.borrow_mut();
                if cached
                    .as_ref()
                    .is_none_or(|raster| raster.bounds != bounds || raster.scale != scale)
                {
                    let Some(image) = raster(bounds, bounds, scale, None) else {
                        return;
                    };
                    let image = Raster { bounds, scale, image };
                    if let Some(previous) = cached.replace(image) {
                        let _ = window.drop_image(previous.image);
                    }
                }
                if let Some(raster) = cached.as_ref() {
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
        let Some(root) = self.root.borrow().as_ref().map(|raster| raster.bounds) else {
            return false;
        };
        let scale = window.scale_factor();
        let slot = usize::from(!opaque_top);
        let mut fades = self.fades.borrow_mut();
        if fades[slot]
            .as_ref()
            .is_none_or(|fade| fade.band != band || fade.root != root || fade.scale != scale)
        {
            let Some(image) = raster(root, band, scale, Some(opaque_top)) else {
                return false;
            };
            if let Some(previous) = fades[slot].replace(Fade { band, root, scale, image }) {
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
fn raster(root: Bounds<Pixels>, area: Bounds<Pixels>, scale: f32, fade: Option<bool>) -> Option<Arc<RenderImage>> {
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

    let (base_x, base_up) = 165_f32.to_radians().sin_cos();
    let (grain_x, grain_up) = 115_f32.to_radians().sin_cos();
    let base_length = base_x * width - base_up * height;
    let pixel = 1. / scale;
    let bgra = RgbaImage::from_fn(columns, rows, |column, row| {
        let device_x = origin_x as u32 + column;
        let device_y = origin_y as u32 + row;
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
        let dither = [[-0.375, 0.375], [0.125, -0.125]][device_y as usize % 2][device_x as usize % 2];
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
        // Straight alpha: gpui premultiplies sprite samples itself.
        let alpha = fade.map_or(255, |opaque_top| {
            let t = (row as f32 + 0.5) / rows as f32;
            ((if opaque_top { 1. - t } else { t }) * 255.).round() as u8
        });
        Rgba([
            channel(20., 13., 16., 210.),
            channel(17., 11., 13., 190.),
            channel(15., 10., 12., 170.),
            alpha,
        ])
    });
    Some(Arc::new(RenderImage::new([Frame::new(bgra)])))
}
