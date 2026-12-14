//! The platform decoder lives in a plugin loaded on the first video request.

use std::sync::atomic::{AtomicU64, Ordering};

static PRESENTED: AtomicU64 = AtomicU64::new(0);
static MEDIA: std::sync::OnceLock<Option<libloading::Library>> = std::sync::OnceLock::new();

pub(crate) fn frames_presented() -> u64 {
    PRESENTED.load(Ordering::Relaxed)
}

pub(crate) fn backend_name() -> &'static str {
    if MEDIA.get().is_none_or(Option::is_none) {
        return "none";
    }
    match std::env::consts::OS {
        "linux" => "gstreamer",
        "windows" => "media-foundation",
        "macos" => "avfoundation",
        _ => "none",
    }
}

pub(super) mod api;
mod engine;

pub(super) fn library() -> Option<&'static libloading::Library> {
    MEDIA
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?;
            let name = libloading::library_filename("tarcsweb_media");
            let paths = [
                #[cfg(target_os = "macos")]
                dir.join("../Frameworks").join(&name),
                dir.join(name),
            ];
            paths.into_iter().find_map(|path| {
                // SAFETY: Only load the app's bundled plugin and keep it alive for all callbacks.
                let library = unsafe { libloading::Library::new(&path) }.ok()?;
                // SAFETY: The plugin exposes this fixed signature across ABI revisions.
                let actual = unsafe {
                    library.get::<unsafe extern "C" fn() -> u64>(b"tarcs_abi").ok().map(|abi| abi())
                };
                if actual != Some(api::ABI) {
                    eprintln!(
                        "Media plugin ABI mismatch at {} (expected {}, got {actual:?}). Reinstall the matching plugin.",
                        path.display(), api::ABI
                    );
                    return None;
                }
                Some(library)
            })
        })
        .as_ref()
}
mod player;
mod stats;
#[cfg(target_os = "linux")]
pub(crate) use player::open_recording;
pub(crate) use player::{FullActions, Player, ReviewMark, Thumbnail, open_dev};
