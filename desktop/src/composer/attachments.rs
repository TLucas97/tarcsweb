use crate::i18n::{tr, trf};
mod annotate;

use super::Draft;
use crate::{
    protocol::{FileKind, TextLink, Upload},
    shell::Desktop,
    theme::{
        TypeRole,
        focus_overlay::{FocusMode, FocusOverlay, close_focus, open_focus},
    },
};
use gpui::{
    AnyElement, App, AppContext as _, ClipboardEntry, ClipboardItem, Context, Focusable as _, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, PathPromptOptions,
    RenderImage, StatefulInteractiveElement as _, Styled as _, StyledImage as _, SvgRenderer,
    WeakEntity, Window, div, img, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{BufferPoint, DisplayPoint, Enter, Rope, RopeExt as _, Textarea, TextareaState},
};
use gpui_kit_assets::IconName;
use serde::{Deserialize, Serialize};
use std::{io::Read as _, ops::Range, path::PathBuf, sync::Arc};

const MAX_FILES: usize = 10;
const MAX_PASTES: usize = 20;
const MAX_LINKS: usize = 50;
const IMAGE_BYTES: u64 = 5_250_000;
const ATTACHMENT_TINTS: [u32; 6] = [0xc48c1e, 0x3b78d6, 0x349158, 0x8c5cd2, 0xce4c6c, 0x1c929c];

pub(super) fn composer_mention_marks(text: &Rope) -> Vec<Range<usize>> {
    if !text.chars().any(|ch| ch == '@') {
        return Vec::new();
    }
    let text = text.to_string();
    let mut until = 0;
    text.match_indices('@').filter_map(|(start, _)| {
        if start < until || start > 0 && !text[..start].ends_with(char::is_whitespace) {
            return None;
        }
        let next = &text[start + 1..];
        let len = if let Some(quoted) = next.strip_prefix('"') {
            let (path, _) = quoted.split_once('"')?;
            (!path.is_empty() && !path.contains('\n')).then_some(path.len() + 2)?
        } else {
            let path = next.split(|ch: char| ch.is_whitespace() || ch == '"').next()?
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
            path.contains(['.', '/', '~']).then_some(path.len())?
        };
        until = start + 1 + len;
        Some(start..until)
    }).collect()
}

