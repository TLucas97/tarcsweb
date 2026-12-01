#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(super) fn reclaim(cx: &gpui::App) {
    use std::{
        cell::Cell,
        ffi::c_int,
        sync::Once,
        time::{Duration, Instant},
    };

    unsafe extern "C" {
        fn mallopt(parameter: c_int, value: c_int) -> c_int;
        fn malloc_trim(pad: usize) -> c_int;
    }
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        const M_TRIM_THRESHOLD: c_int = -1;
        const M_MMAP_THRESHOLD: c_int = -3;
        const M_ARENA_MAX: c_int = -8;
        // glibc keeps freed row-layout buffers in arenas unless larger allocations use mmap.
        unsafe {
            mallopt(M_ARENA_MAX, 2);
            mallopt(M_MMAP_THRESHOLD, 16 * 1024);
            mallopt(M_TRIM_THRESHOLD, 64 * 1024);
        }
    });
    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    let now = Instant::now();
    if LAST.with(|last| {
        if last
            .get()
            .is_some_and(|at| now.duration_since(at) < Duration::from_millis(500))
        {
            return false;
        }
        last.set(Some(now));
        true
    }) {
        cx.background_executor()
            .spawn(async {
                // glibc synchronizes arena access. Run reclamation off the UI thread.
                unsafe { malloc_trim(0) };
            })
            .detach();
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(super) fn reclaim(_: &gpui::App) {}
