use super::{Appearance, Palette};
use gpui::{
    AnyElement, Bounds, Corners, Hsla, IntoElement, Pixels, RenderImage, Styled, Window, canvas,
    div, fill, point, px, rgb, size,
};
use image::{Frame, RgbaImage};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Backdrop {
    #[default]
    Grid,
    Plain,
    Grain,
    Linen,
    Steel,
    Stone,
}

impl Backdrop {
    pub const OPTIONS: [(Self, &'static str, &'static str); 6] = [
        (
            Self::Grid,
            "Animated grid",
            "A faint grid that lights up under the mouse.",
        ),
        (
            Self::Plain,
            "Plain",
            "Just the theme color. Nothing runs behind the app.",
        ),
        (
            Self::Grain,
            "Paper grain",
            "Fine paper texture with a faint light from above.",
        ),
        (Self::Linen, "Linen", "Fine woven threads with warm light from the left."),
        (Self::Steel, "Brushed steel", "Fine horizontal strokes with a cool sheen."),
        (Self::Stone, "Matte stone", "Soft mineral patches with tiny flecks."),
    ];

    pub fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Desktop saved plain_background, the inverse of the old web flag. A removed kind (dots, aurora, contour)
        // fails to parse and loads as the default.
        Ok(match serde_json::Value::deserialize(d)? {
            serde_json::Value::Bool(true) => Self::Plain,
            other => serde_json::from_value(other).unwrap_or_default(),
        })
    }

    pub fn animated(self) -> bool {
        self == Self::Grid
    }

    pub fn layer(self, p: Palette, cell: usize) -> AnyElement {
        if self == Self::Plain {
            return div().into_any_element();
        }
        canvas(|_, _, _| (), move |bounds, _, window, _| self.paint(p, cell, bounds, Pass::All, window))
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// Paints the backdrop laid out over `bounds`. A faded pass leaves out the static grain and draws the rest at
    /// `alpha`, skipping whatever falls outside the current content mask, so a thin clip costs little.
    pub(crate) fn paint(
        self,
        p: Palette,
        cell: usize,
        bounds: Bounds<Pixels>,
        pass: Pass,
        window: &mut Window,
    ) {
        let (grain, alpha) = match pass {
            Pass::All => (true, 1.),
            Pass::Faded(alpha) => (false, alpha),
        };
        let clip = window.content_mask().bounds.intersect(&bounds);
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        // Grid lines inside the clip only, in steps of `cell` from the backdrop's origin.
        let steps = |from: Pixels, to: Pixels, origin: Pixels, extent: f32| {
            let first = (f32::from(from - origin) / cell as f32).ceil().max(0.) as usize;
            let last = f32::from(to - origin).min(extent).max(0.) as usize;
            (first * cell..=last).step_by(cell)
        };
        match self {
            Self::Plain => {}
            Self::Grid => {
                if alpha <= 0. || clip.is_empty() {
                    return;
                }
                let color = grid_color(p);
                let color = color.opacity(color.a * alpha);
                for x in steps(clip.left(), clip.right(), bounds.left(), w - 1.) {
                    let origin = point(bounds.left() + px(x as f32), clip.top());
                    window.paint_quad(fill(Bounds::new(origin, size(px(1.), clip.size.height)), color));
                }
                for y in steps(clip.top(), clip.bottom(), bounds.top(), h - 1.) {
                    let origin = point(clip.left(), bounds.top() + px(y as f32));
                    window.paint_quad(fill(Bounds::new(origin, size(clip.size.width, px(1.))), color));
                }
            }
            _ => {
                if !grain {
                    return;
                }
                let Some(surface) = self.texture(Look::of(p)) else { return };
                // Pad the glow so the GPU samples its outer edge beyond the window.
                let origin = bounds.origin + point(px((surface.center - 1.5) * w), px(-1.05 * h));
                let dest = Bounds::new(origin, size(px(3. * w), px(2.1 * h)));
                let _ = window.paint_image(bounds, dest, Corners::default(), surface.glow.clone(), 0, false);
                let tile = &surface.tile;
                let side = surface.noise.width() as usize;
                for y in (0..h.ceil() as usize).step_by(side) {
                    for x in (0..w.ceil() as usize).step_by(side) {
                        let origin = bounds.origin + point(px(x as f32), px(y as f32));
                        let dest = Bounds::new(origin, size(px(side as f32), px(side as f32)));
                        let _ = window.paint_image(bounds, dest, Corners::default(), tile.clone(), 0, false);
                    }
                }
            }
        }
    }
}

