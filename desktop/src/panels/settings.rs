use crate::i18n::{tr, trf};
use crate::{
    protocol::{
        ClientMessage, ConfigLanguage, DockState, LimitKey, ReplyStyle, SettingsPatch,
        SettingsView,
    },
    shell::{Desktop, SoundBus, WorkSound},
    theme::{Appearance, backdrop::Backdrop, CODE_FONT, FONT_CHOICES, FontChoice, Palette, TextScale, TypeRole},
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
use std::{cell::Cell, env, fs, path::PathBuf, rc::Rc};

pub(super) mod panes;
use panes::{Field, Help, caption, list};
pub(super) mod rebuild;

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct NativePreferences {
    theme: Option<String>,
    font: Option<String>,
    message_font: Option<String>,
    size: Option<String>,
    #[serde(alias = "plain_background", deserialize_with = "Backdrop::read")]
    pub(crate) backdrop: Backdrop,
    pub(crate) voice_input: bool,
    pub(super) disable_click_ripple: bool,
    // Swaps the robot above the composer for a trail of the last steps; its sounds keep their own switches.
    pub(crate) hide_robot: bool,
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
            backdrop: Backdrop::Grid,
            voice_input: true,
            disable_click_ripple: false,
            hide_robot: false,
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
            Some("forest") => Appearance::Forest,
            Some("kanagawa") => Appearance::Kanagawa,
            Some("flexoki") => Appearance::Flexoki,
            Some("gruvbox") => Appearance::Gruvbox,
            Some("nord") => Appearance::Nord,
            // Retired themes load as Dark.
            Some("midnight" | "ember") => Appearance::Dark,
            Some("mist") => Appearance::Mist,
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
    Integrations,
    #[default]
    Appearance,
    Text,
    Details,
    NewSessions,
    Context,
    Helpers,
    Alerts,
    Sounds,
    Voice,
    Account,
    Usage,
    Tour,
}

struct Section {
    title: &'static str,
    tabs: &'static [(Pane, &'static str)],
}

const PANES: &[Section] = &[
    Section { title: "General", tabs: &[(Pane::General, "System"), (Pane::Integrations, "Integrations")] },
    Section { title: "Appearance", tabs: &[(Pane::Appearance, "Theme"), (Pane::Text, "Text"), (Pane::Details, "Details")] },
    Section { title: "Sessions", tabs: &[(Pane::NewSessions, "New##tab"), (Pane::Context, "Context"), (Pane::Helpers, "Helpers")] },
    Section { title: "Sound & voice", tabs: &[(Pane::Alerts, "Alerts"), (Pane::Sounds, "Sounds"), (Pane::Voice, "Voice")] },
    Section { title: "Account", tabs: &[(Pane::Account, "Accounts"), (Pane::Usage, "Usage")] },
    Section { title: "Tour", tabs: &[(Pane::Tour, "Tour")] },
];

impl Pane {
    fn section(self) -> usize {
        PANES.iter().position(|s| s.tabs.iter().any(|(tab, _)| *tab == self)).unwrap()
    }

