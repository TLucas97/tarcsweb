use crate::conversation::images::ConversationImage;
use image::RgbaImage;
use pdfium_render::prelude::*;
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, mpsc},
};

pub(super) const SIDE: i32 = 512;
pub(super) const MATCH_LIMIT: usize = 1000;
const TEXT_SCALE: i32 = 10_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) struct Tile {
    pub page: usize,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
}

impl Tile {
    pub fn size(self) -> (i32, i32) {
        (
            (self.width - self.x).min(SIDE),
            (self.height - self.y).min(SIDE),
        )
    }
}

pub(super) type Rect = [f32; 4];
pub(super) type TextPoint = (usize, usize);

pub(super) struct Match {
    pub page: usize,
    pub boxes: Vec<Rect>,
}

pub(super) enum Request {
    Open(ConversationImage, async_channel::Sender<Event>),
    Tile(Tile),
    Text(usize),
    Search(String),
    Copy(TextPoint, TextPoint),
    Close,
}

pub(super) enum Event {
    Unavailable,
    Failed(&'static str),
    Opened(Vec<(f32, f32)>),
    Tile(Tile, RgbaImage),
    Text(usize, Vec<Option<Rect>>),
    Matches(Vec<Match>),
    Copied(String),
}

static WORKER: LazyLock<Option<mpsc::Sender<(usize, Request)>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pdfium".into())
        .spawn(move || run(rx))
        .ok()?;
    Some(tx)
});

pub(super) fn send(id: usize, request: Request) -> bool {
    WORKER
        .as_ref()
        .is_some_and(|tx| tx.send((id, request)).is_ok())
}

fn bind() -> Option<Pdfium> {
    let (member, platform) = if cfg!(windows) {
        ("bin/pdfium.dll", "win")
    } else if cfg!(target_os = "macos") {
        ("lib/libpdfium.dylib", "mac")
    } else {
        ("lib/libpdfium.so", "linux")
    };
    let library = Path::new(member).file_name()?;
    let override_path = std::env::var_os("TARCSWEB_PDFIUM").map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    let bundled = if cfg!(target_os = "macos") {
        dir.map(|dir| dir.join("../Frameworks").join(library))
    } else {
        dir.map(|dir| dir.join("pdfium").join(library))
    };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let cached = crate::conversation::images::cache_home().map(|dir| {
        dir.join("tarcsweb/pdfium/160.0.8179.0")
            .join(format!("{platform}-{arch}"))
            .join(member)
    });
    let legacy = cfg!(target_os = "linux").then(std::env::home_dir).flatten()
        .map(|home| home.join(".local/share/tarcsweb/pdfium/libpdfium.so"));
    let bindings = [
        override_path,
        dir.map(|dir| dir.join(library)),
        dir.map(|dir| dir.join("lib").join(library)),
        bundled,
        cached,
        legacy,
    ]
        .into_iter()
        .flatten()
        .find_map(|path| Pdfium::bind_to_library(path).ok())?;
    // SAFETY: The worker owns the binding and initializes it before use.
    unsafe { bindings.FPDF_InitLibrary() };
    Some(Pdfium::new(bindings))
}

fn run(rx: mpsc::Receiver<(usize, Request)>) {
    let pdfium = bind();
    let mut documents = HashMap::new();
    for (id, request) in rx {
        match request {
            Request::Open(input, tx) => {
                let Some(pdfium) = &pdfium else {
                    let _ = tx.try_send(Event::Unavailable);
                    continue;
                };
                // Keep signed server URLs on the server's validated file route.
                let result = match input {
                    ConversationImage::Local(path) => pdfium.load_pdf_from_file(&path, None),
                    ConversationImage::Remote(url) => {
                        let Some(bytes) = read_signed_pdf(&url) else {
                            let _ = tx.try_send(Event::Unavailable);
                            continue;
                        };
                        pdfium.load_pdf_from_byte_vec(bytes, None)
                    }
                };
                match result.and_then(|doc| {
                    let sizes = doc.pages().page_sizes()?;
                    Ok((doc, sizes))
                }) {
                    Ok((doc, sizes)) if !sizes.is_empty() => {
                        let sizes = sizes
                            .iter()
                            .map(|r| (r.width().value.max(1.), r.height().value.max(1.)))
                            .collect();
                        if tx.try_send(Event::Opened(sizes)).is_ok() {
                            documents.insert(id, (doc, tx));
                        }
                    }
                    Err(PdfiumError::PdfiumLibraryInternalError(
                        PdfiumInternalError::PasswordError,
                    )) => {
                        let _ = tx.try_send(Event::Failed("This PDF needs a password."));
                    }
                    _ => {
                        let _ = tx.try_send(Event::Failed("Could not open the PDF."));
                    }
                }
            }
            Request::Close => {
                documents.remove(&id);
            }
            request => {
                if let Some((doc, tx)) = documents.get(&id) {
                    let event = match request {
                        Request::Tile(tile) => {
                            render(doc, tile).map(|image| Event::Tile(tile, image))
                        }
                        Request::Text(page) => Ok(Event::Text(page, glyphs(doc, page))),
                        Request::Search(query) => Ok(Event::Matches(search(doc, &query))),
                        Request::Copy(first, last) => Ok(Event::Copied(copy(doc, first, last))),
                        Request::Open(..) | Request::Close => unreachable!(),
                    };
                    let _ = tx.try_send(event.unwrap_or(Event::Failed("Could not open the PDF.")));
                }
            }
        }
    }
}

