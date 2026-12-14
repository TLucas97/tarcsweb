#![cfg(windows)]

#[path = "main.rs"]
mod host;

// CEF's bootstrapc.exe loads the sibling DLL and supplies the sandbox for each process.
#[unsafe(no_mangle)]
pub extern "C" fn RunConsoleMain(
    _argc: i32,
    _argv: *mut *mut u8,
    sandbox: *mut u8,
    _version: *mut u8,
) -> i32 {
    host::run(sandbox);
    0
}
