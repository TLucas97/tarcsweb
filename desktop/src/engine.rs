// First-run view engine chooser (`--choose-engine`): saves the pick on the server, then becomes the
// native client or asks the server to open the other engine and exits.
use crate::{
    i18n::{tr, trf},
    panels::NativePreferences,
    protocol::{ClientMessage, ConfigLanguage, EngineInfo, OpenMode, ServerMessage, SettingsPatch},
    server::{self, Incoming, ServerRuntime},
    theme::{Palette, TypeRole, UI_FONT},
};
use async_channel::Sender;
use gpui::{
    App, AppContext, Bounds, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::FluentBuilder, px, size,
};
use gpui_component::{
    Disableable as _, Root, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
};
use gpui_kit_assets::IconName;
use std::sync::{Arc, atomic::Ordering};

pub(crate) fn label(mode: &OpenMode) -> &'static str {
    match mode {
        OpenMode::Desktop => tr("Desktop window"),
        OpenMode::ChromeApp => tr("Browser app window"),
        OpenMode::ChromeTab => tr("Browser tab"),
        OpenMode::Native => tr("Native (Rust)"),
        OpenMode::Unknown(_) => tr("Unknown"),
    }
}

fn description(mode: &OpenMode) -> &'static str {
    match mode {
        OpenMode::Desktop => tr("A window of its own, outside the browser."),
        OpenMode::ChromeApp => tr("A Chrome window with no tabs or address bar."),
        OpenMode::ChromeTab => tr("A tab in your browser."),
        OpenMode::Native => tr("A window drawn by the Rust client, without a browser engine."),
        OpenMode::Unknown(_) => "",
    }
}

enum Step {
    Connecting,
    Ready,
    // Native: the pick is saved first, then this process becomes the client.
    Saving(String),
    // Other engines: the server opens them and saves only once their client is on screen.
    Opening(String),
    Failed(String),
    Later,
    // Windows: an owned server ends with this process, so the chooser stays open as its owner.
    KeepOpen(OpenMode),
}

pub(crate) struct Chooser {
    runtime: Arc<ServerRuntime>,
    outbound: Sender<ClientMessage>,
    palette: Palette,
    focus: FocusHandle,
    engines: Vec<EngineInfo>,
    selected: usize,
    remember: bool,
    owned: bool,
    // The engine sent with the last request, so a reply never acts on a later selection.
    pending: Option<OpenMode>,
    step: Step,
}

pub(crate) fn open_chooser(runtime: Arc<ServerRuntime>, cx: &mut App) {
    // Closing the window without a pick is a cancel; a pick sets 0.
    crate::EXIT_CODE.store(crate::EXIT_CANCELLED, Ordering::Release);
    let bounds = Bounds::centered(None, size(px(560.), px(560.)), cx);
    let result = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(tr("Choose a view engine").into()),
                ..Default::default()
            }),
            app_id: Some(crate::APP_ID.into()),
            ..Default::default()
        },
        |window, cx| {
            let chooser = cx.new(|cx| Chooser::new(runtime, window, cx));
            cx.new(|cx| Root::new(chooser, window, cx))
        },
    );
    if let Err(error) = result {
        eprintln!("Window could not open: {error}");
        crate::EXIT_CODE.store(crate::EXIT_NO_WINDOW, Ordering::Release);
        cx.quit();
    }
}

