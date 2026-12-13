use super::*;
use crate::{
    conversation::images::ConversationImage,
    live_frame::{Fit, LivePage, Mode, PageEvent, PageSpec, Staged},
    protocol::GenImage,
    theme::focus_overlay::close_focus,
};
use gpui::{AnyView, AppContext as _, AssetSource as _, Context, Entity, FocusHandle, Render, Stateful};
use gpui_component::{
    Disableable,
    slider::{Slider, SliderEvent, SliderState},
};
use gpui_kit_assets::IconName;
use serde_json::json;
use std::{cell::RefCell, collections::HashMap, sync::Arc};

const WIDTH: f32 = 640.;
const HEIGHT: f32 = 360.;
// Arrow keys jump this far, like the web player.
const SKIP_S: f64 = 5.;

gpui_kit_assets::icon_assets!(VideoAssets, [Repeat]);

thread_local! {
    // Live players by card key, so the card header's full screen button reaches the player below it.
    static PLAYERS: RefCell<HashMap<SharedString, WeakEntity<Playback>>> = RefCell::new(HashMap::new());
}

#[derive(IntoElement)]
pub(super) struct VideoCard {
    pub key: SharedString,
    pub src: String,
    pub title: SharedString,
    pub poster: Option<ConversationImage>,
    pub dimensions: (f32, f32),
    pub duration: f64,
    pub desktop: WeakEntity<Desktop>,
    pub palette: Palette,
    pub in_gallery: bool,
    // The card header holds full screen and Open outside; without one the bar keeps full screen.
    pub header: bool,
}

fn picture_key(target: &Target, index: usize, in_gallery: bool) -> SharedString {
    format!("video:{}:{}:{index}:{in_gallery}", target.session, target.id).into()
}

impl VideoCard {
    pub(super) fn picture(image: &GenImage, index: usize, title: SharedString, target: Target, palette: Palette, in_gallery: bool) -> Self {
        Self {
            key: picture_key(&target, index, in_gallery),
            src: image.src.clone(),
            title,
            poster: None,
            dimensions: (WIDTH, HEIGHT),
            duration: 0.,
            desktop: target.desktop,
            palette,
            in_gallery,
            header: !in_gallery,
        }
    }
}

// The show_image card header's full screen button for the single video below it.
pub(super) fn full_button(target: &Target) -> Button {
    let key = picture_key(target, 0, false);
    Button::new("video-full").small().ghost().cursor_pointer().icon(IconName::Maximize)
        .tooltip(tr("Full screen"))
        .accessibility_label(tr("Full screen"))
        .on_click(move |_, window, cx| {
            if let Some(player) = PLAYERS.with(|players| players.borrow().get(&key).and_then(WeakEntity::upgrade)) {
                player.update(cx, |player, cx| player.toggle_full(window, cx));
            }
        })
}

impl RenderOnce for VideoCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let origin = live_frame::origin(&self.desktop, cx);
        let url = if self.src.starts_with("/files/") {
            origin.map(|origin| format!("{origin}{}", self.src))
        } else if self.src.starts_with("http://") || self.src.starts_with("https://") {
            Some(self.src.clone())
        } else {
            None
        };
        let key = self.key.clone();
        let view = window.use_keyed_state((ElementId::from("video-player"), self.key.clone()), cx, |window, cx| {
            let slider = cx.new(|_| SliderState::new().max(1.).step(0.0001));
            cx.subscribe_in(&slider, window, |player: &mut Playback, _, event, window, cx| {
                if let SliderEvent::Change(value) = event {
                    player.current = value.start() as f64 * player.duration;
                    player.post(json!({ "seek": player.current }), cx);
                    player.update_position(window, cx);
                }
            }).detach();
            Playback {
                key: self.key,
                title: self.title,
                poster: self.poster,
                dimensions: self.dimensions,
                url,
                palette: self.palette,
                looping: true,
                playing: false,
                pending_play: false,
                ready: false,
                failed: false,
                current: 0.,
                duration: self.duration,
                focus: cx.focus_handle(),
                slider,
                in_gallery: self.in_gallery,
                header: self.header,
                full: false,
                full_size: Size::default(),
                page: None,
            }
        });
        PLAYERS.with(|players| {
            let mut players = players.borrow_mut();
            if !players.contains_key(&key) {
                players.retain(|_, player| player.upgrade().is_some());
                players.insert(key, view.downgrade());
            }
        });
        view.update(cx, |view, _| view.palette = self.palette);
        let player = view.read(cx);
        if player.full {
            return div().w_full().aspect_ratio(player.dimensions.0 / player.dimensions.1).into_any_element();
        }
        AnyView::from(view).into_any_element()
    }
}

