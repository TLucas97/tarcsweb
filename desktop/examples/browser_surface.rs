#[cfg(target_os = "linux")]
mod live_frame {
    #[allow(dead_code)]
    pub mod input {
        include!("../src/live_frame/input.rs");
    }
}

#[cfg(target_os = "linux")]
#[path = "../src/protocol/mod.rs"]
mod protocol;

#[cfg(target_os = "linux")]
#[path = "../src/panels/browser/surface.rs"]
mod surface;

#[cfg(target_os = "linux")]
fn main() {
    use gpui::{
        AppContext, Bounds, Context, Entity, EntityInputHandler, IntoElement, ParentElement,
        PlatformInput, Render, ScrollDelta, ScrollEvent, ScrollSource, Styled, TouchPhase, Window,
        WindowBounds, WindowOptions, div, point, px, size,
    };
    use serde_json::Value;
    use std::{fs, time::Duration};
    use surface::{BrowserSurface, SurfaceView};

    struct Trial(Entity<SurfaceView>);

    impl Render for Trial {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(gpui::white()).child(self.0.clone())
        }
    }

    assert_eq!(std::env::var("WAYLAND_DISPLAY").as_deref(), Ok("cef-trial"));
    gpui_platform::application().run(|cx| {
        let bounds = Bounds::centered(None, size(px(800.), px(520.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                |_, cx| {
                    let view = cx.new(SurfaceView::new);
                    cx.new(|_| Trial(view))
                },
            )
            .unwrap();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(4))
                    .await;
                let Ok(bytes) = fs::read("input") else {
                    continue;
                };
                fs::remove_file("input").unwrap();
                let event: Value = serde_json::from_slice(&bytes).unwrap();
                if window
                    .update(cx, |trial, window, cx| {
                        match event["op"].as_str().unwrap() {
                            "exit" => cx.quit(),
                            "connect" => trial.0.update(cx, |view, cx| {
                                let surface = BrowserSurface {
                                    memfd: fs::read_to_string("frame").unwrap(),
                                    socket: "/proc/self/cwd/events".into(),
                                    target: event["target"].as_str().unwrap().into(),
                                };
                                view.connect(&surface, window, cx).unwrap();
                                eprintln!("connected {}", view.target().unwrap());
                            }),
                            "scroll" => window.defer(cx, move |window, cx| {
                                window.dispatch_event(
                                    PlatformInput::Scroll(ScrollEvent {
                                        position: point(px(80.), px(70.)),
                                        delta: ScrollDelta::Pixels(point(px(0.), px(-12.))),
                                        modifiers: Default::default(),
                                        touch_phase: TouchPhase::Moved,
                                        source: ScrollSource::Pointer,
                                    }),
                                    cx,
                                );
                            }),
                            "compose" => trial.0.update(cx, |view, cx| {
                                view.replace_and_mark_text_in_range(
                                    None,
                                    event["text"].as_str().unwrap(),
                                    None,
                                    window,
                                    cx,
                                );
                            }),
                            "commit" => trial.0.update(cx, |view, cx| {
                                view.replace_text_in_range(
                                    None,
                                    event["text"].as_str().unwrap(),
                                    window,
                                    cx,
                                );
                            }),
                            _ => unreachable!(),
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    });
}

#[cfg(not(target_os = "linux"))]
fn main() {}
