use super::Desktop;
use gpui::{App, Context, KeyBinding, Window, actions};

#[cfg(all(unix, not(target_os = "macos")))]
mod portal;

actions!(desktop_shortcuts, [Dictate]);

#[derive(Clone, Copy, Default)]
pub(super) enum Status {
    #[default]
    Unavailable,
    #[cfg(all(unix, not(target_os = "macos")))]
    Connecting,
    #[cfg(all(unix, not(target_os = "macos")))]
    Denied,
    Active,
}

impl Desktop {
    pub(super) fn bind_shortcut_actions(cx: &mut App) {
        cx.bind_keys([KeyBinding::new("super-shift-d", Dictate, None)]);
    }

    pub(super) fn dictation_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_dictation(window, cx);
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(super) fn start_global_shortcuts(window: &Window, cx: &Context<Self>) -> Status {
        use global_hotkey::{
            GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
            hotkey::{Code, HotKey, Modifiers},
        };

        // On macOS Cmd+Shift+D belongs to Mail, Finder and Chrome, and a Carbon hotkey would take it system-wide.
        #[cfg(target_os = "macos")]
        let dictate = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyD);
        #[cfg(windows)]
        let dictate = HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyD);
        let manager = GlobalHotKeyManager::new().and_then(|manager| {
            manager.register(dictate)?;
            Ok(manager)
        });
        let manager = match manager {
            Ok(manager) => manager,
            Err(error) => {
                super::platform::record("hotkeys", Err(error.to_string()));
                return Status::Unavailable;
            }
        };
        let (send, presses) = async_channel::bounded(1);
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.id == dictate.id() && event.state == HotKeyState::Pressed {
                let _ = send.try_send(());
            }
        }));
        super::platform::record("hotkeys", Ok(()));
        cx.spawn_in(window, async move |weak, cx| {
            // Keep registration on GPUI's event thread and avoid reentering it from OS callbacks.
            let _manager = manager;
            while presses.recv().await.is_ok() {
                if weak
                    .update_in(cx, |app, window, cx| {
                        super::attention::raise(window, cx, None);
                        app.dictation_shortcut(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Status::Active
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    pub(super) fn start_global_shortcuts(window: &Window, cx: &Context<Self>) -> Status {
        cx.spawn_in(window, async move |weak, cx| {
            let result = portal::run(&weak, cx).await;
            super::platform::record(
                "hotkeys",
                Err(match &result {
                    Ok(()) => "shortcut session closed".into(),
                    Err(error) => error.to_string(),
                }),
            );
            let status = match result {
                Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled))
                | Err(ashpd::Error::Portal(
                    ashpd::PortalError::NotAllowed(_) | ashpd::PortalError::Cancelled(_),
                )) => Status::Denied,
                _ => Status::Unavailable,
            };
            let _ = weak.update_in(cx, |app, _, cx| {
                app.shortcut_status = status;
                cx.notify();
            });
        })
        .detach();
        Status::Connecting
    }
}