/// Which part of a backdrop a paint call draws.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pass {
    All,
    /// Grid lines at this opacity; the static grain is left to the caller.
    Faded(f32),
}

pub(crate) fn grid_color(p: Palette) -> Hsla {
    match p.appearance {
        Appearance::Forest => Hsla::from(rgb(0xd2ebd7)).opacity(0.022),
        Appearance::Kanagawa => Hsla::from(rgb(0xc5c9c5)).opacity(0.022),
        Appearance::Flexoki => Hsla::from(rgb(0xcecdc3)).opacity(0.02),
        Appearance::Gruvbox => Hsla::from(rgb(0xd4be98)).opacity(0.022),
        Appearance::Nord => Hsla::from(rgb(0xd8dee9)).opacity(0.025),
        Appearance::Light | Appearance::Mist => p.ink.opacity(0.045),
        _ => gpui::white().opacity(0.02),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Look {
    Dark,
    Light,
    Mist,
    Carbon,
}

impl Look {
    pub(super) fn of(p: Palette) -> Self {
        match p.appearance {
            Appearance::Carbon => Self::Carbon,
            Appearance::Mist => Self::Mist,
            Appearance::Light => Self::Light,
            _ => Self::Dark,
        }
    }
}

pub(super) struct Texture {
    noise: image::GrayImage,
    tile: Arc<RenderImage>,
    glow: Arc<RenderImage>,
    center: f32,
    tint: [u8; 3],
    strength: f32,
    alpha: u8,
}

impl Backdrop {
    pub(super) fn texture(self, look: Look) -> Option<&'static Texture> {
        // Square tiles and top light, in the same theme order as Look and the web backdrop rules.
        let (bytes, center, shades): (&[u8], f32, [_; 4]) = match self {
            Self::Grid | Self::Plain => return None,
            Self::Grain => (include_bytes!("grain.png"), 0.5, [
                ([255, 255, 255], 0.045, 7),
                ([43, 42, 39], 0.035, 13),
                ([20, 145, 160], 0.045, 12),
                ([200, 215, 230], 0.035, 10),
            ]),
            Self::Linen => (include_bytes!("../../../web/src/backdrops/linen.png"), 0.18, [
                ([255, 207, 147], 0.058, 10),
                ([138, 85, 33], 0.055, 15),
                ([181, 111, 61], 0.048, 14),
                ([246, 202, 159], 0.048, 10),
            ]),
            Self::Steel => (include_bytes!("../../../web/src/backdrops/steel.png"), 0.72, [
                ([160, 203, 240], 0.068, 9),
                ([44, 97, 148], 0.065, 13),
                ([23, 95, 137], 0.055, 12),
                ([164, 207, 248], 0.06, 9),
            ]),
            Self::Stone => (include_bytes!("../../../web/src/backdrops/stone.png"), 0.42, [
                ([216, 218, 193], 0.042, 12),
                ([74, 66, 52], 0.035, 18),
                ([38, 95, 105], 0.04, 17),
                ([179, 197, 201], 0.032, 12),
            ]),
        };
        static CACHE: [[OnceLock<Texture>; 4]; Backdrop::OPTIONS.len()] =
            [const { [const { OnceLock::new() }; 4] }; Backdrop::OPTIONS.len()];
        Some(CACHE[self as usize][look as usize].get_or_init(|| {
            let (tint, strength, alpha) = shades[look as usize];
            let noise = image::load_from_memory(bytes).unwrap().into_luma8();
            let tile = RgbaImage::from_fn(noise.width(), noise.height(), |x, y| {
                let grey = noise.get_pixel(x, y)[0];
                image::Rgba([grey, grey, grey, alpha])
            });
            // Keep the original paper sprite's channel order. New tints are RGB and GPUI expects BGRA.
            let [r, g, b] = tint;
            let tint = if self == Self::Grain { tint } else { [b, g, r] };
            let glow = RgbaImage::from_fn(256, 256, |x, y| {
                let d = 1.5 * (x as f32 - 127.5).hypot(y as f32 - 127.5) / 128.;
                image::Rgba([tint[0], tint[1], tint[2], (strength * (1. - d).max(0.) * 255.).round() as u8])
            });
            Texture {
                noise, center, tint, strength, alpha,
                tile: Arc::new(RenderImage::new([Frame::new(tile)])),
                glow: Arc::new(RenderImage::new([Frame::new(glow)])),
            }
        }))
    }
}

impl Texture {
    /// Sample in window coordinates so the transcript fades line up with the surrounding texture.
    pub(super) fn blend(&self, bgra: &mut [u8; 4], x: f32, y: f32, width: f32, height: f32) {
        let distance = (x / width - self.center).hypot(y / (0.7 * height));
        let glow = (self.strength * (1. - distance).max(0.) * 255.).round() / 255.;
        let side = self.noise.width() as i32;
        let wrap = |v: f32| (v.floor() as i32).rem_euclid(side) as u32;
        let grey = self.noise.get_pixel(wrap(x), wrap(y))[0];
        for (out, tint) in bgra[..3].iter_mut().zip(self.tint) {
            let lit = (*out as f32 + (tint as f32 - *out as f32) * glow).round();
            *out = (lit + (grey as f32 - lit) * (self.alpha as f32 / 255.)).round() as u8;
        }
    }
}

/// The theme's base colour at (`u`, `v`) across the window, both 0..1: its sheen, or the flat `bg`.
pub(crate) fn base_color(p: Palette, u: f32, v: f32) -> gpui::Rgba {
    let Some((top, bottom, angle, middle, strength, radius)) = sheen_spec(p) else {
        return p.bg.to_rgb();
    };
    let (dx, dy) = f32::to_radians(angle).sin_cos();
    let (a, b, c, light) = (rgb(top), p.bg.to_rgb(), rgb(bottom), p.accent.to_rgb());
    let t = (dx * 1.6 * u - dy * v) / (dx * 1.6 - dy);
    let base = if t < middle { a.blend(b.alpha(t / middle)) } else { b.blend(c.alpha((t - middle) / (1. - middle))) };
    let distance = ((u - 0.5) / radius).hypot((v + 0.1) / 0.7);
    base.blend(light.alpha(strength * (1. - distance / 0.6).max(0.)))
}

fn sheen_spec(p: Palette) -> Option<(u32, u32, f32, f32, f32, f32)> {
    Some(match p.appearance {
        Appearance::Forest => (0x121a15, 0x0d1310, 170., 0.5, 0.05, 1.2),
        // Editor palettes: a neutral top light, no accent glow (web: their --sheen).
        Appearance::Kanagawa => (0x1b1919, 0x161414, 170., 0.5, 0., 1.),
        Appearance::Flexoki => (0x131212, 0x0e0d0d, 170., 0.5, 0., 1.),
        Appearance::Gruvbox => (0x2b2b2b, 0x262626, 170., 0.5, 0., 1.),
        Appearance::Nord => (0x313743, 0x2c313d, 170., 0.5, 0., 1.),
        Appearance::Mist => (0xf6f8fa, 0xeef2f5, 175., 0.4, 0., 1.),
        _ => return None,
    })
}

pub(crate) fn sheen(p: Palette) -> Option<AnyElement> {
    sheen_spec(p)?;
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                static SKINS: [OnceLock<Arc<RenderImage>>; 9] = [const { OnceLock::new() }; 9];
                let skin = SKINS[p.appearance as usize].get_or_init(|| {
                    let pixels = RgbaImage::from_fn(512, 320, |x, y| {
                        let color = base_color(p, x as f32 / 512., y as f32 / 320.);
                        image::Rgba([color.b, color.g, color.r, 1.].map(|v| (255. * v).round() as u8))
                    });
                    Arc::new(RenderImage::new([Frame::new(pixels)]))
                });
                let _ = window.paint_image(bounds, bounds, Corners::default(), skin.clone(), 0, false);
            },
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}
