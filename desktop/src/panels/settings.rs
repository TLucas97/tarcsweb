use crate::i18n::{tr, trf};
use crate::{
    protocol::{
        ClientMessage, ConfigLanguage, DockState, LimitKey, PerfProfile, ReplyStyle, SettingsPatch,
        SettingsView,
    },
    shell::{Desktop, SoundBus, WorkSound},
    theme::{Appearance, CODE_FONT, FONT_CHOICES, FontChoice, Palette, TextScale, TypeRole},
};
use gpui::{
    AnyElement, AppContext, ClickEvent, ClipboardItem, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, WindowAppearance, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, Theme, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    slider::{Slider, SliderEvent, SliderState, SliderValue},
};
use gpui_kit_assets::IconName;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cell::Cell, env, fs, path::PathBuf, rc::Rc, time::Instant};

pub(super) mod panes;
pub(super) mod rebuild;

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct NativePreferences {
    theme: Option<String>,
    font: Option<String>,
    message_font: Option<String>,
    size: Option<String>,
    pub(crate) plain_background: bool,
    pub(super) disable_click_ripple: bool,
    reply_style: Option<ReplyStyle>,
    pub(crate) last_session: Option<String>,
    pub(crate) desktop_notifications: bool,
    pub(crate) sound_effects: bool,
    sound_work: bool,
    work_sound: Option<WorkSound>,
    pub(crate) sound_voice: bool,
    pub(crate) sound_work_volume: Option<u8>,
    pub(crate) sound_voice_volume: Option<u8>,
    #[serde(deserialize_with = "known_side_tab")]
    pub(crate) side_tab: Option<super::PanelId>,
    pub(crate) minimized_sessions: Vec<String>,
    pub(super) diff_unified: bool,
    pub(super) palette_grouped: Option<bool>,
    pub(super) palette_collapsed: Vec<String>,
    pub tab_order: Vec<String>,
    pub pinned: Vec<String>,
    pub(crate) dock_layout: crate::dock::DockLayout,
    pub(crate) dock_side_large: bool,
    pub(crate) sidebar_width: Option<u16>,
    // The Work card's width with its rail, dragged on its left edge; None keeps the sidebar's widest.
    pub(crate) card_width: Option<u16>,
    pub(crate) card_placement: Option<crate::dock::CardPlacement>,
    pub(crate) side_folders_collapsed: Vec<String>,
    pub(crate) folder_colors: std::collections::HashMap<String, usize>,
    pub(crate) session_colors: std::collections::HashMap<String, usize>,
}

// An unknown tab falls back to the default instead of resetting every preference; a stale Call renders as Tasks.
fn known_side_tab<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<super::PanelId>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

impl Default for NativePreferences {
    fn default() -> Self {
        Self {
            theme: None,
            font: None,
            message_font: None,
            size: None,
            plain_background: false,
            disable_click_ripple: false,
            reply_style: None,
            last_session: None,
            desktop_notifications: true,
            sound_effects: true,
            sound_work: true,
            work_sound: None,
            sound_voice: true,
            sound_work_volume: Some(60),
            sound_voice_volume: Some(60),
            side_tab: None,
            minimized_sessions: Vec::new(),
            diff_unified: false,
            palette_grouped: None,
            palette_collapsed: Vec::new(),
            tab_order: Vec::new(),
            pinned: Vec::new(),
            dock_layout: crate::dock::DockLayout::Top,
            dock_side_large: true,
            sidebar_width: None,
            card_width: None,
            card_placement: None,
            side_folders_collapsed: Vec::new(),
            folder_colors: Default::default(),
            session_colors: Default::default(),
        }
    }
}

impl NativePreferences {
    pub(crate) fn work_sound(&self) -> WorkSound {
        self.work_sound.unwrap_or(if self.sound_work {
            WorkSound::Classic
        } else {
            WorkSound::Off
        })
    }

    fn path() -> Option<PathBuf> {
        #[cfg(windows)]
        if let Some(config) = env::var_os("APPDATA").filter(|path| !path.is_empty()) {
            return Some(PathBuf::from(config).join("tarcsweb/desktop-preferences.json"));
        }
        #[cfg(target_os = "macos")]
        if let Some(home) = env::home_dir() {
            return Some(home.join("Library/Application Support/tarcsweb/desktop-preferences.json"));
        }
        Self::legacy_path()
    }