impl Chooser {
    fn new(runtime: Arc<ServerRuntime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let palette = Palette::new(NativePreferences::load().appearance(window));
        palette.install(window, cx);
        let (outbound, inbound) = server::start(runtime.clone());
        cx.spawn_in(window, async move |weak, cx| {
            while let Ok(incoming) = inbound.recv().await {
                let updated = cx.update(|window, cx| {
                    weak.update(cx, |chooser, cx| {
                        chooser.receive(incoming, window, cx);
                        cx.notify();
                    })
                });
                if !matches!(updated, Ok(Ok(()))) {
                    break;
                }
            }
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            runtime,
            outbound,
            palette,
            focus,
            engines: Vec::new(),
            selected: 0,
            remember: true,
            owned: false,
            pending: None,
            step: Step::Connecting,
        }
    }

    fn send(&self, message: ClientMessage) -> bool {
        self.outbound.try_send(message).is_ok()
    }

    fn receive(&mut self, incoming: Incoming, window: &mut Window, cx: &mut Context<Self>) {
        let message = match incoming {
            Incoming::Connected(endpoint) => {
                self.owned = endpoint.owned;
                self.send(ClientMessage::SettingsLoad);
                return;
            }
            Incoming::Closed => {
                self.step = Step::Failed(tr("Can't reach the local server.").into());
                return;
            }
            Incoming::Message(message) => *message,
        };
        match message {
            ServerMessage::Settings { settings, reply } => {
                crate::i18n::set_pt_br(settings.language == ConfigLanguage::PtBr);
                if let Some(reply) = reply
                    && let Step::Saving(id) = &self.step
                    && &reply.id == id
                {
                    match reply.error {
                        Some(error) => self.step = Step::Failed(error),
                        None => self.become_native(window, cx),
                    }
                    return;
                }
                if matches!(self.step, Step::Connecting) {
                    // Asked on purpose: keep asking unless the user ticks the box.
                    self.remember = settings.ask_engine != Some(true);
                    self.engines = settings
                        .engines
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|engine| engine.available)
                        .collect();
                    self.selected = settings
                        .open_mode
                        .and_then(|mode| self.engines.iter().position(|e| e.mode == mode))
                        .unwrap_or(0);
                    self.step = if self.engines.is_empty() {
                        Step::Failed(tr("This server does not list any view engine.").into())
                    } else {
                        Step::Ready
                    };
                    self.capture_keys(window, cx);
                }
            }
            ServerMessage::EngineSwitchResult { id, error, later } => {
                if !matches!(&self.step, Step::Opening(pending) if *pending == id) {
                    return;
                }
                if let Some(error) = error {
                    self.step = Step::Failed(error);
                    return;
                }
                crate::EXIT_CODE.store(0, Ordering::Release);
                if later == Some(true) {
                    self.step = Step::Later;
                } else if cfg!(windows) && self.owned {
                    self.step = Step::KeepOpen(self.pending.clone().unwrap_or(OpenMode::Desktop));
                } else {
                    // The server keeps running for the engine that just opened.
                    self.runtime.release();
                    cx.quit();
                }
            }
            _ => {}
        }
    }

