// Link only the entry points used by cef-rs. Keep the library loaded through subprocess exit.
use cef::sys::*;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    sync::OnceLock,
};

macro_rules! entry_points {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)+) => {
        struct Api {
            $($name: unsafe extern "C" fn($($ty),*) -> $ret,)+
        }
        static API: OnceLock<Api> = OnceLock::new();

        pub(super) fn load(path: &Path) -> bool {
            let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else { return false };
            // Each function's signature is checked against the pinned bindings below.
            unsafe {
                let handle = libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                if handle.is_null() { return false }
                let api = Api {
                    $($name: {
                        let symbol = libc::dlsym(handle, concat!(stringify!($name), "\0").as_ptr().cast());
                        if symbol.is_null() { return false }
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($ty),*) -> $ret>(symbol)
                    },)+
                };
                let hash = (api.cef_api_hash)(CEF_API_VERSION_LAST, 0);
                // Linux CEF_API_HASH_15800 from include/cef_api_versions.h.
                if hash.is_null() || CStr::from_ptr(hash) != c"8897ebe542a667ae7611766e9f5be0d6d3d4d471" {
                    return false;
                }
                API.set(api).is_ok()
            }
        }

        $(
            const _: unsafe extern "C" fn($($ty),*) -> $ret = cef::sys::$name;
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $name($($arg: $ty),*) -> $ret {
                unsafe { (API.get().unwrap().$name)($($arg),*) }
            }
        )+
    };
}

entry_points! {
    fn cef_api_hash(version: i32, entry: i32) -> *const c_char;
    fn cef_execute_process(args: *const cef_main_args_t, app: *mut cef_app_t, sandbox: *mut c_void) -> i32;
    fn cef_initialize(args: *const cef_main_args_t, settings: *const _cef_settings_t, app: *mut cef_app_t, sandbox: *mut c_void) -> i32;
    fn cef_browser_host_create_browser(info: *const cef_window_info_t, client: *mut _cef_client_t, url: *const cef_string_t, settings: *const _cef_browser_settings_t, extra: *mut _cef_dictionary_value_t, context: *mut _cef_request_context_t) -> i32;
    fn cef_do_message_loop_work() -> ();
    fn cef_shutdown() -> ();
    fn cef_string_list_free(list: cef_string_list_t) -> ();
    fn cef_base64_encode(data: *const c_void, size: usize) -> cef_string_userfree_t;
    fn cef_string_utf16_clear(s: *mut cef_string_utf16_t) -> ();
    fn cef_string_utf8_clear(s: *mut cef_string_utf8_t) -> ();
    fn cef_string_userfree_utf16_free(s: cef_string_userfree_utf16_t) -> ();
    fn cef_string_utf16_set(src: *const u16, len: usize, out: *mut cef_string_utf16_t, copy: i32) -> i32;
    fn cef_string_utf8_to_utf16(src: *const c_char, len: usize, out: *mut cef_string_utf16_t) -> i32;
    fn cef_string_utf16_to_utf8(src: *const u16, len: usize, out: *mut cef_string_utf8_t) -> i32;
}