    fn legacy_path() -> Option<PathBuf> {
        let config = env::var_os("XDG_CONFIG_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|path| path.join(".config")))?;
        Some(config.join("tarcsweb").join("desktop-preferences.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|path| match fs::read(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Self::legacy_path().and_then(|legacy| fs::read(legacy).ok())
                }
                result => result.ok(),
            })
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn appearance(&self, window: &Window) -> Appearance {
        match self.theme.as_deref() {
            Some("light") => Appearance::Light,
            Some("dark") => Appearance::Dark,
            Some("carbon") => Appearance::Carbon,
            Some("system") => match window.appearance() {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
                WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
            },
            _ => Appearance::from_env(),
        }
    }

    pub fn follows_system(&self) -> bool {
        self.theme.as_deref() == Some("system")
    }

    pub fn text_scale(&self) -> TextScale {
        match self.size.as_deref() {
            Some("Small") => TextScale::Small,
            Some("Large") => TextScale::Large,
            Some("Extra large") => TextScale::ExtraLarge,
            _ => TextScale::Medium,
        }
    }

    pub fn app_font(&self) -> SharedString {
        self.app_font_choice().family.into()
    }

    fn app_font_choice(&self) -> FontChoice {
        FontChoice::find(self.font.as_deref()).unwrap_or(FONT_CHOICES[0])
    }

    pub(crate) fn reply_style(&self) -> Option<ReplyStyle> {
        self.reply_style.clone()
    }

    pub fn message_font(&self) -> SharedString {
        FontChoice::find(self.message_font.as_deref())
            .map_or_else(|| self.app_font(), |choice| choice.family.into())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Pane {
    General,
    #[default]
    Appearance,
    Account,
    Language,
    NewSessions,
    Context,
    Notifications,
    Terminal,
    FolderMenu,
    Tour,
    Usage,
}

const PANES: &[(Pane, &str)] = &[
    (Pane::General, "General"),
    (Pane::Appearance, "Appearance"),
    (Pane::Account, "Account"),
    (Pane::Usage, "Usage"),
    (Pane::Language, "Language & voice"),
    (Pane::NewSessions, "New sessions"),
    (Pane::Context, "Context"),
    (Pane::Notifications, "Notifications"),
    (Pane::Terminal, "Terminal sessions"),
    (Pane::FolderMenu, "Folder menu"),
    (Pane::Tour, "Tour"),
];

impl Pane {
    pub(super) fn capture(name: &str) -> Option<Self> {
        Some(match name {
            "general" => Self::General,
            "appearance" | "controls" => Self::Appearance,
            "account" | "account:open" | "account:add" => Self::Account,
            "language" => Self::Language,
            "sessions" => Self::NewSessions,
            "context" => Self::Context,
            "notifications" | "notifications:phone" => Self::Notifications,
            "terminal" => Self::Terminal,
            "folders" => Self::FolderMenu,
            "tour" => Self::Tour,
            "usage" => Self::Usage,
            _ => return None,
        })
    }

    fn icon(self) -> gpui_component::Icon {
        let path = match self {
            Self::General => "M3.8 2.4h6.4a2 2 0 0 1 2 2v5.2a2 2 0 0 1-2 2H3.8a2 2 0 0 1-2-2V4.4a2 2 0 0 1 2-2zM1.8 5h10.4",
            Self::Usage => "M2.4 11.6h9.2M4.2 9.4V7M7 9.4V3.6M9.8 9.4V5.6",
            Self::Account => "M7 6.6a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8zM2.6 12.2c.5-2.4 2.2-3.8 4.4-3.8s3.9 1.4 4.4 3.8",
            Self::Language => "M7 1.8a5.2 5.2 0 1 0 0 10.4A5.2 5.2 0 0 0 7 1.8zM1.8 7h10.4M7 1.8c1.4 1.5 2.1 3.2 2.1 5.2S8.4 10.7 7 12.2M7 1.8C5.6 3.3 4.9 5 4.9 7s.7 3.7 2.1 5.2",
            Self::NewSessions => "M4.2 1.8h5.6a2.4 2.4 0 0 1 2.4 2.4v5.6a2.4 2.4 0 0 1-2.4 2.4H4.2a2.4 2.4 0 0 1-2.4-2.4V4.2a2.4 2.4 0 0 1 2.4-2.4zM7 4.6v4.8M4.6 7h4.8",
            Self::Context => "M7 1.8v3.6M5.2 3.6 7 5.4l1.8-1.8M7 12.2V8.6M5.2 10.4 7 8.6l1.8 1.8M2.4 7h9.2",
            Self::Notifications => "M3.5 9.6V6.4a3.5 3.5 0 0 1 7 0v3.2l1.1 1.3H2.4zM5.8 12.4h2.4",
            Self::Terminal => "M3.8 2.4h6.4a2 2 0 0 1 2 2v5.2a2 2 0 0 1-2 2H3.8a2 2 0 0 1-2-2V4.4a2 2 0 0 1 2-2zM4.2 5.6 5.8 7 4.2 8.4M7.4 8.6h2.4",
            Self::FolderMenu => "M1.8 4.2c0-.8.6-1.4 1.4-1.4h2.4l1.2 1.4h4c.8 0 1.4.6 1.4 1.4v4.8c0 .8-.6 1.4-1.4 1.4H3.2c-.8 0-1.4-.6-1.4-1.4zM5.4 8h3.2M7 6.4v3.2",
            Self::Appearance => return gpui_component::Icon::empty().data(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><circle cx="7" cy="7" r="5.2" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M7 1.8a5.2 5.2 0 0 1 0 10.4z" fill="currentColor"/></svg>"#),
            Self::Tour => return gpui_component::Icon::empty().data(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><circle cx="7" cy="7" r="5.2" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M5.9 4.9v4.2L9.3 7z" fill="currentColor"/></svg>"#),
        };
        crate::dock::path_icon(14, path)
    }
}

pub(super) struct SettingsDialog {
    pub(super) desktop: Entity<Desktop>,
    pub(super) login_code: Entity<InputState>,
    pub(super) accounts_ui: super::claude_accounts::AccountsUi,
    pane: Pane,
    pane_focus: Vec<FocusHandle>,
    tour_focus: [FocusHandle; 13],
    // Theme 0..4, text size 4..8, background 8..10, reply style 10..12: one tab stop per group.
    tile_focus: [FocusHandle; 12],
    scrolled_to: Rc<std::cell::RefCell<Option<FocusHandle>>>,
    pane_scroll: gpui::ScrollHandle,
    pane_changed: Option<std::time::Instant>,
    provider: crate::protocol::Provider,
    pub(super) folder_wanted: Option<bool>,
    pub(super) sign_out_account: Option<&'static str>,
    pub(super) sign_out_cancel: FocusHandle,
    opened: Rc<Cell<Option<Instant>>>,
    work_volume: Entity<SliderState>,
    voice_volume: Entity<SliderState>,
    desktop_updates: rebuild::DesktopUpdates,
}

pub(super) struct SettingsScrim {
    opened: Rc<Cell<Option<Instant>>>,
    closing: Option<Instant>,
    strength: f32,
}

pub(super) fn start_dialog_clock(opened: Rc<Cell<Option<Instant>>>, window: &Window) {
    window.on_next_frame(move |window, _| {
        opened.set(Some(Instant::now()));
        window.refresh();
    });
}

const SETTINGS_MOTION_MS: f32 = 240.;
const SETTINGS_SCRIM_MS: f32 = 180.;

fn setting_meta_size() -> gpui::Pixels {
    px(13.)
}

impl Desktop {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        self.refresh_rebuild_info(cx);
        self.close_chrome_menu(window, cx);
        self.close_project_commands();
        self.dismiss_composer_overlay(cx);
        self.close_heads_up_stack(cx);
        self.close_conversation_find(window, cx);
        if self.store.connected() {
            self.request(ClientMessage::SettingsLoad);
        }
        self.ensure_link_relay_input(window, cx);
        let desktop = cx.entity();
        let login_code = super::accounts::login_code(window, cx);
        let work_volume = cx.new(|_| {
            SliderState::new().default_value(f32::from(
                self.panel_ui
                    .preferences
                    .sound_work_volume
                    .unwrap_or(60)
                    .min(100),
            ))
        });
        let voice_volume = cx.new(|_| {
            SliderState::new().default_value(f32::from(
                self.panel_ui
                    .preferences
                    .sound_voice_volume
                    .unwrap_or(60)
                    .min(100),
            ))
        });
        let capture_phone =
            env::var("TARCSWEB_GPUI_OPEN").as_deref() == Ok("settings:notifications:phone");
        let opened = self.begin_dialog_scrim(0.14, cx);
        let view = cx.new(|cx: &mut Context<SettingsDialog>| {
            cx.observe(&desktop, move |view, desktop, cx| {
                if capture_phone && view.pane == Pane::Notifications {
                    view.pane_scroll.scroll_to_bottom();
                }
                if view.folder_wanted.is_some()
                    && view.folder_wanted == desktop.read(cx).panel_ui.integrations.folder_installed()
                {
                    view.folder_wanted = None;
                }
                if view.pane == Pane::General {
                    view.connect_desktop_updates(cx);
                }
                cx.notify();
            })
            .detach();
            cx.on_release(|view, cx| {
                cx.defer({
                    let desktop = view.desktop.downgrade();
                    move |cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            app.cancel_call_voice_preview(cx);
                            app.stop_sound_preview(cx);
                        });
                    }
                });
            })
            .detach();
            for (bus, slider) in [
                (SoundBus::Work, &work_volume),
                (SoundBus::Voice, &voice_volume),
            ] {
                cx.subscribe_in(
                    slider,
                    window,
                    move |view, _, event: &SliderEvent, window, cx| {
                        let (value, save) = match event {
                            SliderEvent::Change(SliderValue::Single(value)) => (*value, false),
                            SliderEvent::Release(SliderValue::Single(value)) => (*value, true),
                            _ => return,
                        };
                        view.desktop.update(cx, |app, cx| {
                            let prefs = &mut app.panel_ui.preferences;
                            let volume = match bus {
                                SoundBus::Work => &mut prefs.sound_work_volume,
                                SoundBus::Voice => &mut prefs.sound_voice_volume,
                            };
                            *volume = Some(value.round().clamp(0., 100.) as u8);
                            if save {
                                app.save_native_preferences();
                            }
                            app.sound_preferences_changed(window, cx);
                        });
                        cx.notify();
                    },
                )
                .detach();
            }
            let pane_focus = PANES.iter().map(|_| cx.focus_handle()).collect();
            let pane_scroll = gpui::ScrollHandle::new();
            if matches!(
                env::var("TARCSWEB_GPUI_OPEN").as_deref(),
                Ok("settings:controls" | "settings:notifications:phone" | "settings:switch-toggle")
            ) {
                pane_scroll.scroll_to_bottom();
            }
            SettingsDialog {
                desktop,
                login_code,
                accounts_ui: super::claude_accounts::AccountsUi::new(self.panel_ui.account_wanted.take(), window, cx),
                pane: self.panel_ui.settings_pane.get(),
                pane_focus,
                tour_focus: std::array::from_fn(|_| cx.focus_handle()),
                tile_focus: std::array::from_fn(|_| cx.focus_handle()),
                scrolled_to: Rc::default(),
                pane_scroll,
                pane_changed: None,
                provider: crate::protocol::Provider::Claude,
                folder_wanted: None,
                sign_out_account: None,
                sign_out_cancel: cx.focus_handle(),
                opened: opened.clone(),
                work_volume,
                voice_volume,
                desktop_updates: rebuild::DesktopUpdates::default(),
            }
        });
        let first_render = std::cell::Cell::new(true);
        let hook = env::var("TARCSWEB_GPUI_OPEN").ok().filter(|hook| {
            matches!(hook.as_str(), "settings:pane-switch" | "settings:switch-toggle")
        });
        if let Some(hook) = hook {
            let capture = view.downgrade();
            self.capture_action(window, cx, move |_, window, cx| {
                window.defer(cx, move |_, cx| {
                    let _ = capture.update(cx, |view, cx| {
                        if hook == "settings:pane-switch" {
                            view.switch_pane(Pane::Language, cx);
                        } else {
                            view.desktop.update(cx, |app, cx| {
                                app.panel_ui.preferences.disable_click_ripple = !app.panel_ui.preferences.disable_click_ripple;
                                cx.notify();
                            });
                        }
                    });
                });
            });
        }
        if matches!(
            self.panel_ui.settings_pane.get(),
            Pane::General | Pane::Account | Pane::Language | Pane::NewSessions | Pane::Context | Pane::Terminal | Pane::FolderMenu | Pane::Usage
        ) {
            let view = view.clone();
            window.defer(cx, move |_, cx| {
                view.update(cx, |view, cx| view.request_pane_data(cx))
            });
        }
        window.open_dialog(cx, move |dialog, window, cx| {
            if first_render.replace(false) {
                start_dialog_clock(opened.clone(), window);
                let pane = view.read(cx);
                if let Some(index) = PANES.iter().position(|(id, _)| *id == pane.pane) {
                    pane.pane_focus[index].clone().focus(window, cx);
                }
            }
            let expansion = settings_overshoot(opened.get(), cx);
            if expansion > 0. {
                window.request_animation_frame();
            }
            dialog
                .entrance(gpui_component::dialog::DialogEntrance::None)
                .close_button(false)
                .p(px(0.))
                .rounded(px(16.))
                .border_color(view.read(cx).desktop.read(cx).palette.line)
                .centered()
                .width(px(800. + 50. * expansion).min(window.viewport_size().width - px(32.)))
                .child(view.clone())
        });
        cx.notify();
    }

    pub(crate) fn begin_dialog_scrim(&mut self, strength: f32, cx: &mut Context<Self>) -> Rc<Cell<Option<Instant>>> {
        let opened = Rc::new(Cell::new(None));
        self.panel_ui.settings_scrim = Some(SettingsScrim { opened: opened.clone(), closing: None, strength });
        Theme::update(cx, |theme| {
            theme.colors.overlay = gpui::black().opacity(0.);
        });
        opened
    }

    pub(crate) fn render_settings_scrim(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let still_open = self.panel_ui.settings_scrim.is_some() && window.has_active_dialog(cx);
        let motion = self.panel_ui.settings_scrim.as_mut()?;
        let reduced = cx.reduce_motion();
        let duration = if motion.strength == 0.10 { 0. } else { SETTINGS_SCRIM_MS };
        let opening = |ms: f32| {
            if duration == 0. { 1. } else { crate::dock::css_out((ms / duration).min(1.)) }
        };
        let opened = motion.opened.get()?;
        let elapsed = opened.elapsed().as_secs_f32() * 1000.;
        let progress = if still_open {
            if reduced { 1. } else { opening(elapsed) }
        } else {
            let now = std::time::Instant::now();
            let closing = *motion.closing.get_or_insert(now);
            let elapsed = closing.elapsed().as_secs_f32() * 1000.;
            if reduced || elapsed >= duration {
                self.panel_ui.settings_scrim = None;
                let color = self.chrome_scrim(0.14);
                cx.defer(move |cx| Theme::update(cx, |theme| {
                    if theme.colors.overlay.a == 0. { theme.colors.overlay = color; }
                }));
                return None;
            }
            let from = opening(closing.duration_since(opened).as_secs_f32() * 1000.);
            from * (1. - crate::dock::css_ease((elapsed / duration).min(1.)))
        };
        if !still_open || !reduced && elapsed < duration {
            window.request_animation_frame();
        }
        let strength = motion.strength;
        let color = if self.palette.appearance == Appearance::Dark {
            gpui::black().opacity(0.375)
        } else {
            self.chrome_scrim(strength)
        };
        Some(div().absolute().inset_0().bg(color.opacity(progress)))
    }

    pub(crate) fn apply_native_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = &self.panel_ui.preferences;
        self.palette = Palette::new(prefs.appearance(window));
        self.text_scale = prefs.text_scale();
        self.palette.install(window, cx);
        let font = prefs.app_font();
        let overlay = self.chrome_scrim(0.14);
        Theme::update(cx, |theme| {
            theme.font_family = font;
            if self.panel_ui.settings_scrim.is_none() {
                theme.colors.overlay = overlay;
            }
        });
        self.list.remeasure();
        cx.notify();
    }

