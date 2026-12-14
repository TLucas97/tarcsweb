use crate::conversation::images::ConversationImage;
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageDecoder as _, ImageReader, Limits, RgbaImage};
use std::{io::Cursor, sync::Arc};

const MAX_SOURCE_DIMENSION: u32 = 8192;
const MAX_SOURCE_PIXELS: u64 = 32 * 1024 * 1024;
const MAX_DECODE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PREVIEW_DIMENSION: u32 = 4096;
const MAX_PREVIEW_PIXELS: u64 = 8 * 1024 * 1024;
const BACKGROUND: u8 = 32;

pub(super) struct Pair {
    pub images: [Arc<RenderImage>; 2],
    pub difference: Option<Arc<RenderImage>>,
    pub sizes: [(u32, u32); 2],
    pub reduced: bool,
}

impl Pair {
    pub fn load([a, b]: [ConversationImage; 2]) -> Option<Self> {
        let (mut a, a_size) = decode(a)?;
        let (mut b, b_size) = decode(b)?;
        let sizes = [a_size, b_size];
        let reduced = a.dimensions() != a_size || b.dimensions() != b_size;
        let linear: [f32; 256] = std::array::from_fn(|index| {
            let value = index as f32 / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        let encode = |value: f32| {
            let value = value.clamp(0., 1.);
            let encoded = if value <= 0.0031308 {
                value * 12.92
            } else {
                1.055 * value.powf(1. / 2.4) - 0.055
            };
            (encoded * 255.).round() as u8
        };
        let background = linear[usize::from(BACKGROUND)];
        let flatten = |pixel: &image::Rgba<u8>, channel: usize| {
            let alpha = f32::from(pixel[3]) / 255.;
            linear[usize::from(pixel[channel])] * alpha + background * (1. - alpha)
        };
        let difference = (sizes[0] == sizes[1]).then(|| {
            let mut difference = RgbaImage::new(a.width(), a.height());
            for ((a, b), out) in a.pixels().zip(b.pixels()).zip(difference.pixels_mut()) {
                for channel in 0..3 {
                    out[2 - channel] = encode((flatten(a, channel) - flatten(b, channel)).abs());
                }
                out[3] = 255;
            }
            render_image(difference)
        });
        for pixels in [&mut a, &mut b] {
            for pixel in pixels.pixels_mut() {
                if pixel[3] != 255 {
                    let rgb = [0, 1, 2].map(|channel| encode(flatten(pixel, channel)));
                    pixel.0 = [rgb[0], rgb[1], rgb[2], 255];
                }
                pixel.0.swap(0, 2);
            }
        }
        Some(Self {
            images: [render_image(a), render_image(b)],
            difference,
            sizes,
            reduced,
        })
    }
}

fn decode(input: ConversationImage) -> Option<(RgbaImage, (u32, u32))> {
    let data = super::super::audio::read_media(input).ok()?;
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    limits.check_dimensions(width, height).ok()?;
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > MAX_SOURCE_PIXELS || decoder.total_bytes() > MAX_DECODE_BYTES {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let original = (image.width(), image.height());
    let scale = (MAX_PREVIEW_PIXELS as f64 / pixels as f64)
        .sqrt()
        .min(f64::from(MAX_PREVIEW_DIMENSION) / f64::from(original.0.max(original.1)));
    if scale < 1. {
        let width = ((f64::from(original.0) * scale).floor() as u32).max(1);
        let height = ((f64::from(original.1) * scale).floor() as u32).max(1);
        image = image.thumbnail_exact(width, height);
    }
    Some((image.into_rgba8(), original))
}

pub(crate) fn oriented_image(input: ConversationImage) -> Option<(Arc<RenderImage>, f32)> {
    let (mut pixels, (width, height)) = decode(input)?;
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some((render_image(pixels), width as f32 / height as f32))
}

fn render_image(pixels: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}
