use std::sync::Mutex;

#[cfg(windows)]
pub(crate) fn register_notifications() -> std::io::Result<()> {
    use windows::{
        Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        core::{HSTRING, w},
    };
    let key = HSTRING::from(format!(
        r"Software\Classes\AppUserModelId\{}",
        crate::APP_ID
    ));
    let icon = std::env::current_exe()?.with_file_name("toast.png");
    std::fs::metadata(&icon)?;
    for (name, value) in [
        (w!("DisplayName"), HSTRING::from("tarcsweb")),
        (w!("IconUri"), HSTRING::from(icon.as_os_str())),
    ] {
        // SAFETY: REG_SZ includes the trailing UTF-16 NUL. All buffers live through the call.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                name,
                REG_SZ.0,
                Some(value.as_ptr().cast()),
                ((value.len() + 1) * 2) as u32,
            )
        };
        if status.is_err() {
            return Err(std::io::Error::from_raw_os_error(status.0 as i32));
        }
    }
    Ok(())
}

type Status = (&'static str, Result<(), String>);
static RESULTS: Mutex<Vec<Status>> = Mutex::new(Vec::new());

pub(crate) fn record(name: &'static str, result: Result<(), String>) {
    let mut results = RESULTS.lock().unwrap();
    results.retain(|(key, _)| *key != name);
    results.push((name, result));
}

pub(crate) fn platform_status() -> Vec<(&'static str, Result<(), String>)> {
    let results = RESULTS.lock().unwrap();
    ["tray", "hotkeys", "notifications", "single_instance"]
        .map(|name| {
            results
                .iter()
                .find(|(key, _)| *key == name)
                .cloned()
                .unwrap_or_else(|| (name, Err("not initialized".into())))
        })
        .into()
}