    pub(crate) fn save_native_preferences(&mut self) {
        if self.stress.is_some() {
            return;
        }
        let prefs = &mut self.panel_ui.preferences;
        prefs.tab_order.clone_from(&self.store.tab_order);
        prefs.pinned.clone_from(&self.panel_ui.pinned);
        if let Some(path) = NativePreferences::path()
            && let Some(directory) = path.parent()
            && let Ok(data) = serde_json::to_vec(prefs)
        {
            let pending = path.with_extension(format!("{}.new", std::process::id()));
            if fs::create_dir_all(directory)
                .and_then(|()| fs::write(&pending, data))
                .and_then(|()| fs::rename(&pending, &path))
                .is_err()
            {
                let _ = fs::remove_file(pending);
                self.store.notice = Some(tr("Desktop preferences could not be saved.").into());
            }
        }
    }

    fn set_server_setting(&mut self, field: &str, value: Value, cx: &mut Context<Self>) {
        self.save_settings_patch(json!({ (field): value }), cx);
    }

    pub(crate) fn ensure_link_relay_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.panel_ui.link_relay_input {
            return input.clone();
        }
        let value = self.store.settings.as_ref().and_then(|s| s.link_relay.clone()).unwrap_or_default();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }).detach();
        self.panel_ui.link_relay_input = Some(input.clone());
        input
    }

    pub(crate) fn sync_link_relay_input(&self, settings: &SettingsView, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.store.settings.as_ref().and_then(|s| s.link_relay.as_deref());
        if settings.link_relay.as_deref() != previous && let Some(input) = &self.panel_ui.link_relay_input {
            input.update(cx, |input, cx| input.set_value(settings.link_relay.as_deref().unwrap_or_default(), window, cx));
        }
    }

    pub(crate) fn save_link_relay(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = &self.panel_ui.link_relay_input {
            let relay = input.read(cx).value();
            self.set_server_setting("linkRelay", json!(relay.trim()), cx);
        }
    }

    pub(crate) fn link_relay_field(
        &self,
        save: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
        cx: &gpui::App,
    ) -> Option<gpui::Div> {
        let input = self.panel_ui.link_relay_input.as_ref()?;
        let settings = self.store.settings.as_ref();
        let relay = settings.and_then(|s| s.link_relay.as_deref()).unwrap_or_default();
        let enabled = settings.is_some_and(|s| !s.link_relay_forced.unwrap_or(false))
            && self.store.connected() && self.stress.is_none() && self.panel_ui.settings_request.is_none();
        Some(div().flex().flex_col().gap(px(8.))
            .child(div().text_size(self.text_scale.size(TypeRole::Body)).child(tr("Link relay")))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().flex_1().min_w_0().child(Input::new(input).w_full().readonly(!enabled).aria_label(tr("Link relay"))))
                .child(Button::new("save-link-relay").primary().child(tr("Save"))
                    .disabled(!enabled || input.read(cx).value().trim() == relay)
                    .on_click(save))))
    }

    // Saves the view engine and opens it; the server answers with engine-switch-result.
    fn switch_engine(&mut self, value: Value, cx: &mut Context<Self>) {
        let Ok(mode) = serde_json::from_value::<crate::protocol::OpenMode>(value) else {
            return;
        };
        if self.stress.is_some() || self.panel_ui.settings_request.is_some() {
            return;
        }
        let id = format!("gpui-{:016x}", rand::random::<u64>());
        if self.request(ClientMessage::EngineSwitch { id: id.clone(), mode, path: None, ask_engine: None }) {
            self.panel_ui.settings_request = Some(id.clone());
            self.panel_ui.settings_result = None;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(40)).await;
                let _ = this.update(cx, |app, cx| {
                    if app.panel_ui.settings_request.as_ref() == Some(&id) {
                        app.panel_ui.settings_request = None;
                        app.panel_ui.settings_result = Some(tr("The server did not answer").to_owned());
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn save_settings_patch(&mut self, value: Value, cx: &mut Context<Self>) {
        if self.stress.is_some()
            || self.store.settings.is_none()
            || self.panel_ui.settings_request.is_some()
        {
            return;
        }
        let Ok(patch) = serde_json::from_value::<SettingsPatch>(value) else {
            self.panel_ui.settings_result = Some(tr("This setting could not be saved.").to_owned());
            cx.notify();
            return;
        };
        let id = format!("gpui-{:016x}", rand::random::<u64>());
        if self.request(ClientMessage::SettingsSet {
            id: id.clone(),
            patch,
        }) {
            self.panel_ui.settings_request = Some(id.clone());
            self.panel_ui.settings_result = None;
            // Like the web, a lost reply frees the controls after 8 s and reloads what the server kept.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(8)).await;
                let _ = this.update(cx, |app, cx| {
                    if app.panel_ui.settings_request.as_ref() == Some(&id) {
                        app.panel_ui.settings_request = None;
                        app.panel_ui.settings_result = Some(tr("The server did not answer").to_owned());
                        app.request(ClientMessage::SettingsLoad);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
}

fn settings_overshoot(opened: Option<Instant>, cx: &gpui::App) -> f32 {
    if cx.reduce_motion() {
        return 0.;
    }
    let elapsed = opened.map_or(0., |instant| instant.elapsed().as_secs_f32() * 1000.);
    1. - crate::dock::css_out((elapsed / SETTINGS_MOTION_MS).min(1.))
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_accounts(window, cx);
        let app = self.desktop.read(cx);
        let p = app.palette;
        let progress = self
            .pane_changed
            .filter(|_| !cx.reduce_motion())
            .map_or(1., |start| (start.elapsed().as_secs_f32() / 0.180).min(1.));
        if progress < 1. {
            window.request_animation_frame();
        }
        let progress = crate::dock::css_out(progress);
        let title = tr(PANES
            .iter()
            .find(|(pane, _)| *pane == self.pane)
            .map_or("Settings", |(_, label)| *label));
        // Narrow panes need more room for wrapped subtitles.
        let compact_header = window.viewport_size().width >= px(800. + 32.)
            && matches!(
                self.pane,
                Pane::Appearance | Pane::NewSessions | Pane::Context | Pane::Notifications
            );
        div()
            .id("settings")
            .role(Role::Group)
            .aria_label(tr("Settings"))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .flex()
            .relative()
            // Follows the screen up to 900px, so tall screens show whole panes instead of a cut list.
            .h(px(900. + 44. * settings_overshoot(self.opened.get(), cx)).min(window.viewport_size().height - px(96.)))
            .font_family(app.panel_ui.preferences.app_font())
            .child(
                div()
                    .id("settings-panes")
                    .role(Role::TabList)
                    .aria_label(tr("Settings panes"))
                    .w(px(212.))
                    .px(px(12.))
                    .py(px(18.))
                    .bg(p.bg)
                    .border_r_1()
                    .border_color(p.line)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px(px(10.))
                            .mb(px(10.))
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(tr("Settings")),
                    )
                    .children(PANES.iter().enumerate().map(|(index, (pane, label))| {
                        let pane = *pane;
                        let selected = self.pane == pane;
                        div()
                            .id(*label)
                            .role(Role::Tab)
                            .aria_label(tr(label))
                            .aria_selected(selected)
                            .track_focus(&self.pane_focus[index])
                            .tab_stop(true)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .text_size(px(14.))
                            .text_color(if selected { p.ink } else { p.muted })
                            .px(px(8.))
                            .h(px(36.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if selected {
                                p.line2
                            } else {
                                p.line.opacity(0.)
                            })
                            .when(selected, |row| row.bg(p.surface).shadow_sm())
                            .hover(|row| row.bg(p.hover))
                            .focus_visible(|row| row.border_1().border_color(p.accent))
                            .child(
                                div()
                                    .text_color(if selected { p.accent } else { p.appearance.color("--decor").unwrap_or(p.muted) })
                                    .child(
                                        pane.icon().size(px(16.)),
                                    ),
                            )
                            .child(tr(label))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.switch_pane(pane, cx);
                            }))
                            .on_action(cx.listener(move |view, _: &gpui_component::dialog::Confirm, _, cx| {
                                view.switch_pane(pane, cx);
                                cx.stop_propagation();
                            }))
                            .on_key_down(cx.listener(
                                move |view, event: &gpui::KeyDownEvent, window, cx| {
                                    let delta = match event.keystroke.key.as_str() {
                                        "up" | "left" => -1,
                                        "down" | "right" => 1,
                                        _ => return,
                                    };
                                    let next = (index as isize + delta)
                                        .rem_euclid(PANES.len() as isize)
                                        as usize;
                                    view.pane_focus[next].focus(window, cx);
                                    view.switch_pane(PANES[next].0, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                },
                            ))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .bg(p.surface)
                    .child(div().relative().flex().flex_col().flex_1().min_h_0().child(
                        div()
                            .id("settings-main")
                            .role(Role::TabPanel)
                            .aria_label(title)
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .bg(p.surface)
                            .relative().top(px(3. * (1. - progress))).opacity(progress)
                            .track_scroll(&self.pane_scroll)
                            .overflow_y_scroll()
                            .px(px(27.))
                            .pt(px(20.))
                            .pb(px(22.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .when(compact_header, |head| head.h(px(38.)))
                                    .gap(px(12.))
                                    .pr(px(36.))
                                    .mb(px(18.))
                                    .child(
                                        div()
                                            .size(px(38.))
                                            .flex_none()
                                            .rounded(px(10.))
                                            .bg(p.accent.opacity(0.12))
                                            .text_color(p.accent_text)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                self.pane.icon().size(px(16.)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .max_w(px(560.))
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .id("settings-heading")
                                                    .role(Role::Heading)
                                                    .aria_label(title)
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_size(
                                                        app.text_scale.size(TypeRole::Heading) / 0.9,
                                                    )
                                                    .line_height(px(22.))
                                                    .child(title),
                                            )
                                            .children(self.pane.subtitle().map(|subtitle| {
                                                    div()
                                                        .mt(px(1.))
                                                        .text_size(
                                                            setting_meta_size(),
                                                        )
                                                        .line_height(px(19.))
                                                        .whitespace_normal()
                                                        .text_color(p.muted)
                                                        .child(subtitle)
                                            })),
                                    )
                                    .children(
                                        app.panel_ui
                                            .settings_request
                                            .is_some()
                                            .then(|| tr("Saving…").to_owned())
                                            .or_else(|| app.panel_ui.settings_result.clone())
                                            .map(|text| {
                                                div()
                                                    .id("settings-status")
                                                    .role(Role::Status)
                                                    .text_size(app.text_scale.size(TypeRole::Meta))
                                                    .text_color(p.muted)
                                                    .child(text)
                                            }),
                                    )
                                    .when(self.pane == Pane::Tour, |head| head.child(self.start_tour(app))),
                            )
                            .child(self.render_pane(app, window, cx)),
                    ).child(crate::dock::menu_bottom_fade(self.pane_scroll.clone(), p.surface, 32.)))
                    .child(self.footer(app)),
            )
            .child(Button::new("close-settings").cursor_pointer()
                .ghost().size(px(30.)).absolute().top(px(14.)).right(px(14.))
                .text_color(p.muted)
                .child(crate::dock::path_icon(14, "M4 4l6 6m0-6-6 6").size(px(14.)))
                .accessibility_label(tr("Close"))
                .on_click(|_, window, cx| window.close_dialog(cx)))
    }
}

impl SettingsDialog {
    fn switch_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        if self.pane == pane {
            return;
        }
        if self.pane == Pane::Notifications {
            self.desktop
                .update(cx, |app, cx| app.stop_sound_preview(cx));
        }
        if self.pane == Pane::Language {
            self.desktop.update(cx, |app, cx| app.cancel_call_voice_preview(cx));
        }
        if matches!(self.pane, Pane::Terminal | Pane::FolderMenu) {
            self.folder_wanted = None;
            self.desktop.update(cx, |app, _| app.panel_ui.integrations.clear_preview());
        }
        self.sign_out_account = None;
        self.accounts_ui.reset();
        self.pane = pane;
        self.pane_changed = Some(std::time::Instant::now());
        self.pane_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.request_pane_data(cx);
        cx.notify();
    }

    fn sound_volume(&self, bus: SoundBus, app: &Desktop, cx: &Context<Self>) -> impl IntoElement {
        let enabled = app.stress.is_none() && !app.lite_mode();
        let (label, slider, id) = match bus {
            SoundBus::Work => (tr("Work sound volume"), &self.work_volume, "work-sound-preview"),
            SoundBus::Voice => (tr("Voice volume"), &self.voice_volume, "voice-sound-preview"),
        };
        let SliderValue::Single(volume) = slider.read(cx).value() else {
            unreachable!()
        };
        let playing = app.previewing_sound(bus, None);
        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(self.field(
                app,
                label,
                if bus == SoundBus::Voice {
                    tr("Also sets voice recaps and sound effects.")
                } else {
                    ""
                },
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .id((id, 0usize))
                            .role(Role::Group)
                            .aria_label(trf("Adjust {label}", &[("label", &label)]))
                            .rounded(px(5.))
                            .when(enabled, |row| {
                                let slider = slider.clone();
                                let desktop = self.desktop.clone();
                                row.focusable()
                                    .tab_stop(true)
                                    .focus_visible(|row| row.bg(app.palette.soft))
                                    .on_key_down(move |event, window, cx| {
                                        let step = match event.keystroke.key.as_str() {
                                            "left" | "down" => -1.,
                                            "right" | "up" => 1.,
                                            "home" => -100.,
                                            "end" => 100.,
                                            _ => return,
                                        };
                                        slider.update(cx, |state, cx| {
                                            state.step_thumb(false, step, window, cx)
                                        });
                                        let desktop = desktop.clone();
                                        window.defer(cx, move |_, cx| {
                                            desktop
                                                .update(cx, |app, _| app.save_native_preferences());
                                        });
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                            })
                            .child(
                                Slider::new(slider)
                                    .accessibility_label(label)
                                    .disabled(!enabled)
                                    // styles.css:3722 `.set-vol input` shows the hand.
                                    .when(enabled, |el| el.cursor_pointer())
                                    .bg(app.palette.accent)
                                    .text_color(app.palette.surface)
                                    .w(px(260.)),
                            ),
                    )
                    .child(
                        div()
                            .id((id, 1usize))
                            .role(Role::Status)
                            .aria_label(format!("{volume:.0}%"))
                            .text_color(app.palette.muted)
                            .text_size(px(14.))
                            .w(px(44.))
                            .flex_none()
                            .whitespace_nowrap()
                            .text_right()
                            .child(format!("{volume:.0}%")),
                    )
                    .child(
                        Button::new(id).cursor_pointer()
                            .small()
                            .outline()
                            .rounded_full()
                            .size(px(28.))
                            .bg(app.palette.soft)
                            .accessibility_label(if playing {
                                trf("Stop {voice} preview", &[("voice", &label)])
                            } else {
                                trf("Preview {label}", &[("label", &label)])
                            })
                            .child(if playing { "■" } else { "▶" })
                            .disabled(!enabled)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.desktop
                                    .update(cx, |app, cx| app.preview_sound(bus, None, cx));
                            })),
                    ),
            )
    }

    fn field(&self, app: &Desktop, label: &'static str, hint: &'static str) -> gpui::Div {
        div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(10.))
            .gap_y(px(2.))
            .child(
                div()
                    .text_size(app.text_scale.size(TypeRole::Body) / 0.9)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .text_size(app.text_scale.size(TypeRole::Meta))
                    .text_color(app.palette.muted)
                    .child(hint),
            )
    }

    fn background_tiles(&self, app: &Desktop, lite: bool) -> impl IntoElement {
        let p = app.palette;
        let plain = app.panel_ui.preferences.plain_background;
        let enabled = app.stress.is_none() && !lite;
        let desktop = self.desktop.downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.field(
                app,
                tr("Background"),
                match (lite, plain) {
                    (true, true) => tr("Off in Lite"),
                    (true, false) => tr("A still grid in Lite."),
                    (_, true) => tr("Just the theme color. Nothing runs behind the app."),
                    _ => tr("A faint grid that lights up under the mouse."),
                },
            ))
            .child(
                div().flex().gap(px(10.)).children(
                    [("Animated grid", false), ("Plain", true)]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (name, plain))| {
                            let desktop = desktop.clone();
                            let selected = app.panel_ui.preferences.plain_background == plain;
                            let handles = self.tile_focus[8..10].to_vec();
                            let focus = handles[index].clone().tab_stop(selected);
                            let pick: Rc<dyn Fn(usize, &mut Window, &mut gpui::App)> = Rc::new(move |index, _, cx| {
                                if enabled {
                                    let _ = desktop.update(cx, |app, cx| {
                                        app.panel_ui.preferences.plain_background = index == 1;
                                        app.save_native_preferences();
                                        cx.notify();
                                    });
                                }
                            });
                            div()
                                .id(name)
                                .role(Role::RadioButton)
                                .aria_toggled(if selected {
                                    gpui::Toggled::True
                                } else {
                                    gpui::Toggled::False
                                })
                                .when(enabled, |tile| {
                                    tile.track_focus(&focus)
                                        .on_key_down(Self::rove(handles, index, pick.clone()))
                                        .focus_visible(|tile| tile.shadow(Self::focus_ring(p)))
                                })
                                .relative()
                                .child(self.in_view(&focus))
                                .aria_label(trf("{name} background", &[("name", &tr(name))]))
                                .flex_1()
                                .border_1()
                                .border_color(if selected { p.accent } else { p.line })
                                .when(selected, |tile| {
                                    tile.border(px(1.5))
                                        .shadow(vec![crate::dock::coral_halo(p)])
                                })
                                .when(!enabled, |tile| tile.opacity(0.45))
                                .rounded(px(12.))
                                .bg(p.surface)
                                .p(px(5.))
                                .when(enabled, |tile| tile.cursor_pointer())
                                .child(
                                    div()
                                        .relative()
                                        .overflow_hidden()
                                        .h(px(54.))
                                        .rounded(px(8.))
                                        .bg(p.bg)
                                        .when(!plain, |preview| {
                                            preview.child(background_grid(p, 12))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .px(px(4.))
                                        .py(px(5.))
                                        .text_size(app.text_scale.size(TypeRole::Body) / 0.9)
                                        .text_color(if selected { p.ink } else { p.muted })
                                        .child(tr(name))
                                        .child(Self::tile_badge(p, selected)),
                                )
                                .on_click(move |_, window, cx| pick(index, window, cx))
                        }),
                ),
            )
    }

    fn tile_badge(p: Palette, selected: bool) -> gpui::Div {
        div()
            .size(px(16.))
            .flex_none()
            .rounded_full()
            .bg(p.appearance.color("--accent-solid").unwrap_or(p.accent))
            .text_color(p.appearance.color("--on-accent").unwrap_or(p.surface))
            .opacity(if selected { 1. } else { 0. })
            .flex()
            .items_center()
            .justify_center()
            .child(
                crate::dock::chrome_icon(IconName::Check)
                    .with_size(gpui_component::Size::Size(px(10.))),
            )
    }

    pub(super) fn appearance_switch(
        &self,
        app: &Desktop,
        label: &'static str,
        hint: impl Into<SharedString>,
        on: bool,
        enabled: bool,
        flip: impl Fn(&mut Desktop, bool, &mut Context<Desktop>) + 'static,
    ) -> impl IntoElement {
        SettingsSwitch {
            desktop: self.desktop.downgrade(),
            label,
            hint: hint.into(),
            on,
            enabled,
            palette: app.palette,
            body: app.text_scale.size(TypeRole::Body) / 0.9,
            meta: setting_meta_size(),
            flip: Rc::new(flip),
            scroll: self.pane_scroll.clone(),
            scrolled_to: self.scrolled_to.clone(),
        }
    }

    // Scrolls the pane once when keyboard focus lands on a control outside it (WCAG 2.4.11).
    pub(super) fn in_view(&self, handle: &FocusHandle) -> impl IntoElement + use<> {
        keep_in_view(handle.clone(), self.pane_scroll.clone(), self.scrolled_to.clone())
    }

    fn focus_ring(p: Palette) -> Vec<gpui::BoxShadow> {
        vec![
            gpui::BoxShadow::new(px(0.), px(0.), p.accent).spread_radius(px(4.)),
            gpui::BoxShadow::new(px(0.), px(0.), p.surface).spread_radius(px(2.)),
        ]
    }

    // A radio group's arrow keys move the pick and the focus together, as the web's roving tabindex does.
    fn rove(handles: Vec<FocusHandle>, index: usize, pick: Rc<dyn Fn(usize, &mut Window, &mut gpui::App)>) -> impl Fn(&gpui::KeyDownEvent, &mut Window, &mut gpui::App) {
        move |event, window, cx| {
            let len = handles.len();
            let next = match event.keystroke.key.as_str() {
                "left" | "up" => (index + len - 1) % len,
                "right" | "down" => (index + 1) % len,
                _ => return,
            };
            pick(next, window, cx);
            handles[next].focus(window, cx);
            cx.stop_propagation();
        }
    }

    fn reply_options(&self, app: &Desktop) -> impl IntoElement {
        let p = app.palette;
        let style = app
            .panel_ui
            .preferences
            .reply_style()
            .unwrap_or(ReplyStyle::Stretch);
        let writable = app.can_write();
        let desktop = self.desktop.downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(self.field(
                app,
                tr("Replies"),
                match style {
                    ReplyStyle::Summary => tr("Full answers, with a TL;DR on top of long ones."),
                    _ => tr("Short answers. Click an underlined phrase to grow it in place."),
                },
            ))
            .child(
                div()
                    .id("reply-style")
                    .role(Role::Group)
                    .aria_label(tr("Reply style"))
                    .flex()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded(px(10.))
                    .bg(p.soft)
                    .self_start()
                    .children(
                        [
                            (ReplyStyle::Stretch, "Stretch"),
                            (ReplyStyle::Summary, "Summary"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (option, label))| {
                            let selected = style == option;
                            let desktop = desktop.clone();
                            let handles = self.tile_focus[10..12].to_vec();
                            let focus = handles[index].clone().tab_stop(selected);
                            let current = style.clone();
                            let pick: Rc<dyn Fn(usize, &mut Window, &mut gpui::App)> = Rc::new(move |index, _, cx| {
                                let option = [ReplyStyle::Stretch, ReplyStyle::Summary][index].clone();
                                if !writable || option == current {
                                    return;
                                }
                                let _ = desktop.update(cx, |app, cx| {
                                    app.panel_ui.preferences.reply_style = Some(option.clone());
                                    app.save_native_preferences();
                                    let idle: Vec<_> = app
                                        .store
                                        .roster
                                        .iter()
                                        .filter(|session| {
                                            !session.background
                                                && !matches!(
                                                    session.state,
                                                    DockState::Working | DockState::Waiting
                                                )
                                        })
                                        .map(|session| session.id.clone())
                                        .collect();
                                    for session_id in idle {
                                        app.request(ClientMessage::Reload {
                                            session_id,
                                            style: Some(option.clone()),
                                        });
                                    }
                                    cx.notify();
                                });
                            });
                            div()
                                .id(label)
                                .role(Role::RadioButton)
                                .aria_label(tr(label))
                                .aria_toggled(if selected {
                                    gpui::accesskit::Toggled::True
                                } else {
                                    gpui::accesskit::Toggled::False
                                })
                                .when(writable, |choice| {
                                    choice
                                        .track_focus(&focus)
                                        .on_key_down(Self::rove(handles, index, pick.clone()))
                                        .focus_visible(|choice| choice.shadow(Self::focus_ring(p)))
                                })
                                .relative()
                                .child(self.in_view(&focus))
                                .flex()
                                .items_center()
                                .h(px(30.))
                                .px(px(12.))
                                .rounded(px(7.))
                                .text_size(app.text_scale.size(TypeRole::Ui))
                                .text_color(if selected { p.ink } else { p.muted })
                                .when(selected, |button| {
                                    button.bg(p.surface).border_1().border_color(p.line)
                                })
                                .when(writable, |button| button.cursor_pointer())
                                .child(tr(label))
                                .on_click(move |_, window, cx| pick(index, window, cx))
                        }),
                    ),
            )
    }

    fn request_pane_data(&mut self, cx: &mut Context<Self>) {
        self.pane_scroll.set_offset(gpui::point(px(0.), px(0.)));
        if self.pane == Pane::General {
            self.connect_desktop_updates(cx);
        } else {
            self.desktop_updates = rebuild::DesktopUpdates::default();
        }
        self.desktop.update(cx, |app, cx| {
            app.panel_ui.settings_pane.set(self.pane);
            if !app.store.connected() {
                return;
            }
            match self.pane {
                Pane::Account => {
                    for request in [
                        ClientMessage::ClaudeAccountsList,
                        ClientMessage::ConnectCheck,
                        ClientMessage::CodexCheck,
                        ClientMessage::OpencodeCheck,
                    ] {
                        app.request(request);
                    }
                }
                Pane::Usage => {
                    app.request(ClientMessage::CodexCheck);
                }
                Pane::Language => {
                    app.request(ClientMessage::CallVoicesLoad);
                }
                Pane::NewSessions => {
                    app.request(ClientMessage::ClaudeModels);
                    app.request(ClientMessage::CodexCheck);
                    app.request(ClientMessage::CodexAgentFast { session_id: None });
                }
                Pane::Context => {
                    app.request(ClientMessage::ClaudeModels);
                    app.request(ClientMessage::CodexModels);
                }
                Pane::Terminal => {
                    app.panel_ui.integrations.clear_preview();
                    app.request(ClientMessage::TerminalHooksLoad);
                }
                Pane::FolderMenu => {
                    app.request(ClientMessage::FolderMenuLoad);
                }
                _ => return,
            }
            cx.notify();
        });
    }

    fn render_pane(&self, app: &Desktop, window: &Window, cx: &Context<Self>) -> AnyElement {
        let settings = app.store.settings.as_ref();
        let prefs = &app.panel_ui.preferences;
        let enabled = settings.is_some()
            && app.store.connected()
            && app.stress.is_none()
            && app.panel_ui.settings_request.is_none();
        let mut content = div().flex().flex_col().gap(px(12.));
        content = match self.pane {
            Pane::Appearance => {
                let theme = if prefs.follows_system() {
                    "System"
                } else {
                    app.palette.appearance.label()
                };
                let size = prefs.size.as_deref().unwrap_or("Medium");
                let lite = settings.and_then(|s| s.perf.as_ref()) == Some(&PerfProfile::Lite);
                content
                    .child(
                        div()
                            .py(px(14.))
                            .px(px(16.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(app.palette.line)
                            .child(self.appearance_switch(
                                app,
                                "Lite mode",
                                if settings.is_some_and(|s| s.perf_forced) {
                                    tr("Set by CW_PROFILE when the server started.")
                                } else {
                                    tr("Turns off extras so the app stays fast on slower machines. Applies to every window.")
                                },
                                lite,
                                enabled && !settings.is_some_and(|s| s.perf_forced),
                                |app, on, cx| app.set_server_setting("perf", json!(if on { "lite" } else { "standard" }), cx),
                            )),
                    )
                    .child(self.appearance_tiles(app, theme, true))
                    .child(div().flex().flex_col().gap(px(2.))
                        .child(div().font_weight(gpui::FontWeight::MEDIUM).text_size(px(15.)).child(tr("Font")))
                        .child(panes::hint(app, tr("Messages covers replies, your messages and the composer. Code stays monospace."))))
                    .child(div().flex().gap(px(10.)).text_size(app.text_scale.size(TypeRole::Meta)).text_color(app.palette.muted).child(self.font_options(
                        "App",
                        prefs.app_font_choice().label,
                        false,
                        app.stress.is_none(),
                    ))
                    .child(self.font_options(
                        "Messages",
                        FontChoice::find(prefs.message_font.as_deref())
                            .map_or(tr("Same as app"), |choice| choice.label),
                        true,
                        app.stress.is_none(),
                    )))
                    .child(self.appearance_tiles(app, size, false))
                    .child(self.background_tiles(app, lite))
                    .child(self.reply_options(app))
                    .child(
                        div().flex().flex_col().gap(px(12.)).px(px(16.)).py(px(14.)).rounded(px(12.))
                            .border_1().border_color(app.palette.line)
                            .child(self.appearance_switch(
                                app,
                                "Click ripple",
                                if lite { tr("Off in Lite") } else { tr("A faint ring where you click. Buttons and links get a warmer one, and close buttons a ring that shrinks.") },
                                app.click_ripples_enabled(),
                                app.stress.is_none() && !lite,
                                |app, on, cx| {
                                    app.panel_ui.preferences.disable_click_ripple = !on;
                                    app.save_native_preferences();
                                    cx.notify();
                                },
                            )),
                    )
            }
            Pane::General => content
                .children(app.link_relay_field(cx.listener(|view, _, _, cx| {
                    view.desktop.update(cx, |app, cx| app.save_link_relay(cx));
                }), cx))
                .child(panes::card(app).child(self.appearance_switch(
                    app,
                    "Keep the computer awake while agents work",
                    tr("While a session or its agents are working, tarcsweb keeps the screen on and stops the computer from sleeping. Normal power settings return once everything is idle."),
                    settings.and_then(|s| s.keep_awake).unwrap_or(true),
                    enabled,
                    |app, on, cx| app.set_server_setting("keepAwake", json!(on), cx),
                )))
                .when_some(settings.and_then(|s| s.engines.as_ref()), |content, engines| {
                    let current = settings
                        .and_then(|s| s.open_mode.as_ref())
                        .map_or(tr("Not chosen"), crate::engine::label);
                    let options = engines
                        .iter()
                        .filter(|engine| engine.available)
                        .map(|engine| (crate::engine::label(&engine.mode).to_owned(), json!(engine.mode)))
                        .collect();
                    // Picking one opens it now; this window closes when it is not native.
                    content
                        .child(picker(
                            "View engine",
                            current,
                            options,
                            enabled,
                            self.desktop.downgrade(),
                            |app, value, _, cx| app.switch_engine(value, cx),
                        ))
                        .children(engines.iter().filter(|engine| !engine.available).map(|engine| {
                            panes::hint(
                                app,
                                format!(
                                    "{}: {}",
                                    crate::engine::label(&engine.mode),
                                    engine.reason.as_deref().unwrap_or(tr("Not available here."))
                                ),
                            )
                        }))
                        .child(panes::card(app).child(self.appearance_switch(
                            app,
                            "Ask which engine to use at startup",
                            tr("The desktop app shows the engine chooser each time it starts, instead of opening the saved engine."),
                            settings.and_then(|s| s.ask_engine).unwrap_or(false),
                            enabled,
                            |app, on, cx| app.set_server_setting("askEngine", json!(on), cx),
                        )))
                })
                .child(self.desktop_updates_section(app, cx)),
            Pane::Account => content.child(self.accounts(app, window, cx)),
            Pane::Usage => {
                let usage = app
                    .panel_ui
                    .usage
                    .as_ref()
                    .filter(|(id, _)| app.is_selected(id))
                    .map(|(_, usage)| usage);
                let context = usage.and_then(|usage| usage.ctx.as_ref());
                let mut usage_rows = content
                    .children(line(tr("Context used"), context.map(|ctx| {
                        trf("{pct}% · {used} / {max} tokens", &[
                            ("pct", &format!("{:.0}", ctx.pct)),
                            ("used", &format!("{:.0}", ctx.used)),
                            ("max", &format!("{:.0}", ctx.max)),
                        ])
                    })))
                    .children(line(
                        tr("API-equivalent cost"),
                        usage
                            .and_then(|usage| usage.cost)
                            .map(|cost| format!("${cost:.2}")),
                    ))
                    .children(line(
                        tr("Session tokens"),
                        usage
                            .and_then(|usage| usage.tokens)
                            .map(|tokens| format!("{tokens:.0}")),
                    ));
                if let Some(limits) = app.current_limits() {
                    for (key, window) in &limits.windows {
                        let label = match key {
                            LimitKey::FiveHour => "Claude · 5 hours",
                            LimitKey::SevenDay => "Claude · 7 days",
                            LimitKey::SevenDayOpus => "Claude · Opus",
                            LimitKey::SevenDaySonnet => "Claude · Sonnet",
                            _ => continue,
                        };
                        usage_rows = usage_rows
                                    .children(line(tr(label), window.pct.map(|pct| trf("{pct}% used", &[("pct", &format!("{pct:.0}"))]))));
                    }
                }
                if let Some(limits) = app
                    .panel_ui
                    .codex
                    .as_ref()
                    .and_then(|status| status.limits.as_ref())
                {
                    for window in [&limits.primary, &limits.secondary].into_iter().flatten() {
                        let label = window.window_mins.map_or_else(
                            || "Codex".to_owned(),
                            |minutes| if minutes >= 1440. {
                                trf("Codex · {n} days", &[("n", &format!("{:.0}", minutes / 1440.))])
                            } else {
                                trf("Codex · {n} hours", &[("n", &format!("{:.0}", minutes / 60.))])
                            },
                        );
                        usage_rows = usage_rows.children(line(
                            label,
                            Some(trf("{pct}% used", &[("pct", &format!("{:.0}", window.used_percent))])),
                        ));
                    }
                }
                let empty = usage.is_none()
                    && app.current_limits().is_none()
                    && app.panel_ui.codex.as_ref().and_then(|status| status.limits.as_ref()).is_none();
                usage_rows.when(empty, |rows| {
                    rows.child(panes::hint(app, tr("No usage yet. Numbers show up once the open session has run.")))
                })
            }
            Pane::Language => content.child(self.language(app, enabled)),
            Pane::Context => content.child(self.context_settings(app, enabled)),
            Pane::Notifications => {
                let p = app.palette;
                let lite = app.lite_mode();
                let sounds = app.stress.is_none() && !lite;
                let work = prefs.work_sound();
                let desktop = self.desktop.downgrade();
                let card = || {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(14.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.line)
                };
                let hint = |text: &'static str| {
                    div()
                        .text_size(app.text_scale.size(TypeRole::Meta))
                        .text_color(p.muted)
                        .child(text)
                };
                let playing = app.previewing_sound(SoundBus::Work, Some(work));
                content = content
                    .gap(px(18.))
                    .child(div().flex().flex_col().gap(px(9.))
                        .child(self.field(app, tr("While agents work"), if lite { tr("Off in Lite") } else { work.hint() }))
                        .child(div().flex().items_center().gap(px(8.))
                            .child(Button::new("working-sound").cursor_pointer()
                                .outline()
                                .bg(p.surface).rounded(px(10.))
                                .w(px(260.)).h(px(38.))
                                .text_size(app.text_scale.size(TypeRole::Body) / 0.9)
                                .justify_between()
                                .dropdown_caret(true)
                                .label(tr(work.label()))
                                .accessibility_label(trf("While agents work, {sound}", &[("sound", &tr(work.label()))]))
                                .disabled(!sounds)
                                .dropdown_menu(move |menu, _, _| {
                                    WorkSound::CHOICES.into_iter().fold(menu, |menu, choice| {
                                        let pick = desktop.clone();
                                        let preview = desktop.clone();
                                        let item = PopupMenuItem::element(move |_, cx| {
                                            let playing = preview.upgrade().is_some_and(|desktop| {
                                                desktop.read(cx).previewing_sound(SoundBus::Work, Some(choice))
                                            });
                                            let preview = preview.clone();
                                            div().flex().items_center().justify_between().gap(px(8.))
                                                .child(tr(choice.label()))
                                                .when(choice == WorkSound::Classic || choice.is_soundscape(), |row| {
                                                    row.child(Button::new(("work-menu-preview", choice as usize)).cursor_pointer()
                                                        .small().ghost().rounded_full().size(px(24.))
                                                        .icon(if playing { IconName::Square } else { IconName::Play })
                                                        .accessibility_label(trf(if playing { "Stop {sample}" } else { "Play {sample}" }, &[("sample", &tr(choice.label()))]))
                                                        .on_click(move |_, _, cx| {
                                                            cx.stop_propagation();
                                                            let _ = preview.update(cx, |app, cx| app.preview_sound(SoundBus::Work, Some(choice), cx));
                                                        }))
                                                })
                                        });
                                        menu.item(item.checked(choice == work).on_click(move |_, window, cx| {
                                            let _ = pick.update(cx, |app, cx| {
                                                app.panel_ui.preferences.work_sound = Some(choice);
                                                app.stop_sound_preview(cx);
                                                app.save_native_preferences();
                                                app.sound_preferences_changed(window, cx);
                                            });
                                        }))
                                    })
                                }))
                            .when(!lite && work.is_soundscape(), |row| {
                                row.child(Button::new("preview-work-choice").cursor_pointer().outline().h(px(38.))
                                    .label(if playing { tr("Stop") } else { tr("Preview") })
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.desktop.update(cx, |app, cx| app.preview_sound(SoundBus::Work, Some(work), cx));
                                    })))
                            })))
                    .when(!lite, |pane| pane.child(self.sound_volume(SoundBus::Work, app, cx)))
                    .child(card().child(self.appearance_switch(
                    app,
                    "Robot voice",
                    if lite { tr("Off in Lite") } else { tr("A short spoken line when work finishes or needs you.") },
                    prefs.sound_voice,
                    sounds,
                    |app, on, cx| {
                        app.panel_ui.preferences.sound_voice = on;
                        app.save_native_preferences();
                        app.claim_audio_speaker();
                        cx.notify();
                    },
                ))
                .when(!lite, |card| card.child(self.sound_volume(SoundBus::Voice, app, cx)))
                .child(self.appearance_switch(
                    app,
                    "Other sound effects",
                    if lite { tr("Off in Lite") } else { tr("Message sent and the needs-you chime.") },
                    prefs.sound_effects,
                    sounds,
                    |app, on, cx| {
                        app.panel_ui.preferences.sound_effects = on;
                        app.save_native_preferences();
                        app.claim_audio_speaker();
                        cx.notify();
                    },
                )))
                .child(card().child(self.appearance_switch(
                    app,
                    "Desktop notifications",
                    tr("While this window is in the background: a session finishes or needs you, an agent fails, or all of a session's agents end."),
                    prefs.desktop_notifications,
                    app.stress.is_none(),
                    |app, on, cx| {
                        app.panel_ui.preferences.desktop_notifications = on;
                        app.save_native_preferences();
                        cx.notify();
                    },
                )).child(hint(tr("Manage tarcsweb notification permissions in your system settings."))))
                .child(card().child(self.appearance_switch(
                    app,
                    "Push to my phone",
                    tr("When a session waits for you, or a long turn ends."),
                    settings.is_some_and(|s| s.ntfy.is_some()),
                    enabled,
                    |app, on, cx| app.set_server_setting("ntfy", json!(on), cx),
                ))
                .children(settings.and_then(|s| s.ntfy.as_ref()).map(|ntfy| {
                    let topic = ntfy.topic.clone();
                    let url = format!("{}/{}", ntfy.server.trim_end_matches('/'), topic);
                    div()
                        .flex().flex_col().items_start().gap(px(8.))
                        .child(hint(tr("Install the ntfy app on your phone and subscribe to this topic:")))
                        .child(div().flex().items_center().gap(px(6.))
                            .rounded(px(8.)).bg(p.soft).pl(px(10.)).pr(px(3.)).py(px(3.))
                            .child(div().font_family(CODE_FONT).text_size(px(14.)).truncate().child(topic.clone()))
                            .child(Button::new("copy-notification-topic").cursor_pointer()
                                .small().ghost().icon(IconName::Copy)
                                .text_color(p.muted)
                                .child(div().text_size(px(13.)).child(tr("Copy")))
                                .accessibility_label(tr("Copy topic"))
                                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(topic.clone())))))
                        .child(Button::new("open-notification-topic").cursor_pointer()
                            .small().link().label(tr("Open on your phone ↗"))
                            .text_color(p.ink)
                            .on_click(move |_, _, cx| cx.open_url(&url)))
                })));
                content
            }
            Pane::NewSessions => content.child(self.new_sessions(app, enabled, cx)),
            Pane::Terminal => content.child(self.terminal_integration(app)),
            Pane::FolderMenu => content.child(self.folder_integration(app, cx)),
            Pane::Tour => content.child(self.tour(app)),
        };
        content.into_any_element()
    }

    fn appearance_tiles(&self, app: &Desktop, current: &str, themes: bool) -> impl IntoElement {
        let p = app.palette;
        let desktop = self.desktop.downgrade();
        let options: &[(&str, f32, Option<Appearance>)] = if themes {
            &[
                ("System", 0., Some(Appearance::Light)),
                ("Light", 0., Some(Appearance::Light)),
                ("Dark", 0., Some(Appearance::Dark)),
                ("Carbon", 0., Some(Appearance::Carbon)),
            ]
        } else {
            &[
                ("Small", 18., None),
                ("Medium", 21., None),
                ("Large", 24., None),
                ("Extra large", 28., None),
            ]
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.field(
                app,
                if themes { tr("Theme") } else { tr("Text size") },
                if themes {
                    match current {
                        "Light" => tr("Warm paper"),
                        "Dark" => tr("Matte dark"),
                        "Carbon" => tr("Cool, near-black"),
                        _ => tr("Follows this device"),
                    }
                } else {
                    tr("Conversation, composer and reader.")
                },
            ))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .children(options.iter().enumerate().map(|(index, (name, size, theme))| {
                        let any_selected = options.iter().any(|(name, _, _)| *name == current);
                        let name = *name;
                        let selected = current == name;
                        let handles = self.tile_focus[if themes { 0..4 } else { 4..8 }].to_vec();
                        let focus = handles[index].clone().tab_stop(selected || (index == 0 && !any_selected));
                        let names: Vec<&'static str> = options.iter().map(|(name, _, _)| *name).collect();
                        let pick: Rc<dyn Fn(usize, &mut Window, &mut gpui::App)> = Rc::new({
                            let desktop = desktop.clone();
                            move |index, window, cx| {
                                let name = names[index];
                                let _ = desktop.update(cx, |app, cx| {
                                    if app.stress.is_some() {
                                        return;
                                    }
                                    if themes {
                                        app.panel_ui.preferences.theme = Some(name.to_ascii_lowercase());
                                    } else {
                                        app.panel_ui.preferences.size = Some(name.to_owned());
                                    }
                                    app.apply_native_appearance(window, cx);
                                    app.save_native_preferences();
                                });
                            }
                        });
                        let preview = div()
                            .rounded(px(8.))
                            .h(px(54.))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(p.soft)
                            .relative()
                            .overflow_hidden();
                        let preview = if let Some(theme) = theme {
                            let palette = Palette::new(*theme);
                            preview.child(
                                div()
                                    .absolute()
                                    .top(px(10.))
                                    .left(px(16.))
                                    .right(px(16.))
                                    .h(px(55.))
                                    .rounded(px(7.))
                                    .bg(palette.bg)
                                    .border_1()
                                    .border_color(palette.line)
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .p(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(5.))
                                            .items_center()
                                            .child(
                                                div()
                                                    .size(px(5.))
                                                    .rounded_full()
                                                    .bg(palette.accent),
                                            )
                                            .child(
                                                div()
                                                    .h(px(3.))
                                                    .w(px(23.))
                                                    .rounded_full()
                                                    .bg(palette.ink),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .ml(px(10.))
                                            .h(px(3.))
                                            .w(px(38.))
                                            .rounded_full()
                                            .bg(palette.line2),
                                    )
                                    .child(
                                        div()
                                            .ml(px(10.))
                                            .h(px(3.))
                                            .w(px(30.))
                                            .rounded_full()
                                            .bg(palette.line2),
                                    ),
                            )
                        } else {
                            preview.text_size(px(*size)).child("Aa")
                        };
                        div()
                            .id(name)
                            .role(Role::RadioButton)
                            .aria_label(tr(name))
                            .aria_toggled(if selected {
                                gpui::Toggled::True
                            } else {
                                gpui::Toggled::False
                            })
                            .track_focus(&focus)
                            .on_key_down(Self::rove(handles, index, pick.clone()))
                            .relative()
                            .child(self.in_view(&focus))
                            .cursor_pointer()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .p(px(5.))
                            .pb(px(8.))
                            .rounded(px(11.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(if selected { p.accent } else { p.line })
                            .when(selected, |tile| {
                                tile.border(px(1.5))
                                    .shadow(vec![crate::dock::coral_halo(p)])
                            })
                            .focus_visible(|tile| tile.shadow(Self::focus_ring(p)))
                            .child(
                                preview.when(name == "System", |preview| {
                                    preview.child(system_preview())
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(3.))
                                    .px(px(4.))
                                    .py(px(3.))
                                    .text_size(app.text_scale.size(TypeRole::Body) / 0.9)
                                    .text_color(if selected { p.ink } else { p.muted })
                                    .child(tr(name))
                                    .child(Self::tile_badge(p, selected)),
                            )
                            .on_click(move |_, window, cx| pick(index, window, cx))
                    })),
            )
    }

    fn font_options(
        &self,
        label: &'static str,
        current: &str,
        messages: bool,
        enabled: bool,
    ) -> AnyElement {
        let options = messages
            .then_some((tr("Same as app").to_owned(), json!("app")))
            .into_iter()
            .chain(FONT_CHOICES.iter().map(|choice| (choice.label.to_owned(), json!(choice.id))))
            .collect();
        picker(
            label,
            current,
            options,
            enabled,
            self.desktop.downgrade(),
            move |app, value, window, cx| {
                if app.stress.is_some() {
                    return;
                }
                let Some(value) = value.as_str() else { return };
                let prefs = &mut app.panel_ui.preferences;
                if messages {
                    prefs.message_font = Some(value.to_owned());
                } else {
                    prefs.font = Some(value.to_owned());
                }
                crate::theme::load_font_families(&[&prefs.app_font(), &prefs.message_font()], cx);
                app.apply_native_appearance(window, cx);
                app.save_native_preferences();
            },
        )
    }
}

fn keep_in_view(
    handle: FocusHandle,
    scroll: gpui::ScrollHandle,
    last: Rc<std::cell::RefCell<Option<FocusHandle>>>,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, _| {
            if !handle.is_focused(window) {
                if last.borrow().as_ref() == Some(&handle) {
                    last.borrow_mut().take();
                }
                return;
            }
            if !window.last_input_was_keyboard() || last.borrow().as_ref() == Some(&handle) {
                return;
            }
            *last.borrow_mut() = Some(handle.clone());
            let view = scroll.bounds();
            let margin = px(16.);
            let delta = if bounds.top() < view.top() + margin {
                bounds.top() - view.top() - margin
            } else {
                (bounds.bottom() - view.bottom() + margin).max(px(0.))
            };
            if delta != px(0.) {
                window.on_next_frame(move |window, _| {
                    let offset = scroll.offset();
                    scroll.set_offset(gpui::point(offset.x, (offset.y - delta).min(px(0.))));
                    window.refresh();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

#[derive(IntoElement)]
struct SettingsSwitch {
    desktop: WeakEntity<Desktop>,
    label: &'static str,
    hint: SharedString,
    on: bool,
    enabled: bool,
    palette: Palette,
    body: gpui::Pixels,
    meta: gpui::Pixels,
    flip: Rc<dyn Fn(&mut Desktop, bool, &mut Context<Desktop>)>,
    scroll: gpui::ScrollHandle,
    scrolled_to: Rc<std::cell::RefCell<Option<FocusHandle>>>,
}

impl RenderOnce for SettingsSwitch {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let p = self.palette;
        let focus = window
            .use_keyed_state((gpui::ElementId::from("settings-switch-focus"), SharedString::from(self.label)), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_stop(self.enabled);
        let ring = focus.is_focused(window) && window.last_input_was_keyboard();
        let (desktop, flip, on, enabled) = (self.desktop, self.flip, self.on, self.enabled);
        div()
            .id(self.label)
            .role(Role::Switch)
            .aria_label(tr(self.label))
            .aria_toggled(if on {
                gpui::accesskit::Toggled::True
            } else {
                gpui::accesskit::Toggled::False
            })
            .when(!enabled, |row| row.aria_description(tr("Unavailable")))
            .when(enabled, |row| row.track_focus(&focus))
            .relative()
            .flex()
            .items_center()
            .gap(px(16.))
            .when(enabled, |row| row.cursor_pointer())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(px(10.))
                    .gap_y(px(2.))
                    .child(div().text_size(self.body).line_height(px(22.)).child(tr(self.label)))
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .whitespace_normal()
                            .text_size(self.meta)
                            .line_height(px(19.))
                            .text_color(p.muted)
                            .child(self.hint),
                    ),
            )
            .child(SettingsSwitchTrack { label: self.label, palette: p, on, enabled, ring })
            .child(keep_in_view(focus, self.scroll, self.scrolled_to))
            .on_click(move |_, _, cx| {
                if enabled {
                    let _ = desktop.update(cx, |app, cx| flip(app, !on, cx));
                }
            })
    }
}

#[derive(IntoElement)]
struct SettingsSwitchTrack {
    label: &'static str,
    palette: Palette,
    on: bool,
    enabled: bool,
    ring: bool,
}

struct SwitchMotion {
    on: bool,
    from: f32,
    started: std::time::Instant,
}

impl SwitchMotion {
    fn knob(&self, now: std::time::Instant) -> f32 {
        let progress = (now.duration_since(self.started).as_secs_f32() / 0.180).min(1.);
        self.from + (f32::from(self.on) - self.from) * crate::dock::css_out(progress)
    }
}

impl RenderOnce for SettingsSwitchTrack {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let now = std::time::Instant::now();
        let state = window.use_keyed_state((gpui::ElementId::from("settings-switch"), gpui::SharedString::from(self.label)), cx, |_, _| {
            SwitchMotion { on: self.on, from: f32::from(self.on), started: now }
        });
        if state.read(cx).on != self.on {
            state.update(cx, |state, _| {
                state.from = state.knob(now);
                state.on = self.on;
                state.started = now;
            });
        }
        let motion = state.read(cx);
        let target = f32::from(self.on);
        let knob = if cx.reduce_motion() { target } else { motion.knob(now) };
        if (knob - target).abs() > f32::EPSILON {
            window.request_animation_frame();
        }
        let p = self.palette;
        let amount = if cx.reduce_motion() || motion.from == target {
            target
        } else {
            let progress = (now.duration_since(motion.started).as_secs_f32() / 0.140).min(1.);
            motion.from + (target - motion.from) * crate::dock::css_ease(progress)
        };
        let track = p.appearance.color("--track").unwrap_or(p.soft);
        div().relative().flex_none().w(px(34.)).h(px(20.)).rounded_full()
            .bg(track.blend(p.accent.opacity(amount)))
            .border_1().border_color(p.muted.opacity(1. - amount))
            .opacity(if self.enabled { 1. } else { 0.45 })
            .when(self.ring, |track| track.shadow(SettingsDialog::focus_ring(p)))
            .child(div().absolute().top(px(1.)).left(px(1. + 14. * knob))
                .size(px(16.)).rounded_full().bg(p.surface).shadow_sm())
    }
}

fn picker(
    label: &'static str,
    current: &str,
    options: Vec<(String, Value)>,
    enabled: bool,
    desktop: WeakEntity<Desktop>,
    apply: impl Fn(&mut Desktop, Value, &mut Window, &mut Context<Desktop>) + Copy + 'static,
) -> AnyElement {
    let current = current.to_owned();
    let font = matches!(label, "App" | "Messages");
    div()
        .flex()
        .when(font, |row| row.flex_col().flex_1().min_w_0().gap(px(6.)))
        .when(!font, |row| row.items_center().gap(px(12.)))
        .justify_between()
        .child(tr(label))
        .child(
            Button::new(label).cursor_pointer()
                .small()
                .outline()
                .when(font, |button| {
                    button.w_full().h(px(40.)).dropdown_caret(true)
                })
                .label(current.clone())
                .accessibility_label(format!("{}, {current}", tr(label)))
                .disabled(!enabled)
                .dropdown_menu(move |menu, _, _| {
                    options.iter().fold(menu, |menu, (name, value)| {
                        let desktop = desktop.clone();
                        let value = value.clone();
                        let label = if name == &current {
                            format!("✓ {name}")
                        } else {
                            name.clone()
                        };
                        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let _ =
                                desktop.update(cx, |app, cx| apply(app, value.clone(), window, cx));
                        }))
                    })
                }),
        )
        .into_any_element()
}

fn system_preview() -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        |bounds, (), window, _| {
            let origin = bounds.origin + gpui::point(px(16.), px(10.));
            let width = (bounds.size.width - px(32.)).max(px(0.));
            let height = px(54.);
            let dark = Palette::new(Appearance::Dark);
            let mut side = gpui::PathBuilder::fill();
            side.move_to(origin + gpui::point(width * 0.62, px(0.)));
            side.line_to(origin + gpui::point(width, px(0.)));
            side.line_to(origin + gpui::point(width, height));
            side.line_to(origin + gpui::point(width * 0.38, height));
            side.close();
            if let Ok(shape) = side.build() {
                window.paint_path(shape, dark.bg);
            }
            for (top, len, color) in [
                (10., 0.23, dark.ink),
                (22., 0.30, dark.line2),
                (31., 0.21, dark.line2),
            ] {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        origin + gpui::point(width * 0.65, px(top)),
                        gpui::size(width * len, px(3.)),
                    ),
                    color,
                ));
            }
        },
    )
    .absolute()
    .size_full()
    .top_0()
    .left_0()
}