    // Capture hook, like the main window's: `down`, `up`, `remember`, `enter` and `escape`, 400 ms apart.
    fn capture_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(keys) = std::env::var("TARCSWEB_GPUI_CAPTURE_KEYS") else { return };
        cx.spawn_in(window, async move |chooser, cx| {
            for key in keys.split(',').map(str::trim).filter(|key| !key.is_empty()) {
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                let applied = chooser.update_in(cx, |chooser, window, cx| {
                    let count = chooser.engines.len().max(1);
                    match key {
                        "escape" => window.remove_window(),
                        "down" => chooser.selected = (chooser.selected + 1) % count,
                        "up" => chooser.selected = (chooser.selected + count - 1) % count,
                        "remember" => chooser.remember = !chooser.remember,
                        "enter" => chooser.submit(cx),
                        _ => {}
                    }
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn mode(&self) -> Option<OpenMode> {
        self.engines.get(self.selected).map(|engine| engine.mode.clone())
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if matches!(self.step, Step::Later) {
            self.runtime.release();
            cx.quit();
            return;
        }
        let (Step::Ready | Step::Failed(_), Some(mode)) = (&self.step, self.mode()) else {
            return;
        };
        let id = format!("chooser-{:016x}", rand::random::<u64>());
        let sent = if mode == OpenMode::Native {
            serde_json::from_value::<SettingsPatch>(
                serde_json::json!({ "openMode": mode, "askEngine": !self.remember }),
            )
            .is_ok_and(|patch| self.send(ClientMessage::SettingsSet { id: id.clone(), patch }))
        } else {
            self.send(ClientMessage::EngineSwitch {
                id: id.clone(),
                mode: mode.clone(),
                path: None,
                ask_engine: Some(!self.remember),
            })
        };
        self.step = match (sent, mode == OpenMode::Native) {
            (false, _) => Step::Failed(tr("Can't reach the local server.").into()),
            (true, true) => Step::Saving(id),
            (true, false) => Step::Opening(id),
        };
        self.pending = Some(mode);
        cx.notify();
    }

    // Becomes the native client in this process (or hands off to one already running) on the same server.
    fn become_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::EXIT_CODE.store(0, Ordering::Release);
        let focus = match crate::single::claim() {
            crate::single::Claim::Forwarded => {
                self.runtime.release();
                cx.quit();
                return;
            }
            crate::single::Claim::First(focus) => Some(focus),
            crate::single::Claim::Unavailable => None,
        };
        let runtime = self.runtime.clone();
        self.outbound.close();
        let chooser = window.window_handle();
        // Open the main window first: closing the last window would quit the app.
        cx.defer(move |cx| {
            crate::open_main(runtime, None, None, focus, cx);
            let _ = chooser.update(cx, |_, window, _| window.remove_window());
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.engines.len();
        match event.keystroke.key.as_str() {
            "down" | "right" if count > 0 => self.selected = (self.selected + 1) % count,
            "up" | "left" if count > 0 => self.selected = (self.selected + count - 1) % count,
            "enter" | "space" => self.submit(cx),
            "escape" => window.remove_window(),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Chooser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let busy = matches!(self.step, Step::Saving(_) | Step::Opening(_) | Step::Connecting);
        let scale = crate::theme::TextScale::Medium;
        let meta = scale.size(TypeRole::Meta);
        let ui = scale.size(TypeRole::Ui);
        let accent = p.appearance.color("--accent-solid").unwrap_or(p.accent);
        let on_accent = p.appearance.color("--on-accent").unwrap_or(p.surface);
        let status: Option<(SharedString, bool)> = match &self.step {
            Step::Connecting => Some((tr("Connecting to the local server…").into(), false)),
            Step::Saving(_) | Step::Opening(_) => Some((tr("Opening…").into(), false)),
            Step::Failed(error) => Some((error.clone().into(), true)),
            Step::Later => Some((tr("Saved. It opens the next time you start the desktop app.").into(), false)),
            Step::KeepOpen(mode) => Some((
                trf("Opened in {engine}. Keep this window open: on Windows it runs the server.", &[("engine", &label(mode))]).into(),
                false,
            )),
            Step::Ready => None,
        };
        let rows = self.engines.iter().enumerate().map(|(index, engine)| {
            let selected = index == self.selected;
            let name = label(&engine.mode);
            div()
                .id(("engine", index))
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_toggled(if selected {
                    gpui::accesskit::Toggled::True
                } else {
                    gpui::accesskit::Toggled::False
                })
                .flex()
                .items_start()
                .gap(px(12.))
                .px(px(16.))
                .py(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(if selected { accent } else { p.line })
                .bg(if selected { p.surface } else { p.bg })
                .when(!busy, |row| row.cursor_pointer().hover(|row| row.bg(p.hover)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(ui)
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(meta)
                                .line_height(px(19.))
                                .text_color(p.muted)
                                .child(description(&engine.mode)),
                        ),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .size(px(16.))
                        .flex_none()
                        .rounded_full()
                        .bg(accent)
                        .text_color(on_accent)
                        .opacity(if selected { 1. } else { 0. })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            crate::dock::chrome_icon(IconName::Check)
                                .with_size(gpui_component::Size::Size(px(10.))),
                        ),
                )
                .on_click(cx.listener(move |chooser, _, _, cx| {
                    if !matches!(chooser.step, Step::Saving(_) | Step::Opening(_)) {
                        chooser.selected = index;
                        cx.notify();
                    }
                }))
        });
        div()
            .id("engine-chooser")
            .role(Role::Dialog)
            .aria_label(tr("Choose a view engine"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .bg(p.bg)
            .text_color(p.ink)
            .font_family(UI_FONT)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("Choose a view engine")),
                    )
                    .child(
                        div()
                            .text_size(meta)
                            .line_height(px(19.))
                            .text_color(p.muted)
                            .child(tr("How tarcsweb opens on this computer. You can change it later in Settings › General.")),
                    ),
            )
            .child(
                div()
                    .id("engines")
                    .role(Role::RadioGroup)
                    .aria_label(tr("View engine"))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(rows),
            )
            .child(
                Checkbox::new("remember-engine")
                    .label(tr("Remember my choice"))
                    .checked(self.remember)
                    .disabled(busy)
                    .when(!busy, |el| el.cursor_pointer())
                    .on_change(cx.listener(|chooser, checked: &bool, _, cx| {
                        chooser.remember = *checked;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(12.))
                    .children(status.map(|(text, error)| {
                        div()
                            .id("chooser-status")
                            .role(Role::Status)
                            .flex_1()
                            .min_w_0()
                            .text_size(meta)
                            .line_height(px(19.))
                            .text_color(if error { p.red } else { p.muted })
                            .child(text)
                    }))
                    .child(
                        Button::new("open-engine")
                            .cursor_pointer()
                            .primary()
                            .label(tr(if matches!(self.step, Step::Later) { "Close" } else { "Open" }))
                            .disabled(busy || self.engines.is_empty() || matches!(self.step, Step::KeepOpen(_)))
                            .on_click(cx.listener(|chooser, _, _, cx| chooser.submit(cx))),
                    ),
            )
    }
}
