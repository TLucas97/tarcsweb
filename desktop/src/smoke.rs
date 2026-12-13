use crate::{
    conversation::images::ConversationImage,
    media::{
        pdf::{Mode, NativePdf},
        video::{self, Player},
    },
    shell::{Desktop, platform_status},
    theme::{Appearance, Palette},
};
use gpui::{
    AppContext, Bounds, Context, Entity, ParentElement, Render, Styled, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, http_client::Url, px, size,
};
use gpui_component::Root;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Serialize)]
struct Report {
    window_opened: bool,
    pdf_pages_rendered: usize,
    video_frames_presented: u64,
    video_backend: &'static str,
    #[serde(flatten)]
    shell: BTreeMap<&'static str, Result<(), String>>,
}

impl Report {
    fn snapshot(window_opened: bool, pdf_pages_rendered: usize) -> Self {
        Self {
            window_opened,
            pdf_pages_rendered,
            video_frames_presented: video::frames_presented(),
            video_backend: video::backend_name(),
            shell: platform_status().into_iter().collect(),
        }
    }

    fn passed(&self) -> bool {
        self.window_opened
            && self.pdf_pages_rendered > 0
            && self.video_frames_presented > 0
            && !matches!(self.video_backend, "" | "none")
            && ["tray", "hotkeys", "notifications", "single_instance"]
                .into_iter()
                .all(|key| self.shell.get(key).is_some_and(Result::is_ok))
    }

    fn write(&self, dir: &Path) -> std::io::Result<()> {
        let next = dir.join("smoke.json.next");
        fs::write(&next, serde_json::to_vec_pretty(self)?)?;
        fs::rename(next, dir.join("smoke.json"))
    }
}

struct Cards {
    pdf: Entity<NativePdf>,
    video: Entity<Player>,
    palette: Palette,
    _desktop: Entity<Desktop>,
}

impl Render for Cards {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .size_full()
            .bg(self.palette.surface)
            .flex()
            .gap(px(16.))
            .p(px(16.))
            .child(div().flex_1().min_w_0().child(self.pdf.clone()))
            .child(div().flex_1().min_w_0().child(self.video.clone()))
    }
}

#[cfg(windows)]
fn show_toast() -> windows::core::Result<()> {
    use windows::{
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
        core::h,
    };
    // GPUI logs Show errors without returning them to the caller.
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&crate::APP_ID.into())?;
    let xml = XmlDocument::new()?;
    xml.LoadXml(h!(
        r#"<toast duration="long"><visual><binding template="ToastGeneric"><text>tarcsweb</text><text/></binding></visual><audio silent="true"/></toast>"#
    ))?;
    xml.GetElementsByTagName(h!("text"))?
        .Item(1)?
        .SetInnerText(&crate::i18n::tr("This is a debug toast.").into())?;
    notifier.Show(&ToastNotification::CreateToastNotification(&xml)?)
}

pub(super) fn run(dir: PathBuf) -> ! {
    let start = Instant::now();
    let _ = fs::remove_file(dir.join("smoke.json"));
    let watchdog = dir.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        if !watchdog.join("smoke.json").is_file() {
            let _ = Report::snapshot(false, 0).write(&watchdog);
        }
        std::process::exit(1);
    });

    let movie = dir.join("sample.mp4");
    let movie = if movie.is_absolute() {
        movie
    } else {
        std::env::current_dir().unwrap_or_default().join(movie)
    };
    let Ok(uri) = Url::from_file_path(movie) else {
        let _ = Report::snapshot(false, 0).write(&dir);
        std::process::exit(1);
    };
    let instance = crate::single::claim();
    let fallback = dir.clone();
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.set_app_identity(crate::APP_ID, "tarcsweb");
            crate::theme::install_fonts(cx);
            let bounds = Bounds::centered(None, size(px(1060.), px(560.)), cx);
            let result = cx.open_window(
                WindowOptions {
                    app_id: Some(crate::APP_ID.into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("tarcsweb".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    let runtime = Arc::new(crate::server::ServerRuntime::default());
                    runtime.shutdown();
                    let desktop = cx.new(|cx| Desktop::new(runtime, None, window, cx));
                    let palette = Palette::new(Appearance::from_env());
                    let pdf = cx.new(|cx| {
                        NativePdf::new(
                            ConversationImage::Local(dir.join("sample.pdf")),
                            Mode::Card,
                            palette,
                            window,
                            cx,
                        )
                    });
                    let video = cx.new(|cx| {
                        Player::new(
                            uri.to_string(),
                            "sample.mp4".into(),
                            Some(desktop.downgrade()),
                            palette,
                            window,
                            cx,
                        )
                    });
                    let cards = cx.new(|_| Cards {
                        pdf: pdf.clone(),
                        video: video.clone(),
                        palette,
                        _desktop: desktop,
                    });
                    let dir = dir.clone();
                    window.on_next_frame(move |window, cx| {
                        video.update(cx, |video, cx| video.play(window, cx));
                        #[cfg(windows)]
                        crate::shell::platform::record(
                            "notifications",
                            show_toast().map_err(|error| error.to_string()),
                        );
                        window
                            .spawn(cx, async move |cx| {
                                let _instance = instance;
                                loop {
                                    let pages = cx
                                        .update(|_, cx| pdf.read(cx).pages_rendered())
                                        .unwrap_or(0);
                                    let report = Report::snapshot(true, pages);
                                    let passed = report.passed();
                                    if passed || start.elapsed() >= Duration::from_secs(56) {
                                        let written = report
                                            .write(&dir)
                                            .inspect_err(|error| {
                                                eprintln!("Could not write smoke.json: {error}");
                                            })
                                            .is_ok();
                                        // The runner saves the toast only after Windows exposes it on screen.
                                        #[cfg(windows)]
                                        if passed && written {
                                            let capture = Instant::now();
                                            while !dir.join("toast.jpg").is_file()
                                                && capture.elapsed() < Duration::from_secs(10)
                                                && start.elapsed() < Duration::from_secs(56)
                                            {
                                                cx.background_executor()
                                                    .timer(Duration::from_millis(100))
                                                    .await;
                                            }
                                        }
                                        cx.background_executor()
                                            .timer(Duration::from_secs(3))
                                            .await;
                                        std::process::exit(i32::from(!passed || !written));
                                    }
                                    cx.background_executor()
                                        .timer(Duration::from_millis(100))
                                        .await;
                                }
                            })
                            .detach();
                    });
                    cx.new(|cx| Root::new(cards, window, cx))
                },
            );
            if let Err(error) = result {
                eprintln!("Could not open smoke window: {error}");
                let _ = Report::snapshot(false, 0).write(&dir);
                std::process::exit(1);
            }
            cx.activate(true);
        });
    if !fallback.join("smoke.json").is_file() {
        let _ = Report::snapshot(false, 0).write(&fallback);
    }
    std::process::exit(1);
}