    pub(super) fn title(self) -> &'static str {
        tr(PANES[self.section()].title)
    }

    pub(super) fn tab_title(self) -> &'static str {
        tr(PANES[self.section()].tabs.iter().find(|(tab, _)| *tab == self).unwrap().1)
    }

    pub(super) fn capture(name: &str) -> Option<Self> {
        Some(match name {
            "general" | "language" | "system" | "general:system" => Self::General,
            "desktop" | "terminal" | "folders" | "integrations" | "general:integrations" => Self::Integrations,
            "appearance" | "controls" | "theme" | "appearance:theme" => Self::Appearance,
            "text" | "appearance:text" => Self::Text,
            "details" | "appearance:details" => Self::Details,
            "sessions" | "new" | "sessions:new" => Self::NewSessions,
            "context" | "sessions:context" => Self::Context,
            "helpers" | "sessions:helpers" => Self::Helpers,
            "sound" | "notifications" | "notifications:phone" | "alerts" | "sound:alerts" => Self::Alerts,
            "sounds" | "sound:sounds" => Self::Sounds,
            "voice" | "sound:voice" => Self::Voice,
            "account" | "account:open" | "account:add" | "accounts" | "account:accounts" => Self::Account,
            "usage" | "account:usage" => Self::Usage,
            "tour" => Self::Tour,
            _ => return None,
        })
    }

    fn icon(self) -> gpui_component::Icon {
        let path = match self {
            Self::General | Self::Integrations => "M3.8 2.4h6.4a2 2 0 0 1 2 2v5.2a2 2 0 0 1-2 2H3.8a2 2 0 0 1-2-2V4.4a2 2 0 0 1 2-2zM1.8 5h10.4",
            Self::Account | Self::Usage => "M7 6.6a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8zM2.6 12.2c.5-2.4 2.2-3.8 4.4-3.8s3.9 1.4 4.4 3.8",
            Self::NewSessions | Self::Context | Self::Helpers => "M4.2 1.8h5.6a2.4 2.4 0 0 1 2.4 2.4v5.6a2.4 2.4 0 0 1-2.4 2.4H4.2a2.4 2.4 0 0 1-2.4-2.4V4.2a2.4 2.4 0 0 1 2.4-2.4zM7 4.6v4.8M4.6 7h4.8",
            Self::Alerts | Self::Sounds | Self::Voice => "M3.5 9.6V6.4a3.5 3.5 0 0 1 7 0v3.2l1.1 1.3H2.4zM5.8 12.4h2.4",
            Self::Appearance | Self::Text | Self::Details => return gpui_component::Icon::empty().data(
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
    active_tabs: Vec<Pane>,
    tab_focus: [FocusHandle; 3],
    target: Option<Field>,
    revealed: Rc<Cell<bool>>,
    tour_focus: [FocusHandle; 13],
    // Theme, text size, background and reply style each have one tab stop.
    tile_focus: [FocusHandle; 14 + Backdrop::OPTIONS.len() + 2],
    scrolled_to: Rc<std::cell::RefCell<Option<FocusHandle>>>,
    pane_scroll: gpui::ScrollHandle,
    pane_changed: Option<std::time::Instant>,
    provider: crate::protocol::Provider,
    pub(super) folder_wanted: Option<bool>,
    pub(super) sign_out_account: Option<&'static str>,
    pub(super) sign_out_cancel: FocusHandle,
    work_volume: Entity<SliderState>,
    voice_volume: Entity<SliderState>,
    desktop_updates: rebuild::DesktopUpdates,
}

fn setting_meta_size() -> gpui::Pixels {
    px(13.)
}

impl Desktop {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(None, window, cx);
    }

    pub(super) fn open_settings_at(&mut self, field: Option<Field>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = field {
            self.panel_ui.settings_pane.set(field.pane);
        }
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
        self.begin_dialog_scrim(0.14, cx);
        let view = cx.new(|cx: &mut Context<SettingsDialog>| {
            cx.observe(&desktop, move |view, desktop, cx| {
                if capture_phone && view.pane == Pane::Alerts {
                    view.pane_scroll.scroll_to_bottom();
                }
                if view.folder_wanted.is_some()
                    && view.folder_wanted == desktop.read(cx).panel_ui.integrations.folder_installed()
                {
                    view.folder_wanted = None;
                }
                if view.pane == Pane::Integrations {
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
            if field.is_some() {
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1600)).await;
                    let _ = view.update(cx, |view, cx| {
                        view.target = None;
                        cx.notify();
                    });
                }).detach();
            }
            SettingsDialog {
                desktop,
                login_code,
                accounts_ui: super::claude_accounts::AccountsUi::new(self.panel_ui.account_wanted.take(), window, cx),
                pane: self.panel_ui.settings_pane.get(),
                active_tabs: PANES.iter().map(|s| s.tabs[0].0).collect(),
                tab_focus: std::array::from_fn(|_| cx.focus_handle()),
                target: field,
                revealed: Rc::default(),
                pane_focus,
                tour_focus: std::array::from_fn(|_| cx.focus_handle()),
                tile_focus: std::array::from_fn(|_| cx.focus_handle()),
                scrolled_to: Rc::default(),
                pane_scroll,
                pane_changed: None,
                provider: if field == Some(Field::SPEED) {
                    crate::protocol::Provider::Codex
                } else {
                    crate::protocol::Provider::Claude
                },
                folder_wanted: None,
                sign_out_account: None,
                sign_out_cancel: cx.focus_handle(),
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
                            view.switch_pane(Pane::General, cx);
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
        if !matches!(self.panel_ui.settings_pane.get(), Pane::Appearance | Pane::Text | Pane::Details | Pane::Tour | Pane::Alerts | Pane::Sounds) {
            let view = view.clone();
            window.defer(cx, move |_, cx| {
                view.update(cx, |view, cx| view.request_pane_data(cx))
            });
        }
        window.open_dialog(cx, move |dialog, window, cx| {
            if first_render.replace(false) {
                let pane = view.read(cx);
                pane.pane_focus[pane.pane.section()].clone().focus(window, cx);
            }
            crate::theme::dialog::present(dialog, window, cx)
                .close_button(false)
                .p(px(0.))
                .rounded(px(16.))
                .border_color(view.read(cx).desktop.read(cx).palette.line)
                .width(px(1040.).min(window.viewport_size().width - px(32.)))
                .child(view.clone())
        });
        cx.notify();
    }

    pub(crate) fn begin_dialog_scrim(&mut self, strength: f32, cx: &mut Context<Self>) {
        crate::theme::dialog::scrim_strength(strength, cx);
    }

    pub(crate) fn render_settings_scrim(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let open = window.has_active_dialog(cx);
        let rest = self.chrome_scrim(0.14);
        let (progress, strength) = crate::theme::dialog::scrim_frame(open, rest, window, cx)?;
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
        let resting = !crate::theme::dialog::scrim_active(cx);
        Theme::update(cx, |theme| {
            theme.font_family = font;
            if resting {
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
            .child(div().text_size(self.text_scale.size(TypeRole::Body)).child(tr(Field::RELAY.label)))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().flex_1().min_w_0().child(Input::new(input).w_full().readonly(!enabled).aria_label(tr(Field::RELAY.label))))
                .child(Button::new("save-link-relay").primary().child(tr("Save"))
                    .disabled(!enabled || input.read(cx).value().trim() == relay)
                    .on_click(save))))
    }

    // Saves the view engine and opens it; the server answers with engine-switch-result.
    fn switch_engine(&mut self, mode: crate::protocol::OpenMode, cx: &mut Context<Self>) {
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
        let title = self.pane.title();
        let section = self.pane.section();
        let tabs = PANES[section].tabs;
        self.active_tabs[section] = self.pane;
        div()
            .id("settings")
            .role(Role::Group)
            .aria_label(tr("Settings"))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .flex()
            .relative()
            // Follows the screen up to 900px, so tall screens show whole panes instead of a cut list.
            .h(px(900.).min(window.viewport_size().height - px(96.)))
            .font_family(app.panel_ui.preferences.app_font())
            .child(
                div()
                    .w(px(200.))
                    .px(px(12.))
                    .py(px(20.))
                    .bg(p.bg)
                    .rounded_l(px(15.))
                    .border_r_1()
                    .border_color(p.line)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div()
                        .id("settings-panes")
                        .role(Role::TabList)
                        .aria_label(tr("Settings panes"))
                        .flex().flex_col().flex_1().min_h_0().gap(px(2.))
                        .overflow_y_scroll()
                        .children(PANES.iter().enumerate().map(|(index, item)| {
                            let pane = self.active_tabs[index];
                            let selected = section == index;
                            let label = tr(item.title);
                            div()
                                .id(item.title)
                                .role(Role::Tab)
                                .aria_label(label)
                                .aria_selected(selected)
                                .track_focus(&self.pane_focus[index].clone().tab_stop(selected))
                                .cursor_pointer()
                                .flex().items_center().flex_none().h(px(36.))
                                .px(px(10.)).gap(px(10.)).rounded(px(9.))
                                .text_size(px(14.)).text_color(if selected { p.ink } else { p.muted })
                                .when(selected, |row| row.bg(p.soft))
                                .hover(|row| row.bg(p.hover))
                                .focus_visible(|row| row.shadow(Self::focus_ring(p)))
                                .child(pane.icon().size(px(16.)))
                                .child(label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.pane_focus[index].focus(window, cx);
                                    view.switch_pane(pane, cx);
                                }))
                                .on_action(cx.listener(move |view, _: &gpui_component::dialog::Confirm, _, cx| {
                                    view.switch_pane(pane, cx);
                                    cx.stop_propagation();
                                }))
                                .on_key_down(cx.listener(
                                    move |view, event: &gpui::KeyDownEvent, window, cx| {
                                        let next = match event.keystroke.key.as_str() {
                                            "up" | "left" => (index + PANES.len() - 1) % PANES.len(),
                                            "down" | "right" => (index + 1) % PANES.len(),
                                            "home" => 0,
                                            "end" => PANES.len() - 1,
                                            _ => return,
                                        };
                                        view.pane_focus[next].focus(window, cx);
                                        view.switch_pane(view.active_tabs[next], cx);
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                ))
                        })))
                    .child(div().my(px(6.)).h(px(1.)).bg(p.line))
                    .child(Button::new("settings-quit").cursor_pointer()
                        .ghost().w_full().h(px(36.)).rounded(px(9.)).px(px(10.)).justify_start().gap(px(10.)).text_color(p.muted)
                        .child(crate::dock::path_icon(14, "M7 1.8v4.7M4.3 3.4a4.4 4.4 0 1 0 5.4 0").size(px(16.)))
                        .child(div().flex_1().min_w_0().text_size(px(14.)).child(tr("Quit tarcsweb…")))
                        .tooltip(tr("Quit tarcsweb…")).accessibility_label(tr("Quit tarcsweb…"))
                        .on_click(cx.listener(|view, _, window, cx| {
                            window.close_dialog(cx);
                            view.desktop.update(cx, |app, cx| app.confirm_quit(window, cx));
                        }))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    // GPUI clips children to a rectangle, so each filled layer follows the dialog's 16px corner inside its 1px border.
                    .bg(p.surface)
                    .rounded_r(px(15.))
                    .child(div().flex_none().px(px(34.)).pt(px(28.)).relative()
                        .child(div().absolute().bottom_0().left_0().right_0().h(px(1.)).bg(p.line))
                        .child(div().flex().items_center().min_h(px(30.)).gap(px(12.)).pr(px(36.)).mb(px(16.))
                            .child(div().flex_1().min_w_0().flex().child(match self.where_saved(app) {
                                Some(saved) => Help { palette: p, label: title, hint: saved.into(), heading: Some(22.) }.into_any_element(),
                                None => div().text_size(px(22.)).font_weight(gpui::FontWeight::SEMIBOLD).child(title).into_any_element(),
                            }))
                            .children(app.panel_ui.settings_request.is_some().then(|| tr("Saving…").to_owned())
                                .or_else(|| app.panel_ui.settings_result.clone()).map(|text| {
                                    div().id("settings-status").role(Role::Status).text_size(px(13.)).text_color(p.muted).child(text)
                                }))
                            .when(self.pane == Pane::Tour, |head| head.child(self.start_tour(app))))
                        .when(tabs.len() > 1, |head| head.child(
                            div().id("settings-tabs").role(Role::TabList).aria_label(title)
                                .flex().gap(px(22.)).children(tabs.iter().enumerate().map(|(index, &(pane, name))| {
                                    let selected = pane == self.pane;
                                    div().id(("settings-tab", index)).role(Role::Tab)
                                        .aria_label(tr(name)).aria_selected(selected)
                                        .track_focus(&self.tab_focus[index].clone().tab_stop(selected))
                                        .cursor_pointer().px(px(2.)).pb(px(11.)).text_size(px(14.)).line_height(px(20.))
                                        .text_color(if selected { p.ink } else { p.muted })
                                        .border_b_2().border_color(if selected { p.accent } else { p.line.opacity(0.) })
                                        .hover(|tab| tab.text_color(p.ink))
                                        .focus_visible(|tab| tab.shadow(Self::focus_ring(p)))
                                        .child(tr(name))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.tab_focus[index].focus(window, cx);
                                            view.switch_pane(pane, cx);
                                        }))
                                        .on_key_down(cx.listener(move |view, event: &gpui::KeyDownEvent, window, cx| {
                                            let next = match event.keystroke.key.as_str() {
                                                "left" => (index + tabs.len() - 1) % tabs.len(),
                                                "right" => (index + 1) % tabs.len(),
                                                "home" => 0,
                                                "end" => tabs.len() - 1,
                                                _ => return,
                                            };
                                            view.tab_focus[next].focus(window, cx);
                                            view.switch_pane(tabs[next].0, cx);
                                            cx.stop_propagation();
                                        }))
                                }))
                        )))
                    .child(div().relative().flex().flex_col().flex_1().min_h_0().child(
                        div()
                            .id("settings-main")
                            .role(Role::TabPanel)
                            .aria_label(self.pane.tab_title())
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .bg(p.surface)
                            .rounded_r(px(15.))
                            .relative().top(px(3. * (1. - progress))).opacity(progress)
                            .track_scroll(&self.pane_scroll)
                            .overflow_y_scroll()
                            .px(px(34.)).py(px(24.))
                            .child(self.render_pane(app, window, cx)),
                    ).child(div().absolute().bottom_0().left_0().right(px(16.)).h(px(32.))
                        .child(crate::dock::menu_bottom_fade(self.pane_scroll.clone(), p.surface, 32.)))),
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
        if self.pane == Pane::Sounds {
            self.desktop
                .update(cx, |app, cx| app.stop_sound_preview(cx));
        }
        if self.pane == Pane::Voice {
            self.desktop.update(cx, |app, cx| app.cancel_call_voice_preview(cx));
        }
        if self.pane == Pane::Integrations {
            self.folder_wanted = None;
            self.desktop.update(cx, |app, _| app.panel_ui.integrations.clear_preview());
        }
        self.sign_out_account = None;
        self.accounts_ui.reset();
        self.target = None;
        self.pane = pane;
        self.pane_changed = Some(std::time::Instant::now());
        self.pane_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.request_pane_data(cx);
        cx.notify();
    }

    fn sound_volume(&self, bus: SoundBus, app: &Desktop, cx: &Context<Self>) -> impl IntoElement {
        let enabled = app.stress.is_none() && !app.lite_mode();
        let (label, slider, id) = match bus {
            SoundBus::Work => (tr(Field::WORK_VOLUME.label), &self.work_volume, "work-sound-preview"),
            SoundBus::Voice => (tr(Field::VOICE_VOLUME.label), &self.voice_volume, "voice-sound-preview"),
        };
        let SliderValue::Single(volume) = slider.read(cx).value() else {
            unreachable!()
        };
        let playing = app.previewing_sound(bus, None);
        div()
            .flex()
            .items_center()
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
                            .when(bus == SoundBus::Voice, |row| row
                                .aria_description(tr("Also sets voice recaps and sound effects."))
                                .tooltip(|window, cx| crate::theme::Tip::new(tr("Also sets voice recaps and sound effects.")).build(window, cx)))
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

    fn background_tiles(&self, app: &Desktop) -> impl IntoElement {
        let p = app.palette;
        let carbon = p.appearance == Appearance::Carbon;
        let base = app.stress.is_none();
        let allowed = move |kind: Backdrop| base && !(carbon && kind == Backdrop::Grid);
        let desktop = self.desktop.downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().grid().grid_cols(3).gap(px(10.)).children(
                    Backdrop::OPTIONS.into_iter().enumerate().map(|(index, (kind, name, tip))| {
                            let desktop = desktop.clone();
                            let enabled = allowed(kind);
                            let selected = app.panel_ui.preferences.backdrop == kind;
                            let help = tr(tip);
                            let handles = self.tile_focus[14..14 + Backdrop::OPTIONS.len()].to_vec();
                            let focus = handles[index].clone().tab_stop(selected);
                            let pick: Rc<dyn Fn(usize, &mut Window, &mut gpui::App)> = Rc::new(move |index, _, cx| {
                                if allowed(Backdrop::OPTIONS[index].0) {
                                    let _ = desktop.update(cx, |app, cx| {
                                        app.panel_ui.preferences.backdrop = Backdrop::OPTIONS[index].0;
                                        app.save_native_preferences();
                                        cx.notify();
                                    });
                                }
                            });
                            div()
                                .id(name)
                                .role(Role::RadioButton)
                                .aria_description(help)
                                .tooltip(move |window, cx| crate::theme::Tip::new(help).build(window, cx))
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
                                .min_w_0()
                                .border_1()
                                .border_color(if selected { p.accent } else { p.line })
                                .when(selected, |tile| {
                                    tile.border(px(1.5))
                                        .shadow(vec![crate::dock::coral_halo(p)])
                                })
                                .when(!enabled, |tile| tile.opacity(0.45))
                                .rounded(px(12.))
                                .bg(p.soft)
                                .p(px(5.)).pb(px(9.))
                                .when(enabled, |tile| tile.cursor_pointer())
                                .child(
                                    div()
                                        .relative()
                                        .overflow_hidden()
                                        .h(px(54.))
                                        .rounded(px(8.))
                                        .bg(p.bg)
                                        .child(BackdropPreview { kind, palette: p }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .px(px(6.))
                                        .pt(px(8.)).items_center()
                                        .text_size(px(13.5)).line_height(px(18.))
                                        .text_color(p.ink)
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

            .child(
                div()
                    .id("reply-style")
                    .role(Role::Group)
                    .aria_label(tr("Reply style"))
                    .flex()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded(px(10.))
                    .bg(p.hover)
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
                            let help = match option {
                                ReplyStyle::Summary => tr("Full answers, with a TL;DR on top of long ones."),
                                _ => tr("Short answers. Click an underlined phrase to grow it in place."),
                            };
                            let desktop = desktop.clone();
                            let handles = self.tile_focus[14 + Backdrop::OPTIONS.len()..].to_vec();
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
                                .aria_description(help)
                                .tooltip(move |window, cx| crate::theme::Tip::new(help).build(window, cx))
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
                                .h(px(28.))
                                .px(px(12.))
                                .rounded(px(7.))
                                .text_size(px(13.))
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
        if self.pane == Pane::Integrations {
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
                Pane::Voice => {
                    app.request(ClientMessage::CallVoicesLoad);
                }
                Pane::NewSessions => {
                    app.request(ClientMessage::ClaudeModels { account_id: None });
                    if self.provider == crate::protocol::Provider::Codex {
                        app.request(ClientMessage::CodexModels);
                    }
                    app.request(ClientMessage::CodexCheck);
                    app.request(ClientMessage::CodexAgentFast { session_id: None });
                }
                Pane::Context | Pane::Helpers => {
                    app.request(ClientMessage::ClaudeModels { account_id: None });
                    app.request(ClientMessage::CodexModels);
                }
                Pane::Integrations => {
                    app.panel_ui.integrations.clear_preview();
                    app.request(ClientMessage::TerminalHooksLoad);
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
        let p = app.palette;
        let lite = app.lite_mode();
        let content = match self.pane {
            Pane::Appearance => {
                let theme = if prefs.follows_system() { tr("System") } else { p.appearance.label() };
                self.grid()
                    .child(self.highlight(app, Field::THEME, self.group(app, "Theme")
                        .child(self.appearance_tiles(app, theme, true))))
                    .child(self.highlight(app, Field::BACKGROUND, self.group(app, "Background")
                        .child(self.background_tiles(app))))
            }
            Pane::Text => self.grid()
                .child(self.group(app, "Fonts").child(list(app)
                    .child(self.labeled(app, Field::FONT).child(self.font_options(
                        "App", prefs.app_font_choice().label, false, app.stress.is_none())))
                    .child(self.labeled(app, Field::MESSAGES).child(self.font_options(
                        "Messages", FontChoice::find(prefs.message_font.as_deref())
                            .map_or(tr("Same as app"), |choice| choice.label), true, app.stress.is_none())))))
                .child(self.group(app, "Reading").child(list(app)
                    .child(self.labeled(app, Field::SIZE).child(self.appearance_tiles(
                        app, prefs.size.as_deref().unwrap_or("Medium"), false)))
                    .child(self.labeled(app, Field::REPLIES).child(self.reply_options(app))))),
            Pane::Details => self.group(app, "Details").child(list(app)
                    .child(self.setting(app, Field::ROBOT).child(self.appearance_switch(
                        app, Field::ROBOT.label,
                        tr("Off shows a trail of the last steps instead. Robot sounds have their own switches."),
                        !prefs.hide_robot, app.stress.is_none(),
                        |app, on, cx| {
                            app.panel_ui.preferences.hide_robot = !on;
                            app.save_native_preferences();
                            cx.notify();
                        },
                    )))
                    .child(self.setting(app, Field::RIPPLE)
                        .child(self.appearance_switch(
                            app,
                            Field::RIPPLE.label,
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
                    .child(self.setting(app, Field::CURSOR).child(self.appearance_switch(
                        app, Field::CURSOR.label, tr("Available only on the web."), false, false, |_, _, _| {},
                    )))),
            Pane::General => self.grid()
                .child(self.languages(app, enabled))
                .child(self.group(app, "This computer").child(list(app)
                    .child(self.setting(app, Field::RELAY).children(app.link_relay_field(cx.listener(|view, _, _, cx| {
                        view.desktop.update(cx, |app, cx| app.save_link_relay(cx));
                    }), cx)))
                    .child(self.setting(app, Field::AWAKE).child(self.appearance_switch(
                        app,
                        Field::AWAKE.label,
                        tr("While a session or its agents are working, tarcsweb keeps the screen on and stops the computer from sleeping. Normal power settings return once everything is idle."),
                        settings.and_then(|s| s.keep_awake).unwrap_or(true),
                        enabled,
                        |app, on, cx| app.set_server_setting("keepAwake", json!(on), cx),
                    )))
                    .child(self.setting(app, Field::LITE)
                        .child(self.appearance_switch(
                            app,
                            Field::LITE.label,
                            if settings.is_some_and(|s| s.perf_forced) {
                                tr("Set by CW_PROFILE when the server started.")
                            } else {
                                tr("Turns off extras so the app stays fast on slower machines. Applies to every window.")
                            },
                            lite,
                            enabled && !settings.is_some_and(|s| s.perf_forced),
                            |app, on, cx| app.set_server_setting("perf", json!(if on { "lite" } else { "standard" }), cx),
                        )),
                    )))
                .when_some(settings.and_then(|s| s.engines.as_ref()), |content, engines| {
                    let current = settings.and_then(|s| s.open_mode.as_ref());
                    let here = current == Some(&crate::protocol::OpenMode::Native);
                    let open = current.filter(|mode| engines.iter().any(|e| e.available && e.mode == **mode)).cloned();
                    let tiles = div().grid().grid_cols(2).gap(px(12.))
                        .children(engines.iter().enumerate().map(|(i, engine)| {
                            let mode = engine.mode.clone();
                            let selected = current == Some(&mode);
                            Button::new(("view-engine", i)).outline().cursor_pointer()
                                .w_full().h(px(54.)).rounded(px(10.)).justify_between()
                                .bg(p.surface).border_color(if selected { p.accent } else { p.line })
                                .disabled(!enabled || !engine.available)
                                .accessibility_label(crate::engine::label(&mode))
                                .child(div().text_size(px(13.5)).child(crate::engine::label(&mode)))
                                .child(Self::tile_badge(p, selected))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.desktop.update(cx, |app, cx| app.switch_engine(mode.clone(), cx));
                                }))
                        }));
                    content.child(self.group(app, "View engine").child(list(app)
                        .child(self.setting(app, Field::ENGINE).child(tiles)
                            .child(div().flex().items_center().gap(px(12.))
                                .child(Button::new("open-engine").primary()
                                    .cursor_pointer().h(px(34.)).label(tr("Open now")).disabled(!enabled || here || open.is_none())
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        if let Some(mode) = &open {
                                            view.desktop.update(cx, |app, cx| app.switch_engine(mode.clone(), cx));
                                        }
                                    })))
                                .when(here, |row| row.child(panes::hint(app, tr("Already open here")))))
                        .children(engines.iter().filter(|engine| !engine.available).map(|engine| {
                            panes::hint(
                                app,
                                format!(
                                    "{}: {}",
                                    crate::engine::label(&engine.mode),
                                    engine.reason.as_deref().unwrap_or(tr("Not available here."))
                                ),
                            )
                        })))
                        .child(self.setting(app, Field::ASK_ENGINE).child(self.appearance_switch(
                            app,
                            Field::ASK_ENGINE.label,
                            tr("The desktop app shows the engine chooser each time it starts, instead of opening the saved engine."),
                            settings.and_then(|s| s.ask_engine).unwrap_or(false),
                            enabled,
                            |app, on, cx| app.set_server_setting("askEngine", json!(on), cx),
                        )))))
                }),
            // The two single-toggle groups share a row when the pane is wide enough for both.
            Pane::Integrations => self.grid()
                .child(div().flex().flex_wrap().items_start().gap_x(px(16.)).gap_y(px(28.))
                    .child(self.group(app, "Terminal sessions").flex_1().min_w(px(280.))
                        .child(self.highlight(app, Field::TERMINAL, div().child(self.terminal_integration(app)))))
                    .child(self.group(app, "Folder menu").flex_1().min_w(px(280.))
                        .child(self.highlight(app, Field::FOLDER, self.folder_integration(app, cx)))))
                .child(self.group(app, "Content providers").child(crate::content::ProvidersSection {
                    desktop: self.desktop.downgrade(),
                    palette: app.palette,
                    enabled: app.store.connected() && app.stress.is_none(),
                    scale: app.text_scale,
                }))
                .child(self.group(app, "Desktop app").child(self.highlight(app, Field::DESKTOP,
                    self.desktop_updates_section(app, cx)))),
            Pane::Account => div().child(self.accounts(app, window, cx)),
            Pane::Usage => {
                let usage = app
                    .panel_ui
                    .usage
                    .as_ref()
                    .filter(|(id, _)| app.is_selected(id))
                    .map(|(_, usage)| usage);
                let context = usage.and_then(|usage| usage.ctx.as_ref());
                let mut usage_rows = list(app)
                    .children(line(app, tr("Context used"), context.map(|ctx| {
                        trf("{pct}% · {used} / {max} tokens", &[
                            ("pct", &format!("{:.0}", ctx.pct)),
                            ("used", &format!("{:.0}", ctx.used)),
                            ("max", &format!("{:.0}", ctx.max)),
                        ])
                    })))
                    .children(line(app,
                        tr("API-equivalent cost"),
                        usage
                            .and_then(|usage| usage.cost)
                            .map(|cost| format!("${cost:.2}")),
                    ))
                    .children(line(app,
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
                                    .children(line(app, tr(label), window.pct.map(|pct| trf("{pct}% used", &[("pct", &format!("{pct:.0}"))]))));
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
                        usage_rows = usage_rows.children(line(app,
                            label,
                            Some(trf("{pct}% used", &[("pct", &format!("{:.0}", window.used_percent))])),
                        ));
                    }
                }
                let empty = usage_rows.is_empty();
                self.group(app, "Usage").child(usage_rows.when(empty, |rows| {
                    rows.child(panes::row().child(panes::hint(app, tr("No usage yet. Numbers show up once the open session has run."))))
                }))
            }
            Pane::Voice => self.voice(app, enabled),
            Pane::Context | Pane::Helpers => self.context_settings(app, enabled),
            Pane::Sounds => {
                let sounds = app.stress.is_none() && !lite;
                let work = prefs.work_sound();
                let desktop = self.desktop.downgrade();
                let playing = app.previewing_sound(SoundBus::Work, Some(work));
                self.grid()
                    .child(self.group(app, "While agents work").child(list(app)
                    .child(self.setting(app, Field::WORK)
                        .child(div().flex().items_center().gap(px(8.))
                            .child(Button::new("working-sound").cursor_pointer()
                                .outline()
                                .tooltip(if lite { tr("Off in Lite") } else { work.hint() })
                                .bg(p.surface).rounded(px(10.))
                                .w(px(220.)).h(px(34.))
                                .text_size(px(13.5))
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
                                                .id(("sound-option", choice as usize))
                                                .aria_description(choice.hint())
                                                .tooltip(move |window, cx| crate::theme::Tip::new(choice.hint()).build(window, cx))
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
                                row.child(Button::new("preview-work-choice").cursor_pointer().outline().h(px(34.))
                                    .label(if playing { tr("Stop") } else { tr("Preview") })
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.desktop.update(cx, |app, cx| app.preview_sound(SoundBus::Work, Some(work), cx));
                                    })))
                            })))
                    .when(!lite, |pane| pane.child(self.labeled(app, Field::WORK_VOLUME).child(self.sound_volume(SoundBus::Work, app, cx))))))
                    .child(self.group(app, "Robot").child(list(app)
                    .child(self.setting(app, Field::VOICE).child(self.appearance_switch(
                    app,
                    Field::VOICE.label,
                    if lite { tr("Off in Lite") } else { tr("A short spoken line when work finishes or needs you.") },
                    prefs.sound_voice,
                    sounds,
                    |app, on, cx| {
                        app.panel_ui.preferences.sound_voice = on;
                        app.save_native_preferences();
                        app.claim_audio_speaker();
                        cx.notify();
                    },
                )))
                .when(!lite, |pane| pane.child(self.labeled(app, Field::VOICE_VOLUME).child(self.sound_volume(SoundBus::Voice, app, cx))))
                .child(self.setting(app, Field::EFFECTS).child(self.appearance_switch(
                    app,
                    Field::EFFECTS.label,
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
                ))
            }
            Pane::Alerts => self.group(app, "Alerts").child(list(app)
                .child(self.setting(app, Field::NOTICES).child(self.appearance_switch(
                    app,
                    Field::NOTICES.label,
                    format!("{} {}", tr("While this window is in the background: a session finishes or needs you, an agent fails, or all of a session's agents end."), tr("Manage tarcsweb notification permissions in your system settings.")),
                    prefs.desktop_notifications,
                    app.stress.is_none(),
                    |app, on, cx| {
                        app.panel_ui.preferences.desktop_notifications = on;
                        app.save_native_preferences();
                        cx.notify();
                    },
                )))
                .child(self.setting(app, Field::PHONE).child(self.appearance_switch(
                    app,
                    Field::PHONE.label,
                    format!("{} {}", tr("When a session waits for you, or a long turn ends."), tr("Install the ntfy app on your phone and subscribe to this topic:")),
                    settings.is_some_and(|s| s.ntfy.is_some()),
                    enabled,
                    |app, on, cx| app.set_server_setting("ntfy", json!(on), cx),
                ))
                .children(settings.and_then(|s| s.ntfy.as_ref()).map(|ntfy| {
                    let topic = ntfy.topic.clone();
                    let url = format!("{}/{}", ntfy.server.trim_end_matches('/'), topic);
                    div()
                        .flex().flex_col().items_start().gap(px(8.))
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
                })))),
            Pane::NewSessions => self.new_sessions(app, enabled, cx),
            Pane::Tour => self.tour(app),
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
                ("Forest", 0., Some(Appearance::Forest)),
                ("Kanagawa", 0., Some(Appearance::Kanagawa)),
                ("Flexoki", 0., Some(Appearance::Flexoki)),
                ("Gruvbox", 0., Some(Appearance::Gruvbox)),
                ("Nord", 0., Some(Appearance::Nord)),
                ("Mist", 0., Some(Appearance::Mist)),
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
            .child(
                div().grid().grid_cols(4).gap(px(12.))
                    .children(options.iter().enumerate().map(|(index, (name, size, theme))| {
                        let matches = |name: &'static str| if themes { tr(name) == current } else { name == current };
                        let any_selected = options.iter().any(|(name, _, _)| matches(name));
                        let name = *name;
                        let selected = matches(name);
                        let help = if themes {
                            match name {
                                "Light" => tr("Warm paper"),
                                "Dark" => tr("Matte dark"),
                                "Carbon" => tr("Cool, near-black"),
                                "Forest" => tr("Deep green with a lime accent"),
                                "Kanagawa" => tr("Warm ink with a muted red accent"),
                                "Flexoki" => tr("Inky black with an orange accent"),
                                "Gruvbox" => tr("Soft retro brown with an orange accent"),
                                "Nord" => tr("Arctic slate with a frost accent"),
                                "Mist" => tr("Cool grey with a teal accent"),
                                _ => tr("Follows this device"),
                            }
                        } else {
                            tr("Conversation, composer and reader.")
                        };
                        let handles = self.tile_focus[if themes { 0..10 } else { 10..14 }].to_vec();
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
                            .h(px(if themes { 54. } else { 62. }))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(p.soft)
                            .relative()
                            .overflow_hidden();
                        let preview = if let Some(theme) = theme {
                            let palette = Palette::new(*theme);
                            let bg = if name == "System" {
                                gpui::linear_gradient(115.,
                                    gpui::linear_color_stop(palette.bg, 0.499),
                                    gpui::linear_color_stop(Palette::new(Appearance::Dark).bg, 0.501))
                            } else {
                                palette.bg.into()
                            };
                            preview.items_start().pt(px(8.)).child(
                                div().relative().w_full().mx(px(12.)).h(px(60.)).rounded(px(8.))
                                    .bg(bg).border_1().border_color(palette.line)
                                    .pl(px(22.)).pt(px(10.)).flex().flex_col().gap(px(5.))
                                    .child(div().absolute().left(px(9.)).top(px(9.)).size(px(6.)).rounded_full().bg(palette.accent))
                                    .child(div().w(px(54.)).h(px(4.)).rounded_full().bg(palette.ink))
                                    .children([82., 65.].map(|w| div().w(px(w)).max_w_full().h(px(3.)).rounded_full().bg(palette.line2)))
                                    .when(name != "System", |tile| tile.child(
                                        div().h(px(12.)).rounded(px(4.)).bg(palette.surface).border_1().border_color(palette.line)
                                    ))
                            )
                        } else {
                            preview.text_size(px(*size)).child("Aa")
                        };
                        div()
                            .id(name)
                            .role(Role::RadioButton)
                            .aria_label(tr(name))
                                .aria_description(help)
                                .tooltip(move |window, cx| crate::theme::Tip::new(help).build(window, cx))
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
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .p(px(5.)).pb(px(9.))
                            .rounded(px(12.))
                            .bg(p.soft)
                            .border_1()
                            .border_color(if selected { p.accent } else { p.line })
                            .when(selected, |tile| {
                                tile.border(px(1.5))
                                    .shadow(vec![crate::dock::coral_halo(p)])
                            })
                            .focus_visible(|tile| tile.shadow(Self::focus_ring(p)))
                            .child(preview)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(3.))
                                    .px(px(6.))
                                    .pt(px(3.))
                                    .text_size(px(13.5)).line_height(px(18.))
                                    .text_color(p.ink)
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
            .aria_description(if enabled {
                self.hint.clone()
            } else {
                format!("{} {}", tr("Unavailable"), self.hint).into()
            })
            .when(enabled, |row| row.track_focus(&focus))
            .relative()
            .flex()
            .items_center()
            .gap(px(16.))
            .when(enabled, |row| row.cursor_pointer())
            .child(caption(p, tr(self.label), self.hint, match self.label {
                "Lite mode" => tr("Fewer animations, sounds and effects."),
                "Robot" => tr("Off shows the last steps instead."),
                "Click ripple" => tr("A faint ring where you click."),
                "App cursor" => tr("Cursors in the app's colors."),
                _ => "",
            }))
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
        div().relative().flex_none().w(px(38.)).h(px(22.)).rounded_full()
            .bg(track.blend(p.accent.opacity(amount)))
            .border_1().border_color(p.muted.opacity(1. - amount))
            .opacity(if self.enabled { 1. } else { 0.45 })
            .when(self.ring, |track| track.shadow(SettingsDialog::focus_ring(p)))
            .child(div().absolute().top(px(2.)).left(px(2. + 16. * knob))
                .size(px(16.)).rounded_full().bg(if self.on { p.surface } else { p.ink }).shadow_sm())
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
    Button::new(label).cursor_pointer()
        .small()
        .outline()
        .w(px(220.)).h(px(34.)).rounded(px(8.)).justify_between().dropdown_caret(true)
        .label(current.clone())
        .accessibility_label(format!("{}, {current}", tr(label)))
        .disabled(!enabled)
        .dropdown_menu(move |menu, _, cx| {
            let families = FONT_CHOICES.map(|choice| choice.family);
            crate::theme::load_font_families(&families, cx);
            let menu = menu.min_w(px(275.)).max_h(px(550.)).scrollable(true);
            options.iter().fold(menu, |menu, (name, value)| {
                let desktop = desktop.clone();
                let value = value.clone();
                let family = FontChoice::find(value.as_str()).map(|choice| choice.family);
                let selected = name == &current;
                let name = name.clone();
                menu.item(PopupMenuItem::element(move |_, _| {
                    div().when_some(family, |item, face| item.font_family(face)).child(name.clone())
                }).checked(selected).on_click(move |_, window, cx| {
                    let _ =
                        desktop.update(cx, |app, cx| apply(app, value.clone(), window, cx));
                }))
            })
        })
        .into_any_element()
}

#[derive(IntoElement)]
struct BackdropPreview {
    kind: Backdrop,
    palette: Palette,
}

impl RenderOnce for BackdropPreview {
    fn render(self, _: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        if self.kind != Backdrop::Grid {
            return self.kind.layer(self.palette, 12);
        }
        // Web `.pv-grid`: 12 px cells in ink at 10%, plus the lit run at rest where Lite parks it (110 px, top 36 px).
        use gpui::{Bounds, point, size};
        let p = self.palette;
        gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
            let line = p.ink.opacity(0.1);
            let mut x = 0.;
            while x < f32::from(bounds.size.width) {
                window.paint_quad(gpui::fill(Bounds::new(bounds.origin + point(px(x), px(0.)), size(px(1.), bounds.size.height)), line));
                x += 12.;
            }
            let mut y = 0.;
            while y < f32::from(bounds.size.height) {
                window.paint_quad(gpui::fill(Bounds::new(bounds.origin + point(px(0.), px(y)), size(bounds.size.width, px(1.))), line));
                y += 12.;
            }
            let run = Bounds::new(bounds.origin + point(px(110.), px(36.)), size(px(30.), px(1.)));
            let coral = p.appearance.color("--coral").unwrap_or(p.accent);
            window.paint_quad(gpui::fill(run, gpui::linear_gradient(
                90., gpui::linear_color_stop(coral.opacity(0.), 0.), gpui::linear_color_stop(coral.opacity(0.95), 1.),
            )));
        })
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

fn choices(values: &[(&str, &str, &str)]) -> Vec<(String, Value, String)> {
    values
        .iter()
        .map(|(label, value, help)| ((*label).to_owned(), json!(value), (*help).to_owned()))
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
fn line(_app: &Desktop, label: impl Into<SharedString>, value: Option<String>) -> Option<impl IntoElement> {
    let label = label.into();
    value.map(|value| {
        panes::row()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(label)
            .child(value)
    })
}