pub(crate) fn background_grid(p: Palette, spacing: usize) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let color = if p.appearance == Appearance::Light {
                p.ink.opacity(0.045)
            } else {
                gpui::Hsla {
                    h: 0.,
                    s: 0.,
                    l: 1.,
                    a: 0.02,
                }
            };
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            for x in (0..width as usize).step_by(spacing) {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        bounds.origin + gpui::point(px(x as f32), px(0.)),
                        gpui::size(px(1.), bounds.size.height),
                    ),
                    color,
                ));
            }
            for y in (0..height as usize).step_by(spacing) {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        bounds.origin + gpui::point(px(0.), px(y as f32)),
                        gpui::size(bounds.size.width, px(1.)),
                    ),
                    color,
                ));
            }
        },
    )
    .absolute()
    .size_full()
    .top_0()
    .left_0()
}

fn choices(values: &[(&str, &str)]) -> Vec<(String, Value)> {
    values
        .iter()
        .map(|(label, value)| ((*label).to_owned(), json!(value)))
        .collect()
}

fn active_voice(settings: Option<&SettingsView>, recap: bool) -> &str {
    settings
        .and_then(|s| {
            if recap {
                s.recap_voice.as_ref()
            } else {
                s.call_voice.as_ref()
            }
        })
        .and_then(|voice| voice.as_deref())
        .unwrap_or("Default")
}

fn voice_options(app: &Desktop) -> Vec<(String, Value)> {
    let mut voices = vec![(tr("Default").to_owned(), Value::Null)];
    voices.extend(
        app.panel_ui
            .call_voices
            .iter()
            .map(|voice| (voice_label(voice), json!(voice))),
    );
    voices
}

fn voice_label(value: &str) -> String {
    if value == "Default" {
        return tr("Default").to_owned();
    }
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| format!("{}{}", first.to_uppercase(), chars.as_str()))
}

// Rows without data stay out, instead of showing a dash.
fn line(label: impl Into<SharedString>, value: Option<String>) -> Option<impl IntoElement> {
    let label = label.into();
    value.map(|value| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(label)
            .child(value)
    })
}
