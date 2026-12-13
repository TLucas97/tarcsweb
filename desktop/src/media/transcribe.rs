use gpui::{App, Window};

/// For window callbacks outside a Desktop update.
pub(crate) fn dictation_toggle(window: &mut Window, cx: &mut App) -> bool {
    let Some(desktop) = super::audio::dev_desktop(window, cx) else {
        return false;
    };
    desktop
        .update(cx, |app, cx| app.toggle_dictation(window, cx))
        .unwrap_or(false)
}
