mod api;
use api::{Poll, Request, Sample, Seek, Video};
use std::ffi::{CStr, c_char};

#[cfg(target_os = "linux")]
include!("gstreamer.rs");
#[cfg(any(windows, target_os = "macos"))]
mod native;
#[cfg(any(windows, target_os = "macos"))]
use native::Pipeline;

impl Video {
    fn request(&self, mode: Poll) -> Option<Request> {
        let mut req = std::mem::MaybeUninit::uninit();
        // SAFETY: The caller fills the entire request on a successful read.
        (self.poll)(self.context, mode, req.as_mut_ptr()).then(|| unsafe { req.assume_init() })
    }

    fn closed(&self) -> bool {
        (self.poll)(self.context, Poll::Closed, std::ptr::null_mut())
    }

    fn empty(&self) -> bool {
        (self.poll)(self.context, Poll::Empty, std::ptr::null_mut())
    }
}

#[unsafe(no_mangle)]
extern "C" fn tarcs_abi() -> u64 {
    std::panic::catch_unwind(|| api::ABI).unwrap_or(0)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn tarcs_video_v1(
    uri: *const c_char,
    client: &Video,
    still: bool,
    pts: u64,
) -> bool {
    std::panic::catch_unwind(|| {
        // SAFETY: The host keeps the URI and callbacks alive until this worker returns.
        let Ok(uri) = unsafe { CStr::from_ptr(uri) }.to_str() else {
            return false;
        };
        Pipeline::run(uri, client, still, pts).is_ok()
    })
    .unwrap_or(false)
}