fn render(doc: &PdfDocument<'_>, tile: Tile) -> Result<RgbaImage, PdfiumError> {
    let page = doc.pages().get(tile.page as PdfPageIndex)?;
    let (width, height) = tile.size();
    let mut bitmap = PdfBitmap::empty(width, height, PdfBitmapFormat::BGRA)?;
    page.render_into_bitmap_with_config(
        &mut bitmap,
        &PdfRenderConfig::new()
            .set_fixed_size(tile.width, tile.height)
            .set_origin(-tile.x, -tile.y)
            .set_reverse_byte_order(false)
            .set_clear_color(PdfColor::WHITE),
    )?;
    // GPUI's texture atlas consumes BGRA, including for image::Frame.
    RgbaImage::from_raw(width as u32, height as u32, bitmap.as_raw_bytes()).ok_or(
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::Unknown),
    )
}

fn read_signed_pdf(url: &str) -> Option<Vec<u8>> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--noproxy",
            "*",
            "--fail",
            "--silent",
            "--globoff",
            "--max-time",
            "15",
            "--connect-timeout",
            "4",
            "--proto",
            "=http",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_BYTES {
        let _ = child.kill();
    }
    let success = child.wait().ok()?.success();
    (success && read.is_ok() && bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

fn device_rect(page: &PdfPage<'_>, rect: PdfRect) -> Option<Rect> {
    let config = PdfRenderConfig::new().set_fixed_size(TEXT_SCALE, TEXT_SCALE);
    // PDFium applies the crop box and intrinsic page rotation to both coordinates.
    let (x0, y0) = page
        .points_to_pixels(rect.left(), rect.top(), &config)
        .ok()?;
    let (x1, y1) = page
        .points_to_pixels(rect.right(), rect.bottom(), &config)
        .ok()?;
    (x0 != x1 && y0 != y1).then(|| {
        [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)].map(|v| v as f32 / TEXT_SCALE as f32)
    })
}

fn glyphs(doc: &PdfDocument<'_>, index: usize) -> Vec<Option<Rect>> {
    let Ok(mut page) = doc.pages().get(index as PdfPageIndex) else {
        return Vec::new();
    };
    let bounds = upright_text(&mut page, |text| {
        text.chars()
            .iter()
            .map(|ch| match ch.unicode_char()? {
                '\r' | '\n' | '\0' => None,
                _ => ch.loose_bounds().ok(),
            })
            .collect::<Vec<_>>()
    });
    bounds
        .into_iter()
        .map(|rect| device_rect(&page, rect?))
        .collect()
}

fn upright_text<T: Default>(page: &mut PdfPage<'_>, read: impl FnOnce(PdfPageText<'_>) -> T) -> T {
    let rotation = page.rotation().unwrap_or(PdfPageRenderRotation::None);
    // Extract in the page's original orientation, then restore the display transform.
    if rotation != PdfPageRenderRotation::None {
        page.set_rotation(PdfPageRenderRotation::None);
    }
    let result = page.text().map(read).unwrap_or_default();
    if rotation != PdfPageRenderRotation::None {
        page.set_rotation(rotation);
    }
    result
}

fn search(doc: &PdfDocument<'_>, query: &str) -> Vec<Match> {
    let mut matches = Vec::new();
    for (index, page) in doc.pages().iter().enumerate() {
        let Ok(text) = page.text() else { continue };
        let Ok(search) = text.search(query, &PdfSearchOptions::new()) else {
            continue;
        };
        while let Some(result) = search.find_next() {
            let boxes = result
                .iter()
                .filter_map(|segment| device_rect(&page, segment.bounds()))
                .collect();
            matches.push(Match { page: index, boxes });
            if matches.len() == MATCH_LIMIT {
                return matches;
            }
        }
    }
    matches
}

fn copy(doc: &PdfDocument<'_>, first: TextPoint, last: TextPoint) -> String {
    let mut pages = Vec::new();
    for index in first.0..=last.0 {
        let Ok(mut page) = doc.pages().get(index as PdfPageIndex) else {
            continue;
        };
        let snippet: String = upright_text(&mut page, |text| {
            let start = if index == first.0 { first.1 } else { 0 };
            let end = if index == last.0 {
                last.1 + 1
            } else {
                text.len() as usize
            };
            text.chars()
                .iter()
                .skip(start)
                .take(end.saturating_sub(start))
                .filter_map(|ch| ch.unicode_char())
                .filter(|ch| !matches!(ch, '\r' | '\0'))
                .collect()
        });
        pages.push(snippet);
    }
    pages.join("\n")
}