struct Playback {
    key: SharedString,
    title: SharedString,
    poster: Option<ConversationImage>,
    dimensions: (f32, f32),
    url: Option<String>,
    palette: Palette,
    looping: bool,
    playing: bool,
    pending_play: bool,
    ready: bool,
    failed: bool,
    current: f64,
    duration: f64,
    focus: FocusHandle,
    slider: Entity<SliderState>,
    in_gallery: bool,
    header: bool,
    full: bool,
    full_size: Size<Pixels>,
    page: Option<Entity<LivePage>>,
}

impl Playback {
    fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.failed || self.url.is_none() {
            return;
        }
        self.focus.focus(window, cx);
        if self.ready {
            self.post(json!({ "play": !self.playing }), cx);
        } else {
            self.pending_play = !self.pending_play;
            self.prepare(window, cx);
            cx.notify();
        }
    }

    fn post(&self, command: Value, cx: &App) {
        if let Some(page) = &self.page {
            page.read(cx).post(command);
        }
    }

    fn update_position(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.duration > 0. {
            let value = (self.current / self.duration).clamp(0., 1.) as f32;
            self.slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        cx.notify();
    }

    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.is_some() { return; }
        let Some(url) = self.url.as_ref() else { return };
        let src = url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
        let html = format!(r#"<!doctype html><meta charset="utf-8">
<style>html,body{{margin:0;width:100%;height:100%;overflow:hidden;background:#101010}}
video{{display:block;width:100%;height:100%;object-fit:contain}}</style>
<video muted playsinline preload="metadata" data-src="{src}"></video><script>
const v=document.querySelector('video');
const report=(state)=>window.__protoHost?.(JSON.stringify({{
  videoState:state, playing:!v.paused&&!v.ended, current:v.currentTime, duration:v.duration
}}));
const play=()=>v.play().catch(e=>{{if(e.name!=='AbortError')report('error')}});
for(const event of ['loadedmetadata','durationchange','playing','pause','ended','timeupdate','seeked','error'])
  v.addEventListener(event,()=>report(event));
document.addEventListener('freeze',()=>v.pause());
addEventListener('message',e=>{{
  if(e.source!==window||!e.data)return;
  const {{loop,play:run,seek:time}}=e.data;
  if(typeof loop==='boolean')v.loop=loop;
  if(run===true)play();
  if(run===false)v.pause();
  if(Number.isFinite(v.duration)&&typeof time==='number')v.currentTime=Math.max(0,Math.min(v.duration,time));
}});
v.loop={looping}; v.src=v.dataset.src;
</script>"#, looping = self.looping);
        let (width, height) = self.dimensions;
        let page = live_frame::page_for(PageSpec {
            key: self.key.clone(),
            html: Arc::from(html),
            title: tr("Video").into(),
            width,
            height,
            interactive: false,
            theme: None,
            still: None,
            bridge: false,
            origin: None,
            composed: true,
        }, cx);
        cx.subscribe_in(&page, window, |player, page, event, window, cx| {
            if matches!(event, PageEvent::Ready) && page.read(cx).failure().is_some() {
                player.failed = true;
                player.playing = false;
                cx.notify();
            }
            if let PageEvent::Bridge(message) = event
                && let Some(state) = message["videoState"].as_str()
            {
                player.playing = message["playing"] == true;
                player.failed = state == "error";
                if let Some(duration) = message["duration"].as_f64() {
                    player.duration = duration;
                }
                if let Some(current) = message["current"].as_f64() {
                    player.current = current;
                }
                if state == "loadedmetadata" {
                    player.ready = true;
                    let play = std::mem::take(&mut player.pending_play);
                    player.post(json!({ "loop": player.looping, "play": play }), cx);
                }
                player.update_position(window, cx);
            }
        }).detach();
        self.page = Some(page);
    }

    fn toggle_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.full || self.in_gallery {
            close_focus(window, cx);
            return;
        }
        self.full = true;
        let view = cx.entity();
        let close = view.downgrade();
        open_focus(FocusOverlay::new(self.title.clone(), self.palette, FocusMode::Fill, move |_, _, _| {
            view.clone()
        }).on_close(move |window, cx| {
            let _ = close.update(cx, |player, cx| {
                player.full = false;
                cx.notify();
            });
            window.refresh();
        }), window, cx);
        cx.notify();
        window.refresh();
    }
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

// A round-cornered icon control with the web player's pressed look; each caller sets its own hover (GPUI allows one).
fn control(id: &'static str, size: f32, label: SharedString) -> Stateful<Div> {
    div().id(id).flex_none().size(px(size)).flex().items_center().justify_center()
        .rounded(px(8.)).cursor_pointer()
        .role(Role::Button).aria_label(label)
        .active(|style| style.opacity(0.8))
}

impl Render for Playback {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.poster.is_none() {
            self.prepare(window, cx);
        }
        let p = self.palette;
        let full = self.full || self.in_gallery;
        let unavailable = self.failed || self.url.is_none();
        let label: SharedString = tr(if self.playing { "Pause" } else { "Play" }).into();
        let play = control("video-play", 34., label)
            .rounded_full().bg(p.soft).text_color(p.ink)
            .hover(|style| style.bg(p.line2))
            .when(unavailable, |el| el.opacity(0.4).cursor_default())
            // The play triangle sits right of center so it reads as centered.
            .child(gpui::svg().path(if self.playing { IconName::Pause } else { IconName::Play }.path())
                .size(px(16.)).text_color(p.ink).when(!self.playing, |icon| icon.ml(px(2.))))
            .on_click(cx.listener(|player, _, window, cx| player.play(window, cx)));
        let repeat = control("video-loop", 30., tr("Loop").into())
            .hover(|style| style.bg(p.soft))
            .children(VideoAssets.load(IconName::Repeat.path().as_ref()).ok().flatten().map(|data| {
                gpui::svg().data(&data).size(px(16.)).text_color(if self.looping { p.accent } else { p.muted })
            }))
            .on_click(cx.listener(|player, _, _, cx| {
                player.looping = !player.looping;
                player.post(json!({ "loop": player.looping }), cx);
                cx.notify();
            }));
        let (width, height) = self.dimensions;
        let scale = (f32::from(self.full_size.width) / width)
            .min(f32::from(self.full_size.height) / height);
        let measured = self.full_size;
        let weak = cx.weak_entity();
        let poster = self.poster.as_ref().filter(|_| !self.ready).map(ConversationImage::thumbnail);
        let stage = div().id("video-stage").relative().w_full().overflow_hidden().bg(p.soft)
            .when(full, |stage| stage.flex_1().min_h_0().flex().items_center().justify_center()
                .child(canvas(move |bounds, window, cx| {
                    if bounds.size != measured {
                        let weak = weak.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = weak.update(cx, |player, cx| {
                                player.full_size = bounds.size;
                                cx.notify();
                            });
                        });
                    }
                }, |_, (), _, _| {}).absolute().inset_0().size_full()))
            .when(!full && self.page.is_none(), |stage| stage.aspect_ratio(width / height))
            .children(self.page.as_ref().filter(|_| !full || scale > 0.).map(|page| {
                let mode = if full { Mode::Full } else { Mode::Card };
                let surface = live_frame::surface(page.clone(), mode, Fit::Scale).inert(true);
                // Inline keeps the measured pixel budget; full screen renders at the display's density so the clip stays sharp.
                if full {
                    surface.staged(Staged { width: width * scale, height: height * scale, radius: 0. })
                } else {
                    surface.fixed_density()
                }
            }))
            .children(poster.map(|source| img(source).absolute().inset_0().size_full().object_fit(ObjectFit::Contain)))
            .children((!self.playing && !self.failed).then(|| {
                div().absolute().inset_0().flex().items_center().justify_center()
                    .child(Button::new("video-start").rounded_full().icon(IconName::Play)
                        .accessibility_label(tr("Play"))
                        .disabled(self.url.is_none())
                        .on_click(cx.listener(|player, _, window, cx| {
                            cx.stop_propagation();
                            player.play(window, cx);
                        })))
            }))
            .on_click(cx.listener(|player, _, window, cx| player.play(window, cx)));
        div().id("video-playback").w_full().bg(p.surface)
            .track_focus(&self.focus).tab_stop(true).role(Role::Group).aria_label(self.title.clone())
            .on_key_down(cx.listener(|player, event: &gpui::KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.alt || key.modifiers.control || key.modifiers.platform { return; }
                match key.key.as_str() {
                    "left" | "right" if player.ready && !player.failed => {
                        let skip = if key.key == "left" { -SKIP_S } else { SKIP_S };
                        player.current = (player.current + skip).clamp(0., player.duration);
                        player.post(json!({ "seek": player.current }), cx);
                        player.update_position(window, cx);
                    }
                    "space" if player.focus.is_focused(window) => player.play(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .when(full, |player| player.h_full().flex().flex_col())
            .child(stage)
            .children(self.failed.then(|| message(p, tr("Could not load the video"), true)))
            .child(div().flex().flex_none().items_center().gap(px(12.)).pl(px(10.)).pr(px(12.)).py(px(10.))
                .border_t_1().border_color(p.line)
                .child(play)
                .child(muted(p, format!("{} / {}", clock(self.current), clock(self.duration))).flex_none().font_family(CODE_FONT))
                .child(div().flex_1().min_w(px(60.)).child(
                    Slider::new(&self.slider).w_full().disabled(!self.ready || self.duration <= 0. || self.failed)
                        .accessibility_label(tr("Position")),
                ))
                .child(repeat)
                .children((!self.header && !self.in_gallery).then(|| {
                    let label = tr(if self.full { "Exit full screen" } else { "Full screen" });
                    Button::new("video-full").small().ghost().cursor_pointer()
                        .icon(if self.full { IconName::Minimize } else { IconName::Maximize })
                        .tooltip(label).accessibility_label(label)
                        .on_click(cx.listener(|player, _, window, cx| player.toggle_full(window, cx)))
                })))
    }
}