#[derive(Clone, Deserialize, Serialize)]
struct File {
    key: u64,
    upload: Upload,
    #[serde(skip)]
    preview: Option<Arc<RenderImage>>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Paste {
    key: u64,
    text: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct Link {
    range: Range<usize>,
    key: u64,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Tray {
    files: Vec<File>,
    pastes: Vec<Paste>,
    links: Vec<Link>,
    #[serde(skip)]
    note: Option<Vec<AttachmentIssue>>,
    #[serde(skip)]
    reading: usize,
    #[serde(skip)]
    picker_open: bool,
}

#[derive(Clone)]
pub(crate) enum AttachmentIssue {
    Message(&'static str),
    File { key: &'static str, name: String },
    Limit { max: usize, count: usize },
    Server(String),
}

impl AttachmentIssue {
    pub(crate) fn file(key: &'static str, name: &str) -> Self {
        Self::File { key, name: name.to_owned() }
    }

    pub(crate) fn display(&self) -> String {
        match self {
            Self::Message(key) => tr(key).to_owned(),
            Self::File { key, name } => trf(key, &[("name", name)]),
            Self::Limit { max, count } => trf("{max} files max, {n} not added", &[("max", max), ("n", count)]),
            Self::Server(message) => message.strip_prefix("Files not sent: ").map_or_else(
                || message.clone(),
                |error| trf("Files not sent: {error}", &[("error", &error)]),
            ),
        }
    }
}

impl Tray {
    pub(super) fn is_empty(&self) -> bool {
        self.files.is_empty() && self.pastes.is_empty()
    }

    pub(super) fn has_pending(&self) -> bool {
        !self.is_empty() || self.is_reading() || self.note.is_some()
    }

    pub(super) fn is_reading(&self) -> bool {
        self.reading > 0 || self.picker_open
    }

    pub(super) fn clear_notice(&mut self) {
        self.note = None;
    }

    pub(super) fn restore_payload(
        &mut self,
        files: &[Upload],
        pastes: &[String],
        links: &[TextLink],
        text: &str,
        offset: usize,
    ) -> bool {
        if self.files.len() + self.reading + files.len() > MAX_FILES
            || self.pastes.len() + pastes.len() > MAX_PASTES
        {
            return false;
        }
        let keys = files
            .iter()
            .map(|upload| {
                let key = rand::random();
                self.files.push(File {
                    key,
                    upload: upload.clone(),
                    preview: None,
                });
                key
            })
            .chain(pastes.iter().map(|text| {
                let key = rand::random();
                self.pastes.push(Paste {
                    key,
                    text: text.clone(),
                });
                key
            }))
            .collect::<Vec<_>>();
        let byte_at = |at: usize| {
            let mut units = 0;
            for (byte, ch) in text.char_indices() {
                if units == at {
                    return Some(byte);
                }
                units += ch.len_utf16();
            }
            (units == at).then_some(text.len())
        };
        for link in links {
            if let (Some(start), Some(end), Some(key)) = (
                byte_at(link.start as usize),
                byte_at(link.end as usize),
                keys.get(link.at as usize),
            ) && start < end
            {
                self.link(offset + start..offset + end, *key);
            }
        }
        true
    }

    pub(super) fn clear_links(&mut self) {
        self.links.clear();
    }

    pub(super) fn edit_links(&mut self, start: usize, old_end: usize, new_end: usize) {
        self.links.retain_mut(|link| {
            link.range = shift_link(&link.range, start, old_end, new_end);
            !link.range.is_empty()
        });
    }

    pub(super) fn has_links(&self) -> bool {
        !self.links.is_empty()
    }

    fn link(&mut self, range: Range<usize>, key: u64) {
        self.links
            .retain(|link| range.end <= link.range.start || range.start >= link.range.end);
        if self.links.len() < MAX_LINKS {
            self.links.push(Link { range, key });
        }
    }

    fn attachment_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.files.iter().map(|file| file.key).chain(self.pastes.iter().map(|paste| paste.key))
    }

    pub(super) fn thumbnails(&self) -> Option<Vec<Option<String>>> {
        let previews = self.files.iter().map(|file| file.preview.as_deref());
        encode_thumbnails(previews)
    }

    pub(super) fn payload(
        &self,
        value: &str,
    ) -> (
        Option<Vec<Upload>>,
        Option<Vec<String>>,
        Option<Vec<TextLink>>,
    ) {
        let keys = self.attachment_keys().collect::<Vec<_>>();
        let lead = value.len() - value.trim_start().len();
        let end = value.trim_end().len();
        let links = self
            .links
            .iter()
            .filter_map(|link| {
                let at = keys.iter().position(|key| *key == link.key)?;
                let start_byte = link.range.start.max(lead);
                let end_byte = link.range.end.min(end);
                if start_byte >= end_byte {
                    return None;
                }
                Some(TextLink {
                    start: value.get(lead..start_byte)?.encode_utf16().count() as f64,
                    end: value.get(lead..end_byte)?.encode_utf16().count() as f64,
                    at: at as f64,
                })
            })
            .collect::<Vec<_>>();
        (
            (!self.files.is_empty()).then(|| self.files.iter().map(|f| f.upload.clone()).collect()),
            (!self.pastes.is_empty()).then(|| self.pastes.iter().map(|p| p.text.clone()).collect()),
            (!links.is_empty()).then_some(links),
        )
    }
}

fn shift_link(range: &Range<usize>, start: usize, old_end: usize, new_end: usize) -> Range<usize> {
    if range.end <= start {
        return range.clone();
    }
    if range.start >= old_end {
        return (range.start - old_end + new_end)..(range.end - old_end + new_end);
    }
    let left = if range.start < start { range.start } else { new_end };
    let right = if range.end > old_end { range.end - old_end + new_end } else { start };
    left..right
}

// IME commits can replace the whole document, so recover the edit using the caret.
pub(super) fn composer_change(before: &Rope, after: &Rope, caret: usize) -> (usize, usize, usize) {
    let mut old_end = before.len();
    let mut new_end = after.len();
    for (old, new) in before.chars_at(old_end).reversed().zip(after.chars_at(new_end).reversed()) {
        if old != new || new_end.saturating_sub(new.len_utf8()) < caret {
            break;
        }
        old_end -= old.len_utf8();
        new_end -= new.len_utf8();
    }
    let mut start = 0;
    for (old, new) in before.chars().zip(after.chars()) {
        if old != new || start >= old_end.min(new_end) {
            break;
        }
        start += new.len_utf8();
    }
    (start, old_end, new_end)
}

struct Selection {
    range: Range<usize>,
    text: String,
}

enum Source {
    Path(PathBuf),
    Image(Image),
    NamedImage(Arc<Image>, String),
}

impl Source {
    fn read(self, svg: &SvgRenderer) -> Result<File, AttachmentIssue> {
        let (upload, preview) = match self {
            Self::Path(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.is_empty() || name.encode_utf16().count() > 300 {
                    return Err(AttachmentIssue::Message("A file name is empty or too long"));
                }
                let extension = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let format = image_format(&extension);
                let limit = if format.is_some() {
                    24_000_000
                } else if extension == "pdf" {
                    20_000_000
                } else {
                    1_500_000
                };
                if !path.metadata().is_ok_and(|metadata| metadata.is_file()) {
                    return Err(AttachmentIssue::file("{name} is not a regular file", &name));
                }
                let mut bytes = Vec::new();
                std::fs::File::open(path)
                    .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
                    .map_err(|_| AttachmentIssue::file("{name} could not be read", &name))?;
                if bytes.len() as u64 > limit {
                    return Err(AttachmentIssue::file("{name} is too large", &name));
                }
                if let Some(format) = format {
                    Self::image(name, &Image::from_bytes(format, bytes), svg)?
                } else if extension == "pdf" {
                    if bytes.is_empty() {
                        return Err(AttachmentIssue::file("{name} is empty", &name));
                    }
                    (
                        Upload {
                            name,
                            kind: FileKind::Pdf,
                            mime: "application/pdf".into(),
                            data: encode_bytes(&bytes),
                        },
                        None,
                    )
                } else {
                    if bytes.iter().take(8192).any(|b| *b == 0) {
                        return Err(AttachmentIssue::file("{name} is not a text file", &name));
                    }
                    let data = String::from_utf8(bytes)
                        .map_err(|_| AttachmentIssue::file("{name} is not a UTF-8 text file", &name))?;
                    (
                        Upload {
                            name,
                            kind: FileKind::Text,
                            mime: "text/plain".into(),
                            data,
                        },
                        None,
                    )
                }
            }
            Self::Image(image) => {
                let name = format!("Pasted image.{}", image.format.extension());
                Self::image(name, &image, svg)?
            }
            Self::NamedImage(image, name) => Self::image(name, &image, svg)?,
        };
        Ok(File {
            key: rand::random(),
            upload,
            preview,
        })
    }

    fn image(
        mut name: String,
        image: &Image,
        svg: &SvgRenderer,
    ) -> Result<(Upload, Option<Arc<RenderImage>>), AttachmentIssue> {
        let converted = prepare_upload_image(image, svg)
            .ok_or_else(|| AttachmentIssue::file("{name} could not be decoded or resized", &name))?;
        if converted.is_some() {
            name = format!(
                "{}.png",
                name.rsplit_once('.')
                    .map_or(name.as_str(), |(stem, _)| stem)
            );
        }
        let image = converted.as_ref().unwrap_or(image);
        let preview =
            thumbnail(image, svg).ok_or_else(|| AttachmentIssue::file("{name} could not be decoded", &name))?;
        Ok((
            Upload {
                name,
                kind: FileKind::Image,
                mime: image.format.mime_type().into(),
                data: encode_bytes(&image.bytes),
            },
            Some(preview),
        ))
    }
}

pub(crate) fn image_format(extension: &str) -> Option<ImageFormat> {
    Some(match extension {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "ppm" | "pbm" | "pgm" => ImageFormat::Pnm,
        _ => return None,
    })
}

pub(crate) fn prepare_upload_image(image: &Image, svg: &SvgRenderer) -> Option<Option<Image>> {
    let raster = matches!(
        image.format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Webp
    );
    let small = (image.bytes.len() as u64) <= IMAGE_BYTES;
    // GIFs keep their frames; other pictures over 2000 px are scaled down, as on the web.
    if raster && small && image.format == ImageFormat::Gif {
        return Some(None);
    }
    let data = image.to_image_data(svg.clone()).ok()?;
    let size = data.size(0);
    let (width, height) = (
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
    );
    if raster && small && width.max(height) <= 2000 {
        return Some(None);
    }
    let mut source = data.as_bytes(0)?.to_vec();
    for pixel in source.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        if !raster {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
    let source = image::RgbaImage::from_raw(width, height, source)?;
    let longest_side = width.max(height);
    let mut longest = if raster {
        longest_side
    } else {
        longest_side.saturating_mul(2)
    }
    .min(2000);
    if longest == 0 || width == 0 || height == 0 {
        return None;
    }
    loop {
        use image::{
            ImageEncoder as _,
            codecs::png::PngEncoder,
            imageops::{FilterType, resize},
        };
        let factor = f64::from(longest) / f64::from(width.max(height));
        let (w, h) = (
            ((width as f64 * factor) as u32).max(1),
            ((height as f64 * factor) as u32).max(1),
        );
        let resized = resize(&source, w, h, FilterType::Triangle);
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(resized.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .ok()?;
        if (bytes.len() as u64) <= IMAGE_BYTES {
            return Some(Some(Image::from_bytes(ImageFormat::Png, bytes)));
        }
        longest = longest * 3 / 4;
    }
}

fn encode_thumbnails<'a>(
    previews: impl Iterator<Item = Option<&'a RenderImage>>,
) -> Option<Vec<Option<String>>> {
    let thumbs: Vec<_> = previews.map(|preview| preview.and_then(encode_thumbnail)).collect();
    thumbs.iter().any(Option::is_some).then_some(thumbs)
}

fn encode_thumbnail(preview: &RenderImage) -> Option<String> {
    use image::{ImageEncoder as _, codecs::png::PngEncoder};

    const PREFIX: &str = "data:image/png;base64,";
    let size = preview.size(0);
    let width = u32::try_from(size.width.0).ok()?;
    let height = u32::try_from(size.height.0).ok()?;
    let bytes = preview.as_bytes(0)?;
    let mut rgb = image::RgbImage::from_fn(width, height, |x, y| {
        let offset = ((y * width + x) * 4) as usize;
        image::Rgb([bytes[offset + 2], bytes[offset + 1], bytes[offset]])
    });
    let mut png = Vec::new();
    for attempt in 0..2 {
        PngEncoder::new(&mut png)
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .ok()?;
        if png.len().div_ceil(3) * 4 + PREFIX.len() <= 200_000 {
            return Some(format!("{PREFIX}{}", encode_bytes(&png)));
        }
        if attempt == 0 {
            rgb = image::imageops::thumbnail(&rgb, (width / 2).max(1), (height / 2).max(1));
            png.clear();
        }
    }
    None
}

fn thumbnail(image: &Image, svg: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let data = image.to_image_data(svg.clone()).ok()?;
    let size = data.size(0);
    let (width, height) = (
        usize::try_from(size.width.0).ok()?,
        usize::try_from(size.height.0).ok()?,
    );
    let scale = (560. / width as f64).min(240. / height as f64).min(1.);
    let (w, h) = (
        ((width as f64 * scale) as usize).max(1),
        ((height as f64 * scale) as usize).max(1),
    );
    let pixels = data.as_bytes(0)?;
    if pixels.len() < width * height * 4 {
        return None;
    }
    let rgb = image::RgbImage::from_fn(width as u32, height as u32, |x, y| {
        let at = (y as usize * width + x as usize) * 4;
        image::Rgb([pixels[at + 2], pixels[at + 1], pixels[at]])
    });
    // Area-averaged, so small text and thin lines stay legible in the chip.
    let small = image::imageops::thumbnail(&rgb, w as u32, h as u32);
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    ppm.extend_from_slice(small.as_raw());
    Image::from_bytes(ImageFormat::Pnm, ppm)
        .to_image_data(svg.clone())
        .ok()
}

fn decode_image(upload: &Upload, svg: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let format = match upload.mime.as_str() {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        _ => return None,
    };
    thumbnail(&Image::from_bytes(format, decode_base64(&upload.data)?), svg)
}

fn decode_base64(data: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(data.len() / 4 * 3);
    let mut buffer = 0_u16;
    let mut bits = 0;
    for byte in data.bytes() {
        let sextet = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        buffer = (buffer << 6) | u16::from(sextet);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

fn middle_cut(name: &str) -> String {
    let count = name.chars().count();
    if count <= 32 {
        return name.to_owned();
    }
    let head: String = name.chars().take(17).collect();
    let tail: String = name.chars().skip(count - 12).collect();
    format!("{head}…{tail}")
}

fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(if crate::i18n::pt_br() { '.' } else { ',' });
        }
        out.push(ch);
    }
    out
}

fn attachment_badge(index: usize) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .min_w(px(16.))
        .h(px(16.))
        .px(px(4.))
        .rounded(px(5.))
        .bg(gpui::rgb(ATTACHMENT_TINTS[index % ATTACHMENT_TINTS.len()]))
        .text_color(gpui::white())
        .text_size(px(11.))
        .line_height(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child((index + 1).to_string())
}

fn short_attachment_name(name: &str) -> String {
    if name.chars().count() <= 16 {
        name.to_owned()
    } else {
        let prefix: String = name.chars().take(15).collect();
        format!("{prefix}…")
    }
}

fn encode_bytes(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let a = group[0];
        let b = group.get(1).copied().unwrap_or(0);
        let c = group.get(2).copied().unwrap_or(0);
        encoded.push(ALPHABET[(a >> 2) as usize] as char);
        encoded.push(ALPHABET[((a & 3) << 4 | b >> 4) as usize] as char);
        encoded.push(if group.len() > 1 {
            ALPHABET[((b & 15) << 2 | c >> 6) as usize] as char
        } else {
            '='
        });
        encoded.push(if group.len() > 2 {
            ALPHABET[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    encoded
}

impl Desktop {
    fn composer_selection(&self, cx: &App) -> Option<Selection> {
        let editor = self.composer.read(cx);
        let range = editor.selected_range();
        if range.is_empty() {
            return None;
        }
        let selected = editor.selected_value();
        let text = selected.trim();
        if text.is_empty() {
            return None;
        }
        let start = range.end - selected.trim_start().len();
        Some(Selection {
            range: start..start + text.len(),
            text: text.into(),
        })
    }

    pub(super) fn handle_composer_paste(
        app: &WeakEntity<Self>,
        session: Option<&str>,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let sources = item
            .entries()
            .iter()
            .flat_map(|entry| match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    paths.paths().iter().cloned().map(Source::Path).collect()
                }
                ClipboardEntry::Image(image) => vec![Source::Image(image.clone())],
                ClipboardEntry::String(_) => Vec::new(),
            })
            .collect::<Vec<_>>();
        let paste = if sources.is_empty() {
            item.text().filter(|text| {
                text.len() >= 1_200 && text.encode_utf16().count() >= 1_200
                    || text.split('\n').take(20).count() >= 20
            })
        } else {
            None
        };
        if sources.is_empty() && paste.is_none() {
            return false;
        }
        let (app, session) = (app.clone(), session.map(str::to_owned));
        // The editor is still borrowed by the paste action.
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| {
                if !app.can_write() || app.store.current != session {
                    return;
                }
                let selection = app.composer_selection(cx);
                if let Some(text) = paste {
                    app.add_paste_chip(text, selection, cx);
                    app.warm_composer();
                    app.save_composer_draft(window, cx);
                } else if let Some(session) = app.store.current.clone() {
                    app.read_composer_files(session, sources, selection, window, cx);
                }
            });
        });
        true
    }

    /// "Send to chat": adds text to the tray as a paste chip and focuses the composer, like the web's `attachText`.
    pub(crate) fn attach_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.add_paste_chip(text, None, cx);
        self.warm_composer();
        self.save_composer_draft(window, cx);
        self.focus_composer(window, cx);
    }

    pub(crate) fn attach_transcript_quote(
        &mut self,
        quote: String,
        note: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_write() {
            return false;
        }
        self.add_paste_chip(quote, None, cx);
        let tray = &self.composer_ui.draft.tray;
        if tray.note.is_some() {
            return false;
        }
        if let Some(note) = note {
            let key = tray.pastes.last().expect("the quote was inserted").key;
            let text = self.composer.read(cx).value();
            let end = text.len();
            let separator = if text.ends_with(char::is_whitespace) || text.is_empty() {
                ""
            } else {
                "\n"
            };
            let start = end + separator.len();
            self.replace_composer_text(end..end, format!("{separator}{note}"), window, cx);
            let end = self.composer.read(cx).selected_range().end;
            let desktop = cx.weak_entity();
            // The insertion's edit event must update the old links before the new one is added.
            window.defer(cx, move |window, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    if start < end {
                        app.composer_ui.draft.tray.link(start..end, key);
                        app.save_composer_draft(window, cx);
                        cx.notify();
                    }
                });
            });
        }
        self.warm_composer();
        self.save_composer_draft(window, cx);
        self.focus_composer(window, cx);
        true
    }

    fn add_paste_chip(
        &mut self,
        text: String,
        selection: Option<Selection>,
        cx: &mut Context<Self>,
    ) {
        let tray = &mut self.composer_ui.draft.tray;
        tray.note = if tray.pastes.len() >= MAX_PASTES {
            Some(vec![AttachmentIssue::Message("20 pasted text attachments max")])
        } else if text.encode_utf16().count() > 2_000_000 {
            Some(vec![AttachmentIssue::Message("Pasted text is too large")])
        } else {
            let key = rand::random();
            tray.pastes.push(Paste { key, text });
            if let Some(selection) = selection {
                let end = selection.range.end;
                tray.link(selection.range, key);
                self.composer
                    .update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
            }
            None
        };
        cx.notify();
    }

    pub(super) fn pick_composer_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        let selection = self.composer_selection(cx);
        self.composer_ui.draft.tray.picker_open = true;
        self.composer_ui.draft.tray.note = None;
        cx.notify();
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr("Attach files").into()),
        });
        cx.spawn_in(window, async move |weak, cx| {
            let response = response.await;
            let _ = weak.update_in(cx, |app, window, cx| {
                app.composer_ui.draft_mut(&session).tray.picker_open = false;
                match response {
                    Ok(Ok(Some(paths))) => {
                        app.read_composer_files(
                            session,
                            paths.into_iter().map(Source::Path).collect(),
                            selection,
                            window,
                            cx,
                        );
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        if app.is_selected(&session) {
                            app.composer_ui.draft.tray.note =
                                Some(vec![AttachmentIssue::Message("Could not open the file picker")]);
                            cx.notify();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn recover_conversation_prompt(
        &mut self,
        text: String,
        attachments: Vec<crate::protocol::Attachment>,
        pastes: Vec<String>,
        links: Vec<TextLink>,
        resend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        if self.composer_ui.recovery.is_some() {
            return;
        }
        let svg = cx.svg_renderer();
        let load = cx.background_executor().spawn(async move {
            let count = attachments.len();
            let recovered = attachments
                .into_iter()
                .filter_map(|attachment| {
                    let path = crate::conversation::local_image_path(attachment.src.as_deref()?)?;
                    let mut file = Source::Path(path).read(&svg).ok()?;
                    file.upload.name = attachment.name;
                    Some(file)
                })
                .collect::<Vec<_>>();
            let lost = count - recovered.len();
            let thumbs = if resend && lost == 0 {
                encode_thumbnails(recovered.iter().map(|file| file.preview.as_deref()))
            } else {
                None
            };
            let files: Vec<_> = recovered.into_iter().map(|file| file.upload).collect();
            (files, lost, thumbs)
        });
        self.composer_ui.recovery = Some(cx.spawn_in(window, async move |app, cx| {
            let (files, lost, thumbs) = load.await;
            let _ = app.update_in(cx, |app, window, cx| {
                app.composer_ui.recovery = None;
                if !app.is_selected(&session) || !app.can_write() {
                    cx.notify();
                    return;
                }
                if resend
                    && lost == 0
                    && app.store.active.transcript.status == crate::protocol::Status::Idle
                {
                    let message = Self::recovered_prompt(session, text, files, pastes, links, thumbs);
                    app.send_recovered_message(message, window, cx);
                } else if app.restore_composer_payload(
                    &text,
                    &files,
                    &pastes,
                    if lost == 0 { &links } else { &[] },
                    window,
                    cx,
                ) && lost > 0
                {
                    app.store.notice = Some(if lost == 1 {
                        tr("A file could not be added back").into()
                    } else {
                        trf("{n} files could not be added back", &[("n", &lost)]).into()
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn attach_conversation_image(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_write() || self.store.current.is_none() {
            return false;
        }
        let tray = &mut self.composer_ui.draft.tray;
        if tray.files.len() + tray.reading >= MAX_FILES {
            tray.note = Some(vec![AttachmentIssue::Message("10 files max")]);
            cx.notify();
            return false;
        }
        self.attach_paths(vec![path], window, cx);
        true
    }

    pub(crate) fn attach_downloaded_image(
        &mut self,
        image: Arc<Image>,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return false;
        };
        self.attach_downloaded_image_to(session, image, label, window, cx)
    }

    /// Attaches to `session`'s draft, which may be parked when a download finishes after a switch.
    pub(crate) fn attach_downloaded_image_to(
        &mut self,
        session: String,
        image: Arc<Image>,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let tray = &mut self.composer_ui.draft_mut(&session).tray;
        if tray.files.len() + tray.reading >= MAX_FILES {
            tray.note = Some(vec![AttachmentIssue::Message("10 files max")]);
            cx.notify();
            return false;
        }
        let label: String = label
            .trim()
            .chars()
            .filter(|ch| !ch.is_control() && !matches!(ch, '/' | '\\'))
            .take(80)
            .collect();
        let extension = image.format.extension();
        let name = if label.is_empty() {
            format!("Image.{extension}")
        } else if label.ends_with(&format!(".{extension}")) {
            label
        } else {
            format!("{label}.{extension}")
        };
        let selection = if self.is_selected(&session) { self.composer_selection(cx) } else { None };
        self.read_composer_files(session, vec![Source::NamedImage(image, name)], selection, window, cx);
        true
    }

    pub(crate) fn prepare_browser_capture(
        bytes: Vec<u8>,
        id: u64,
        label: &str,
        svg: &SvgRenderer,
    ) -> Result<(Upload, Arc<RenderImage>), String> {
        let label: String = label.trim().chars()
            .filter(|ch| !ch.is_control() && !matches!(ch, '/' | '\\')).take(80).collect();
        let name = if label.is_empty() { format!("Capture {id}.png") } else { format!("{id} - {label}.png") };
        let image = Image::from_bytes(ImageFormat::Png, bytes);
        let (upload, preview) = Source::image(name, &image, svg).map_err(|issue| issue.display())?;
        preview.map(|preview| (upload, preview)).ok_or_else(|| tr("The screenshot could not be loaded.").into())
    }

    pub(crate) fn attach_browser_captures(
        &mut self,
        session: &str,
        images: impl ExactSizeIterator<Item = (Upload, Arc<RenderImage>)>,
        details: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if !self.can_write() || !self.store.roster.iter().any(|row| row.id == session) {
            return Err(tr("The captures could not be added to their session."));
        }
        let tray = &mut self.composer_ui.draft_mut(session).tray;
        if tray.files.len() + tray.reading + images.len() + 1 > MAX_FILES {
            return Err(tr("10 files max"));
        }
        tray.files.extend(images.map(|(upload, preview)| File { key: rand::random(), upload, preview: Some(preview) }));
        tray.files.push(File {
            key: rand::random(),
            upload: Upload { name: "Browser feedback.txt".into(), kind: FileKind::Text, mime: "text/plain".into(), data: details },
            preview: None,
        });
        tray.note = None;
        if self.is_selected(session) {
            self.panel_ui.browser_full = false;
            self.warm_composer();
            self.save_composer_draft(window, cx);
            self.focus_composer(window, cx);
        } else {
            let draft = self.composer_ui.draft_mut(session).clone();
            self.composer_ui.persistence.enqueue(session.to_owned(), draft, cx);
        }
        cx.notify();
        Ok(())
    }

    /// Behavior suite: drops the test images from the draft, then attaches `paths`.
    pub(crate) fn behave_reset_tray(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let tray = &mut self.composer_ui.draft.tray;
        let gone: Vec<u64> = tray
            .files
            .iter()
            .filter(|f| f.upload.name.starts_with("area-c-test"))
            .map(|f| f.key)
            .collect();
        tray.files.retain(|f| !gone.contains(&f.key));
        tray.links.retain(|link| !gone.contains(&link.key));
        tray.note = None;
        self.attach_paths(paths, window, cx);
        cx.notify();
    }

    /// Behavior suite: name, mime and payload size of each attached file.
    pub(crate) fn behave_tray(&self) -> Vec<(String, String, usize)> {
        let files = &self.composer_ui.draft.tray.files;
        files.iter().map(|f| (f.upload.name.clone(), f.upload.mime.clone(), f.upload.data.len())).collect()
    }

    /// Capture hooks: attach local files to a scratch draft, or open one in the viewer.
    pub(super) fn capture_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Resumes only a Claude session recorded under the scratch project folder (TARCSWEB_BEHAVE_SCRATCH_DIR).
        if let Ok(id) = std::env::var("TARCSWEB_GPUI_CAPTURE_RESUME")
            && !self.store.roster.iter().any(|session| session.id == id)
            && id.len() == 36
            && id.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-')
            && let Some(scratch) = std::env::var_os("TARCSWEB_BEHAVE_SCRATCH_DIR")
            && std::env::home_dir().is_some_and(|home| {
                let project = std::path::PathBuf::from(&scratch)
                    .to_string_lossy()
                    .replace('/', "-");
                home.join(".claude/projects")
                    .join(project)
                    .join(format!("{id}.jsonl"))
                    .is_file()
            })
        {
            self.request(crate::protocol::ClientMessage::Resume { id, widget: None });
            return;
        }
        if !self
            .store
            .selected()
            .is_some_and(|session| session.cwd.ends_with("/gpui-scratch"))
        {
            return;
        }
        if let Ok(paths) = std::env::var("TARCSWEB_GPUI_CAPTURE_ATTACH") {
            let paths = paths.split(',').filter(|p| !p.is_empty()).map(PathBuf::from);
            self.attach_paths(paths.collect(), window, cx);
        }
        if let Some(lines) = std::env::var("TARCSWEB_GPUI_CAPTURE_PASTE")
            .ok()
            .and_then(|lines| lines.parse::<usize>().ok())
        {
            let text = (1..=lines.clamp(1, 500)).map(|n| format!("Pasted line {n}\n")).collect();
            self.add_paste_chip(text, None, cx);
        }
        if let Ok(path) = std::env::var("TARCSWEB_GPUI_CAPTURE_VIEWER") {
            let label = PathBuf::from(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let desktop = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                crate::conversation::open_conversation_image(
                    path.into(),
                    label.into(),
                    desktop,
                    window,
                    cx,
                );
            });
        }
    }

    pub(crate) fn attach_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        self.read_composer_files(
            session,
            paths.into_iter().map(Source::Path).collect(),
            self.composer_selection(cx),
            window,
            cx,
        );
    }

    fn read_composer_files(
        &mut self,
        session: String,
        sources: Vec<Source>,
        selection: Option<Selection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        let tray = &mut self.composer_ui.draft_mut(&session).tray;
        let slots = MAX_FILES.saturating_sub(tray.files.len() + tray.reading);
        let reserved = sources.len().min(slots);
        if reserved == 0 {
            tray.note = Some(vec![AttachmentIssue::Message("10 files max")]);
            cx.notify();
            return;
        }
        tray.reading += reserved;
        tray.note = None;
        let svg = cx.svg_renderer();
        let load = cx.background_executor().spawn(async move {
            let mut files = Vec::new();
            let mut errors = Vec::new();
            for source in sources {
                if files.len() == reserved {
                    errors.push(AttachmentIssue::Message("10 files max"));
                    break;
                }
                match source.read(&svg) {
                    Ok(file) => files.push(file),
                    Err(error) => errors.push(error),
                }
            }
            (files, errors)
        });
        cx.spawn_in(window, async move |weak, cx| {
            let (files, errors) = load.await;
            let _ = weak.update_in(cx, |app, window, cx| {
                let active = app.is_selected(&session);
                let editor_text = active.then(|| app.composer.read(cx).value());
                let draft = app.composer_ui.draft_mut(&session);
                let text = editor_text.as_deref().unwrap_or(&draft.text);
                let selection =
                    selection.filter(|s| text.get(s.range.clone()) == Some(s.text.as_str()));
                let tray = &mut draft.tray;
                tray.reading = tray.reading.saturating_sub(reserved);
                if let Some(selection) = selection
                    && let Some(file) = files.first()
                {
                    let end = selection.range.end;
                    tray.link(selection.range, file.key);
                    if active {
                        app.composer
                            .update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
                    }
                }
                tray.files.extend(
                    files
                        .into_iter()
                        .take(MAX_FILES.saturating_sub(tray.files.len())),
                );
                tray.note = (!errors.is_empty()).then_some(errors);
                if active {
                    app.warm_composer();
                    app.save_composer_draft(window, cx);
                } else {
                    let snapshot = app.composer_ui.draft_mut(&session).clone();
                    app.composer_ui
                        .persistence
                        .enqueue(session.clone(), snapshot, cx);
                }
                if active && app.composer_ui.picker.is_closed() {
                    app.focus_composer(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn link_composer_attachment(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(selection) = self.composer_selection(cx) {
            let end = selection.range.end;
            self.composer_ui.draft.tray.link(selection.range, key);
            self.composer
                .update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
        } else {
            self.composer_ui.draft.tray.note =
                Some(vec![AttachmentIssue::Message("Select words in the message to link this attachment")]);
        }
        self.focus_composer(window, cx);
        self.save_composer_draft(window, cx);
        cx.notify();
    }

    pub(super) fn restore_attachment_previews(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        let files = self
            .composer_ui
            .draft
            .tray
            .files
            .iter()
            .filter(|f| f.preview.is_none() && f.upload.kind == FileKind::Image)
            .map(|f| (f.key, f.upload.clone()))
            .collect::<Vec<_>>();
        if files.is_empty() {
            return;
        }
        let svg = cx.svg_renderer();
        let decode = cx.background_executor().spawn(async move {
            files
                .into_iter()
                .filter_map(|(key, upload)| Some((key, decode_image(&upload, &svg)?)))
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |weak, cx| {
            let previews = decode.await;
            let _ = weak.update_in(cx, |app, _, cx| {
                let tray = &mut app.composer_ui.draft_mut(&session).tray;
                for (key, preview) in previews {
                    if let Some(file) = tray.files.iter_mut().find(|f| f.key == key) {
                        file.preview = Some(preview);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_paste_chip(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        let Some(paste) = self
            .composer_ui
            .draft
            .tray
            .pastes
            .iter()
            .find(|p| p.key == key)
        else {
            return;
        };
        let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(paste.text.clone()));
        let save_editor = editor.clone();
        let desktop = cx.weak_entity();
        let palette = self.palette;
        let save = move |window: &mut Window, cx: &mut App| {
            let value = save_editor.read(cx).value();
            let _ = desktop.update(cx, |app, cx| {
                let tray = &mut app.composer_ui.draft_mut(&session).tray;
                if value.encode_utf16().count() > 2_000_000 {
                    tray.note = Some(vec![AttachmentIssue::Message("Pasted text is too large")]);
                    cx.notify();
                    return;
                }
                if value.trim().is_empty() {
                    tray.pastes.retain(|p| p.key != key);
                    tray.links.retain(|l| l.key != key);
                } else if let Some(paste) = tray.pastes.iter_mut().find(|p| p.key == key) {
                    if paste.text == value.as_ref() {
                        return;
                    }
                    paste.text = value.to_string();
                }
                if app.is_selected(&session) {
                    app.save_composer_draft(window, cx);
                } else {
                    let snapshot = app.composer_ui.draft_mut(&session).clone();
                    app.composer_ui.persistence.enqueue(session.clone(), snapshot, cx);
                }
                cx.notify();
            });
        };
        let input = editor.clone();
        let overlay = FocusOverlay::new(
            tr("Edit pasted text"), palette, FocusMode::Editor, move |stage, _, _| {
                let font_size = stage.text_size.unwrap_or(px(27.));
                div()
                    .id("pasted-text-editor")
                    .size_full()
                    .capture_action(|action: &Enter, window, cx| {
                        if action.secondary {
                            cx.stop_propagation();
                            close_focus(window, cx);
                        }
                    })
                    .child(
                        Textarea::new(&editor)
                            .aria_label(tr("Pasted text"))
                            .appearance(false)
                            .size_full()
                            .text_size(font_size)
                            .line_height(font_size * 1.65),
                    )
            },
        )
        .on_close(save);
        open_focus(overlay, window, cx);
        window.defer(cx, move |window, cx| input.update(cx, |input, cx| {
            let end = input.text().len();
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        }));
    }

    fn remove_composer_attachment(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let tray = &mut self.composer_ui.draft.tray;
        tray.files.retain(|f| f.key != key);
        tray.pastes.retain(|p| p.key != key);
        tray.links.retain(|link| link.key != key);
        self.focus_composer(window, cx);
        self.save_composer_draft(window, cx);
        cx.notify();
    }

    fn inline_paste_chip(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let tray = &mut self.composer_ui.draft.tray;
        let Some(index) = tray.pastes.iter().position(|p| p.key == key) else {
            return;
        };
        let text = tray.pastes.remove(index).text;
        let at = tray
            .links
            .iter()
            .find(|link| link.key == key)
            .map(|link| link.range.end);
        tray.links.retain(|link| link.key != key);
        let range = at.map_or_else(|| self.composer.read(cx).selected_range(), |at| at..at);
        let text = if at.is_some() {
            format!("\n\n{text}")
        } else {
            text
        };
        self.replace_composer_text(range, text, window, cx);
        self.save_composer_draft(window, cx);
        cx.notify();
    }

    pub(super) fn inspect_composer_link(&mut self, cx: &mut Context<Self>) {
        let selection = self.composer.read(cx).selected_range();
        let link = selection
            .is_empty()
            .then(|| {
                self.composer_ui
                    .draft
                    .tray
                    .links
                    .iter()
                    .find(|link| link.range.contains(&selection.start))
                    .map(|link| link.range.clone())
            })
            .flatten();
        if link != self.composer_ui.link_clicked {
            self.composer_ui.link_clicked = link;
            cx.notify();
        }
    }

    pub(super) fn render_composer_link_marks(&self) -> Option<impl IntoElement> {
        let tray = &self.composer_ui.draft.tray;
        let mentions = self.composer_ui.mentions.clone();
        if tray.links.is_empty() && mentions.is_empty() {
            return None;
        }
        let keys = tray.attachment_keys().collect::<Vec<_>>();
        let marks = tray.links.iter().filter_map(|link| {
            let index = keys.iter().position(|key| *key == link.key)?;
            let tint: gpui::Hsla = gpui::rgb(ATTACHMENT_TINTS[index % ATTACHMENT_TINTS.len()]).into();
            Some((link.range.clone(), tint))
        }).collect::<Vec<_>>();
        let editor = self.composer.clone();
        let font = gpui::font(self.panel_ui.preferences.message_font());
        let size = px(16. * self.text_scale.multiplier());
        // The textarea exposes layout geometry but reserves range decorations for the code editor.
        Some(gpui::canvas(|_, _, _| (), move |_, _, window, cx| {
            let editor = editor.read(cx);
            let Some(visible) = editor.visible_row_range() else { return };
            let text = editor.text();
            let map = editor.display_map();
            let clip = editor.input_bounds();
            let display_row = |offset| {
                let point = text.offset_to_point(offset);
                map.buffer_pos_to_display_pos(BufferPoint::new(point.row, point.column)).row
            };
            let row_start = |row| {
                let point = map.display_pos_to_buffer_pos(DisplayPoint::new(row, 0));
                text.line_start_offset(point.line) + point.col
            };
            let blue = gpui::Hsla::from(gpui::rgb(0x3b78d6));
            let mention_marks = mentions.iter()
                .filter(|range| !marks.iter().any(|(link, _)| link.start < range.end && range.start < link.end))
                .map(|range| (range, blue, 0.13, 0.55));
            let link_marks = marks.iter().map(|(range, tint)| (range, *tint, 0.2, 0.6));
            for (range, tint, fill, underline) in mention_marks.chain(link_marks) {
                let start = range.start.max(text.line_start_offset(visible.start));
                let end = range.end.min(text.line_end_offset(visible.end.saturating_sub(1)));
                if start >= end {
                    continue;
                }
                let first = display_row(start);
                let last = display_row(end);
                for row in first..=last {
                    let from = start.max(row_start(row));
                    let next = if row == last { end } else { row_start(row + 1) };
                    let to = end.min(next).min(text.line_end_offset(text.offset_to_point(from).row));
                    if from >= to {
                        continue;
                    }
                    let Some(a) = editor.range_to_bounds(&(from..from)) else { continue };
                    if a.bottom() <= clip.top() || a.top() >= clip.bottom() {
                        continue;
                    }
                    let Some(b) = editor.range_to_bounds(&(to..to)) else { continue };
                    let right = if a.top() == b.top() {
                        b.left()
                    } else {
                        let fragment = text.slice(from..to).to_string();
                        a.left() + window.text_system().shape_line(
                            fragment.clone().into(), size, &[gpui::TextRun {
                                len: fragment.len(), font: font.clone(), color: tint,
                                background_color: None, underline: None, strikethrough: None,
                            }], None,
                        ).width
                    };
                    let (left, right) = (a.left().min(right), a.left().max(right));
                    let bounds = gpui::Bounds::from_corners(
                        gpui::point(left, a.top() + px(1.)),
                        gpui::point(right, a.bottom() - px(1.)),
                    ).intersect(&clip);
                    if bounds.size.width > px(0.) && bounds.size.height > px(1.5) {
                        window.paint_quad(gpui::quad(bounds, px(3.), tint.opacity(fill), px(0.), tint, gpui::BorderStyle::Solid));
                        window.paint_quad(gpui::fill(gpui::Bounds::from_corners(
                            gpui::point(bounds.left(), bounds.bottom() - px(1.5)),
                            bounds.bottom_right(),
                        ), tint.opacity(underline)));
                    }
                }
            }
        }).absolute().inset_0())
    }

    pub(super) fn dismiss_attachment_tools(&mut self, cx: &mut Context<Self>) -> bool {
        if self.composer_ui.attachment_tools_dismissed
            || (self.composer_ui.link_clicked.is_none() && self.composer_selection(cx).is_none())
        {
            return false;
        }
        self.composer_ui.attachment_tools_dismissed = true;
        self.composer_ui.selection_pending = None;
        self.composer_ui.link_clicked = None;
        cx.notify();
        true
    }

    pub(super) fn render_attachment_selection(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.composer.read(cx);
        let tools_focus = &self.composer_triggers.attachment_tools;
        if self.composer_ui.attachment_tools_dismissed
            || self.composer_ui.selecting_with_mouse
            || self.composer_ui.selection_pending.is_some()
            || (!editor.focus_handle(cx).is_focused(window)
                && !tools_focus.contains_focused(window, cx))
        {
            return None;
        }

        let tray = &self.composer_ui.draft.tray;
        let palette = self.palette;
        let button_style = gpui_component::button::ButtonCustomVariant::new(cx)
            .foreground(palette.on_fill)
            .hover(palette.on_fill.opacity(0.14))
            .active(palette.on_fill.opacity(0.14));
        let action = |id: gpui::ElementId| {
            Button::new(id).cursor_pointer()
                .small()
                .custom(button_style.clone())
                .h(px(24.))
                .pl(px(7.))
                .pr(px(8.))
                .rounded(px(6.))
                .text_size(px(13.))
                .cursor_pointer()
        };
        let label = || {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(7.))
                .pr(px(8.))
                .flex_none()
        };
        let separator = || {
            div()
                .w(px(1.))
                .h(px(14.))
                .mx(px(2.))
                .flex_none()
                .bg(palette.on_fill.opacity(0.22))
        };
        let items = tray
            .files
            .iter()
            .map(|file| (file.key, file.upload.name.as_str(), file.preview.as_ref()))
            .chain(tray.pastes.iter().map(|paste| {
                let text = paste.text.trim().lines().next().unwrap_or_default();
                let name = text.strip_prefix('>').unwrap_or(text).trim_start();
                (
                    paste.key,
                    if name.is_empty() { "Pasted text" } else { name },
                    None,
                )
            }));
        let mut tools = div()
            .id("composer-attachment-tools")
            .track_focus(tools_focus)
            .occlude()
            .max_w(window.viewport_size().width - px(16.))
            .h(px(30.))
            .px(px(3.))
            .flex()
            .items_center()
            .rounded(px(9.))
            .bg(palette.fill)
            .text_color(palette.on_fill)
            .text_size(px(13.))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(8.), gpui::black().opacity(0.55))
                    .blur_radius(px(20.))
                    .spread_radius(px(-10.)),
            ]);

        let start = if let Some(range) = self.composer_ui.link_clicked.as_ref()
            && let Some(link) = tray.links.iter().find(|link| &link.range == range)
            && let Some((index, (_, name, _))) = items
                .clone()
                .enumerate()
                .find(|(_, (key, _, _))| *key == link.key)
            && editor.selected_range().is_empty()
        {
            let start = range.start;
            let range = range.clone();
            tools = tools
                .role(gpui::Role::Dialog)
                .aria_label(tr("Linked text"))
                .child(
                    label()
                        .child(tr("Linked to"))
                        .child(attachment_badge(index))
                        .child(short_attachment_name(name)),
                )
                .child(separator())
                .child(
                    action("remove-text-link".into())
                        .label(tr("Remove link"))
                        .accessibility_label(trf("Remove text link to {name}", &[("name", &name)]))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.composer_ui
                                .draft
                                .tray
                                .links
                                .retain(|link| link.range != range);
                            app.composer_ui.link_clicked = None;
                            app.save_composer_draft(window, cx);
                            app.focus_composer(window, cx);
                            cx.notify();
                        })),
                );
            start
        } else {
            let selection = self.composer_selection(cx)?;
            tools = tools
                .role(gpui::Role::Toolbar)
                .aria_label(tr("Selected text"))
                .when(!tray.is_empty(), |tools| {
                    tools
                        .child(
                            label()
                                .text_color(palette.on_fill.opacity(0.75))
                                .child(tr("Link to")),
                        )
                        .child(
                            div()
                                .id("composer-link-picks")
                                .role(gpui::Role::Group)
                                .aria_label(tr("Link to"))
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .overflow_x_scroll()
                                .children(items.enumerate().map(
                                    |(index, (key, name, preview))| {
                                        action(("select-attachment", index).into())
                                            .pl(px(4.))
                                            .pr(px(6.))
                                            .accessibility_label(trf(
                                                "Link to attachment {n}, {name}",
                                                &[("n", &(index + 1)), ("name", &name)],
                                            ))
                                            .tooltip(trf(
                                                "Link the selection to attachment {n}: {name}",
                                                &[("n", &(index + 1)), ("name", &name)],
                                            ))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(attachment_badge(index))
                                                    .child(if let Some(preview) = preview {
                                                        let size = preview.size(0);
                                                        let width = 20. * size.width.0 as f32
                                                            / size.height.0.max(1) as f32;
                                                        img(preview.clone())
                                                            .w(px(width.min(36.)))
                                                            .h(px(20.))
                                                            .rounded(px(4.))
                                                            .object_fit(ObjectFit::Cover)
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .max_w(px(120.))
                                                            .truncate()
                                                            .child(short_attachment_name(name))
                                                            .into_any_element()
                                                    }),
                                            )
                                            .on_click(cx.listener(move |app, _, window, cx| {
                                                app.link_composer_attachment(key, window, cx)
                                            }))
                                    },
                                )),
                        )
                        .child(separator())
                })
                .child(
                    action("move-selected-text".into())
                        .label(tr("Move to attachment"))
                        .tooltip(tr("Take the selected text out of the message and attach it instead"))
                        .on_click(cx.listener(|app, _, window, cx| {
                            if let Some(selection) = app.composer_selection(cx)
                                && app.composer_ui.draft.tray.pastes.len() < MAX_PASTES
                                && selection.text.encode_utf16().count() <= 2_000_000
                            {
                                app.replace_composer_text(
                                    selection.range,
                                    String::new(),
                                    window,
                                    cx,
                                );
                                app.add_paste_chip(selection.text, None, cx);
                                app.save_composer_draft(window, cx);
                            }
                        })),
                );
            selection.range.start
        };
        let text = editor.range_to_bounds(&(start..start))?;
        let field = editor.input_bounds();
        let position = gpui::point(text.left(), text.top().max(field.top()) - px(38.));
        Some(
            div()
                .absolute()
                .child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(position)
                            .snap_to_window_with_margin(px(8.))
                            .child(tools),
                    )
                    .with_priority(if self.composer_focus_layered() { super::focus::PANEL_LAYER + 2 } else { 2 }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_attachment_tray(&self, focus_viewport: Option<gpui::Pixels>, cx: &Context<Self>) -> Option<AnyElement> {
        let Draft { tray, skills, .. } = &self.composer_ui.draft;
        if tray.is_empty() && skills.is_empty() {
            return None;
        }
        let palette = self.palette;
        let mut chips = div().flex().flex_wrap().items_center().gap(px(6.));
        for (index, skill) in skills.iter().enumerate() {
            chips = chips.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .pl(px(8.))
                    .rounded(px(8.))
                    .bg(palette.soft)
                    .child(skill.name.clone())
                    .child(
                        Button::new(("remove-skill", index)).cursor_pointer()
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .accessibility_label(trf("Remove skill {name}", &[("name", &skill.name)]))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if index < app.composer_ui.draft.skills.len() {
                                    app.composer_ui.draft.skills.remove(index);
                                    app.save_composer_draft(window, cx);
                                }
                                app.focus_composer(window, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        let dark = !matches!(palette.appearance, crate::theme::Appearance::Light);
        let entries = tray
            .files
            .iter()
            .map(|f| (f.key, Some(f)))
            .chain(tray.pastes.iter().map(|p| (p.key, None)));
        for (index, (key, file)) in entries.enumerate() {
            let num = index + 1;
            let tint: gpui::Hsla = gpui::rgb(ATTACHMENT_TINTS[index % ATTACHMENT_TINTS.len()]).into();
            let linked = tray.links.iter().any(|link| link.key == key);
            let badge = attachment_badge(index);
            let chip = div()
                .id(("attachment-chip", key))
                .relative()
                .flex()
                .items_center()
                .rounded(px(8.))
                .bg(if linked { tint.opacity(0.18) } else { palette.soft });
            let remove = move |name: &str, on_image: bool| {
                let button = Button::new(("remove-attachment", key)).cursor_pointer()
                    .small()
                    .size(px(20.))
                    .rounded(px(5.))
                    .icon(IconName::Close)
                    .accessibility_label(trf("Remove {name}", &[("name", &name)]))
                    .tooltip(tr("Remove"))
                    .custom(if on_image {
                        // Stays light over the photo, so its icon stays dark.
                        gpui_component::button::ButtonCustomVariant::new(cx)
                            .foreground(if dark { gpui::rgb(0x2b2a27).into() } else { palette.muted })
                            .hover(if dark { gpui::white() } else { palette.hover })
                            .active(if dark { gpui::white() } else { palette.hover })
                    } else {
                        gpui_component::button::ButtonCustomVariant::new(cx)
                            .foreground(palette.muted)
                            .hover(palette.hover)
                            .active(palette.hover)
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.remove_composer_attachment(key, window, cx);
                    }));
                div()
                    .flex_none()
                    .rounded(px(5.))
                    .when(on_image, |wrap| {
                        wrap.absolute()
                            .top(px(4.))
                            .right(px(4.))
                            .bg(gpui::white().opacity(0.92))
                            .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), palette.line).spread_radius(px(1.))])
                    })
                    .child(button)
            };
            let element = match file {
                Some(File { upload, preview: Some(preview), .. }) => {
                    let name = upload.name.clone();
                    let preview = preview.clone();
                    let size = preview.size(0);
                    let h = focus_viewport.map_or(px(54.), |height| (height * 0.12).min(px(96.)));
                    let max_width = if focus_viewport.is_some() { 180. } else { 160. };
                    let w = (f32::from(h) * size.width.0 as f32 / size.height.0.max(1) as f32)
                        .clamp(64., max_width);
                    chip.p(px(3.))
                        .tooltip({
                            let name = trf("Attachment {n}: {name}", &[("n", &num), ("name", &name)]);
                            move |window, cx| gpui_component::tooltip::Tooltip::new(name.clone()).build(window, cx)
                        })
                        .child(
                            div()
                                .id(("draw-attachment", key))
                                .role(gpui::Role::Button)
                                .aria_label(trf("Draw on {name}", &[("name", &name)]))
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .tooltip(|window, cx| {
                                    gpui_component::tooltip::Tooltip::new(tr("Draw on this image")).build(window, cx)
                                })
                                .rounded(px(6.))
                                .focus_visible(|style| style.border_2().border_color(palette.accent))
                                .child(
                                    img(preview)
                                        .w(px(w))
                                        .h(h)
                                        .rounded(px(6.))
                                        .object_fit(ObjectFit::Cover),
                                )
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.open_annotator(key, window, cx);
                                })),
                        )
                        .child(badge.absolute().top(px(6.)).left(px(6.)).shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(0.), palette.surface).spread_radius(px(1.5)),
                        ]))
                        .child(remove(&name, true))
                }
                Some(file) => {
                    let kind = match file.upload.kind {
                        FileKind::Image => tr("Image"),
                        FileKind::Pdf => "PDF",
                        _ => tr("Text"),
                    };
                    let name = file.upload.name.as_str();
                    chip.h(px(30.))
                        .pl(px(10.))
                        .pr(px(6.))
                        .gap(px(6.))
                        .max_w(px(260.))
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .tooltip({
                            let name = trf("Attachment {n}: {name}", &[("n", &num), ("name", &name)]);
                            move |window, cx| gpui_component::tooltip::Tooltip::new(name.clone()).build(window, cx)
                        })
                        .child(badge)
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(8.))
                                .min_w_0()
                                .child(div().min_w_0().truncate().child(
                                    middle_cut(name),
                                ))
                                .child(div().flex_none().text_color(palette.muted).child(kind)),
                        )
                        .child(remove(name, false))
                }
                None => {
                    let Some(paste) = tray.pastes.iter().find(|p| p.key == key) else {
                        continue;
                    };
                    let lines = paste.text.split('\n').count();
                    chip.h(px(30.))
                        .pl(px(10.))
                        .pr(px(6.))
                        .gap(px(8.))
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .role(gpui::Role::Button)
                        .aria_label(trf("Attachment {n}: pasted text, {lines} lines", &[("n", &num), ("lines", &lines)]))
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .hover(|style| style.bg(palette.hover))
                        .focus_visible(|style| style.border_2().border_color(palette.accent))
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(tr("Edit the pasted text")).build(window, cx)
                        })
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.edit_paste_chip(key, window, cx)
                        }))
                        .child(badge)
                        .child(tr("Pasted text"))
                        .child(div().text_color(palette.muted).child(trf(
                            "{lines} lines · {chars} chars",
                            &[("lines", &lines), ("chars", &group_thousands(paste.text.encode_utf16().count()))],
                        )))
                        .child(
                            Button::new(("inline-paste", key)).cursor_pointer()
                                .small()
                                .ghost()
                                .h(px(22.))
                                .px(px(7.))
                                .text_color(palette.muted)
                                .accessibility_label(tr("Put in message"))
                                .child(div()
                                    .text_size(self.text_scale.reading_size(TypeRole::Meta))
                                    .child(tr("Put in message")))
                                .tooltip(tr("Put the text in the message, where you pasted it"))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    cx.stop_propagation();
                                    app.inline_paste_chip(key, window, cx)
                                })),
                        )
                        .child(remove(tr("pasted text"), false))
                }
            };
            chips = chips.child(element);
        }
        Some(
            div()
                .id("composer-attachment-tray")
                .max_h(focus_viewport.map_or(px(152.), |height| (height * 0.16).min(px(144.))))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pt(px(2.))
                .child(chips)
                .into_any_element(),
        )
    }

    pub(super) fn render_attachment_status(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let tray = &self.composer_ui.draft.tray;
        let p = self.palette;
        let message = tray.note.as_ref().map(|issues| issues.iter().map(AttachmentIssue::display).collect::<Vec<_>>().join(". ")).or_else(|| tray.is_reading().then(|| tr("Reading attachments…").into()))?;
        Some(
            div()
                .id("composer-attachment-status")
                .role(gpui::Role::Status)
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(10.))
                .pr(px(4.))
                .py(px(4.))
                .rounded(px(8.))
                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                .text_color(p.ink)
                .bg(if tray.note.is_some() {
                    p.appearance.color("--redT").unwrap_or(p.soft)
                } else {
                    p.soft
                })
                .child(div().flex_1().min_w_0().child(message))
                .when(tray.note.is_some(), |note| {
                    note.child(
                        Button::new("dismiss-attachment-note")
                            .cursor_pointer()
                            .ghost()
                            .xsmall()
                            .size(px(22.))
                            .rounded(px(5.))
                            .icon(IconName::Close)
                            .accessibility_label(tr("Dismiss"))
                            .tooltip(tr("Dismiss"))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.composer_ui.draft.tray.note = None;
                                app.focus_composer(window, cx);
                                cx.notify();
                            })),
                    )
                }),
        )
    }
}
