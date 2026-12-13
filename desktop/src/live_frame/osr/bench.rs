// Standalone debug surface for measuring CEF cards without a server.
use crate::live_frame::{self, Fit, LivePage, Mode, PageSpec, Staged};
use gpui::{self as g, AppContext, IntoElement, ParentElement, Styled, div, px};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};

const HTML: &str = r#"
<style>
body{margin:0;background:#2369a2;color:white;font:18px sans-serif}
section{padding:32px}p{font-size:36px}i{display:block;height:8px;background:white}
</style>
<section>GPUI / render_ui<p>0</p><i></i></section>
<script>
let n=0;
addEventListener('pointerdown',e=>{
  if(e.clientX<200){
    document.body.style.background=++n%2?'#bf5428':'#2369a2';
    document.querySelector('p').textContent=n;
    return;
  }
  const start=performance.now(),duration_ms=5000;
  function draw(t){
    const f=(t-start)/duration_ms;
    document.body.style.background='hsl('+Math.round(f*720)+' 70% 40%)';
    document.querySelector('i').style.width=f*100+'%';
    if(f<1)requestAnimationFrame(draw);
  }
  requestAnimationFrame(draw);
});
</script>"#;

struct Bench(Vec<g::Entity<LivePage>>);

const PROTOTYPE: &str = r#"
<style>body{padding:32px;background:#203e36;color:white;font:18px sans-serif}input{display:block;margin:24px 0}</style>
<label>Prototype / intensity<input name="intensity" type="range" value="35"></label>
<script>window.proto.set("variant","sample")</script>"#;

impl g::Render for Bench {
    fn render(&mut self, _: &mut g::Window, _: &mut g::Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(g::rgb(0x171717))
            .flex()
            .flex_col()
            .children(self.0.chunks(2).map(|row| {
                div().flex().children(row.iter().map(|page| {
                    live_frame::surface(page.clone(), Mode::Card, Fit::Scale).staged(Staged {
                        width: 384.,
                        height: 256.,
                        radius: 0.,
                    })
                }))
            }))
    }
}

pub(super) fn run_if_requested() {
    if std::env::var("TARCSWEB_GPUI_OPEN").as_deref() != Ok("cef-cards") {
        return;
    }
    assert_eq!(std::env::var("WAYLAND_DISPLAY").unwrap(), "cef-cards");
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.on_app_quit(|_| async { live_frame::stop() }).detach();
            let options = g::WindowOptions {
                window_bounds: Some(g::WindowBounds::Windowed(g::Bounds::centered(
                    None,
                    g::size(px(768.), px(512.)),
                    cx,
                ))),
                titlebar: None,
                ..Default::default()
            };
            let handle = cx
                .open_window(options, |_, cx| cx.new(|_| Bench(vec![])))
                .unwrap();
            cx.spawn(async move |cx| {
                let request = dir.join("request");
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(4))
                        .await;
                    let Ok(op) = fs::read_to_string(&request) else {
                        continue;
                    };
                    fs::remove_file(&request).unwrap();
                    if op == "quit" {
                        let _ = cx.update(|cx| cx.quit());
                        break;
                    }
                    let reply = dir.join("reply");
                    if handle
                        .update(cx, |panel, window, cx| {
                            if op == "collect" {
                                let values = panel.0[3].update(cx, |page, cx| page.collect(cx));
                                cx.spawn(async move |_, _| {
                                    let data = serde_json::to_string(&values.await).unwrap();
                                    fs::write(reply, data).unwrap();
                                }).detach();
                                return;
                            }
                            if matches!(op.as_str(), "click" | "animate") {
                                window.defer(cx, move |window, cx| {
                                    let position = g::point(
                                        px(if op == "click" { 80. } else { 300. }),
                                        px(80.),
                                    );
                                    let button = g::MouseButton::Left;
                                    let start = SystemTime::now()
                                        .duration_since(SystemTime::UNIX_EPOCH)
                                        .unwrap()
                                        .as_micros();
                                    window.dispatch_event(
                                        g::PlatformInput::MouseDown(g::MouseDownEvent {
                                            position,
                                            button,
                                            modifiers: Default::default(),
                                            click_count: 1,
                                            first_mouse: false,
                                        }),
                                        cx,
                                    );
                                    window.dispatch_event(
                                        g::PlatformInput::MouseUp(g::MouseUpEvent {
                                            position,
                                            button,
                                            modifiers: Default::default(),
                                            click_count: 1,
                                        }),
                                        cx,
                                    );
                                    fs::write(reply, start.to_string()).unwrap();
                                });
                                return;
                            }
                            if let Ok(count) = op.parse::<usize>() {
                                while panel.0.len() < count {
                                    let key = format!("bench-{}", panel.0.len()).into();
                                    let prototype = panel.0.len() == 3;
                                    let page = live_frame::page_for(
                                        PageSpec {
                                            key,
                                            html: if prototype { PROTOTYPE } else { HTML }.into(),
                                            title: "Fixture".into(),
                                            width: 384.,
                                            height: 256.,
                                            interactive: true,
                                            theme: None,
                                            still: None,
                                            bridge: prototype,
                                            origin: None,
                                            composed: false,
                                        },
                                        cx,
                                    );
                                    cx.subscribe(&page, |_, page, event, cx| {
                                        if matches!(event, live_frame::PageEvent::Ready)
                                            && let Some(error) = page.read(cx).failure() {
                                            eprintln!("Card failed: {error}");
                                        }
                                    }).detach();
                                    if prototype {
                                        cx.subscribe(&page, |_, page, event, cx| {
                                            if let live_frame::PageEvent::Bridge(v) = event {
                                                eprintln!("Prototype event {}", v["op"]);
                                                if v["op"] != "hello" { return }
                                                page.read(cx).post(serde_json::json!({"proto":1,"op":"pins","pins":[{"selector":"input","n":1}]}));
                                            }
                                        }).detach();
                                    }
                                    panel.0.push(page);
                                }
                                cx.notify();
                            }
                            let ready = panel.0.iter().filter(|p| p.read(cx).has_frame()).count();
                            fs::write(reply, ready.to_string()).unwrap();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        });
    std::process::exit(0);
}
