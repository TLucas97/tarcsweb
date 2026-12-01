// Live render_ui / ask_prototype pages: cards paint frames from the app's own headless Chrome and forward input.
// One LivePage per canvas; the card and its full-screen dialog are two surfaces over that same page.
mod chrome;
mod doc;
pub(crate) mod input;
pub(crate) use doc::{compose_replay, theme_name};

// Stops the app's Chrome; main registers it for app quit.
pub(crate) fn stop() {
    chrome::stop();
}

use crate::theme::Appearance;
use chrome::{Chrome, Slot};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, CursorStyle, ElementId, Entity, EventEmitter,
    FocusHandle, Global, InteractiveElement, IntoElement, Keystroke, MouseButton, ObjectFit,
    ParentElement, Pixels, Point, Render, RenderImage, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Task, WeakEntity, Window, canvas, div, img,
    prelude::FluentBuilder, px,
};
use gpui_component::WindowExt as _;
use serde_json::{Map, Value, json};
use std::{
    cell::Cell,
    collections::HashMap,
    hash::{Hash, Hasher},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[derive(Clone, PartialEq)]
pub(crate) struct PageSpec {
    pub key: SharedString,
    pub html: Arc<str>,
    pub title: String,
    pub width: f32,
    pub height: f32,
    pub interactive: bool,
    // None keeps the light base, like a web page made before the theme tokens.
    pub theme: Option<Appearance>,
    pub still: Option<PathBuf>,
    // ask_prototype pages carry the web's bridge, which reads named controls and window.proto values.
    pub bridge: bool,
    // The app server's URL, for the /files/local/ media and stylesheets the page names.
    pub origin: Option<String>,
    // html is already a whole document (a replay page); it is loaded as is.
    pub composed: bool,
}

// The app server's URL while connected; pages load their local files from it.
pub(crate) fn origin(desktop: &WeakEntity<crate::shell::Desktop>, cx: &App) -> Option<String> {
    desktop.upgrade().and_then(|desktop| desktop.read(cx).web_url())
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    Card,
    Full,
}

// Scale: a fixed canvas zoomed to fit (render_ui). Reflow: the page lays out at 1:1 in the box it gets (prototypes).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    Scale,
    Reflow,
}

pub(crate) enum PageEvent {
    Bridge(Value),
}

// Measured page sizes by card key, so a card reserves its final size before it goes live again.
static SIZES: Mutex<Option<HashMap<String, (f32, f32)>>> = Mutex::new(None);

pub(crate) fn known_size(key: &str) -> Option<(f32, f32)> {
    SIZES.lock().ok()?.as_ref()?.get(key).copied()
}

fn remember_size(key: &str, size: (f32, f32)) {
    if let Ok(mut sizes) = SIZES.lock() {
        let sizes = sizes.get_or_insert_with(HashMap::new);
        if sizes.len() >= 256 {
            sizes.clear();
        }
        sizes.insert(key.to_owned(), size);
    }
}

// Waits for fonts, images and two frames, then reads how far the content reaches; the base style clips past the canvas.
const MEASURE: &str = "(async()=>{try{await document.fonts.ready}catch{}await Promise.all([...document.images].filter(i=>!i.complete).map(i=>new Promise(r=>{i.onload=i.onerror=r;setTimeout(r,2000)})));await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));const d=document.documentElement,b=document.body||d;let w=Math.max(d.scrollWidth,b.scrollWidth),h=Math.max(d.scrollHeight,b.scrollHeight);for(const e of b.querySelectorAll('*')){const r=e.getBoundingClientRect();if(r.width&&r.height&&getComputedStyle(e).position!=='fixed'){w=Math.max(w,r.right);h=Math.max(h,r.bottom)}}return [Math.ceil(w),Math.ceil(h)]})()";

#[derive(Default)]
struct Registry {
    pages: HashMap<SharedString, WeakEntity<LivePage>>,
    // At most one render_ui card page is live at a time; prototypes keep theirs while their card is shown.
    live_card: Option<WeakEntity<LivePage>>,
    // The main window is hidden: every page pauses its screencast, warmed replay neighbours included.
    hidden: bool,
    visibility: Option<gpui::Subscription>,
}

impl Global for Registry {}

// Installed once from the first surface; it then pauses and resumes every page, mounted or not.
fn observe_visibility(window: &mut Window, cx: &mut App) {
    if cx.default_global::<Registry>().visibility.is_some() {
        return;
    }
    let subscription = window.observe_window_visibility(|visibility, _, cx| {
        set_all_hidden(!visibility.is_visible(), cx);
    });
    cx.default_global::<Registry>().visibility = Some(subscription);
    // Deferred: a page may be mid-update while its first surface is built.
    window.defer(cx, |window, cx| set_all_hidden(!window.is_visible(), cx));
}

fn set_all_hidden(hidden: bool, cx: &mut App) {
    let registry = cx.default_global::<Registry>();
    registry.hidden = hidden;
    let pages: Vec<_> = registry.pages.values().filter_map(WeakEntity::upgrade).collect();
    for page in pages {
        page.update(cx, |page, cx| page.set_hidden(hidden, cx));
    }
}

fn lookup(key: &str, cx: &App) -> Option<Entity<LivePage>> {
    cx.try_global::<Registry>()?
        .pages
        .get(&SharedString::from(key.to_owned()))?
        .upgrade()
}

// The page for a canvas: the one a card or dialog already holds, or a new one that starts when a surface asks.
pub(crate) fn page_for(spec: PageSpec, cx: &mut App) -> Entity<LivePage> {
    if let Some(page) = lookup(&spec.key, cx) {
        page.update(cx, |page, cx| page.sync(spec, cx));
        return page;
    }
    let key = spec.key.clone();
    let page = cx.new(|cx| LivePage::new(spec, cx));
    cx.default_global::<Registry>()
        .pages
        .insert(key, page.downgrade());
    page
}

// Restarts the card's page (the web's Replay animation) or brings it live.
pub(crate) fn replay(key: &str, cx: &mut App) {
    if let Some(page) = lookup(key, cx) {
        page.update(cx, |page, cx| page.reload(cx));
    }
}

// render_ui full screen: an in-app dialog over the card's own page, fit whole and zoomed up to 3x like the web's stage.
pub(crate) fn open_full(spec: PageSpec, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let page = page_for(spec.clone(), cx);
    let title: SharedString = if spec.title.is_empty() {
        "Visual".into()
    } else {
        spec.title.clone().into()
    };
    window.open_dialog(cx, move |dialog, window, _| {
        let (_, room_h) = full_room(window);
        dialog
            .centered()
            .width(full_dialog_width(window))
            .title(title.clone())
            .child(
                div()
                    .id("live-frame-stage")
                    .w_full()
                    .h(px(room_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(surface(page.clone(), Mode::Full, Fit::Scale)),
            )
    });
}

// The render_ui card's surface; it owns the page while the card is on screen.
#[derive(IntoElement)]
pub(crate) struct CardSurface(PageSpec, WeakEntity<crate::shell::Desktop>);

pub(crate) fn card_surface(spec: PageSpec, desktop: WeakEntity<crate::shell::Desktop>) -> CardSurface {
    CardSurface(spec, desktop)
}

impl RenderOnce for CardSurface {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.0.origin = origin(&self.1, cx);
        let id = ElementId::Name(format!("live-card-{}", self.0.key).into());
        let spec = self.0.clone();
        let view = window.use_keyed_state(id, cx, |window, cx| {
            let page = page_for(spec, cx);
            SurfaceView::new(page, Mode::Card, Fit::Scale, window, cx)
        });
        let page = view.read(cx).page.clone();
        page.update(cx, |page, cx| {
            page.sync(self.0, cx);
            page.measure(cx);
        });
        AnyView::from(view)
    }
}

// A surface over a page someone already holds (a prototype card or a dialog).
#[derive(IntoElement)]
pub(crate) struct Surface {
    page: Entity<LivePage>,
    mode: Mode,
    fit: Fit,
    inert: bool,
    staged: Option<Staged>,
}

// A frame at a size its parent decides, inside a parent that scrolls (the replay stage): the wheel stays with the parent.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Staged {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

pub(crate) fn surface(page: Entity<LivePage>, mode: Mode, fit: Fit) -> Surface {
    Surface { page, mode, fit, inert: false, staged: None }
}

impl Surface {
    // An answered prototype shows its page but takes no input (web: inert).
    pub(crate) fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    pub(crate) fn staged(mut self, staged: Staged) -> Self {
        self.staged = Some(staged);
        self
    }
}

impl RenderOnce for Surface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.page.read(cx).spec.key.clone();
        let id = ElementId::Name(
            format!("live-surface-{key}-{}", if self.mode == Mode::Full { "full" } else { "card" }).into(),
        );
        let (page, mode, fit, inert, staged) = (self.page, self.mode, self.fit, self.inert, self.staged);
        let view = window.use_keyed_state(id, cx, |window, cx| SurfaceView::new(page, mode, fit, window, cx));
        view.update(cx, |view, _| {
            view.inert = inert;
            view.staged = staged;
        });
        AnyView::from(view)
    }
}

struct Page {
    chrome: Arc<Chrome>,
    target: String,
    session: String,
    file: PathBuf,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.chrome.close_page(&self.target, &self.session);
        let _ = std::fs::remove_file(&self.file);
    }
}

pub(crate) struct LivePage {
    spec: PageSpec,
    page: Option<Page>,
    // Frames can land before the page handle comes back, so the slot is kept from activation on.
    slot: Option<Arc<Slot>>,
    frame: Option<Arc<RenderImage>>,
    failed: Option<String>,
    // The viewport in CSS px and the device scale it is emulated at.
    css: (f32, f32),
    scale: f32,
    // The window scale Chrome was started at.
    launch_scale: f32,
    // A full-screen surface owns the viewport; the card shows its picture meanwhile.
    full: bool,
    // A thumbnail: the tab closes once the page has settled, keeping its last picture.
    snap: bool,
    // The whole page's size in CSS px once measured (render_ui only); None until then.
    content: Option<(f32, f32)>,
    _measure: Option<Task<()>>,
    cursor: CursorStyle,
    clicked: usize,
    // The window is hidden or minimized: the screencast stays stopped until it shows again.
    hidden: bool,
    _settle: Option<Task<()>>,
    _open: Option<Task<()>>,
    _listen: Option<Task<()>>,
}

impl EventEmitter<PageEvent> for LivePage {}

impl LivePage {
    fn new(spec: PageSpec, cx: &mut Context<Self>) -> Self {
        let key = spec.key.clone();
        cx.on_release(move |page, cx| {
            if let Some(registry) = cx.try_global::<Registry>()
                && registry
                    .pages
                    .get(&key)
                    .is_some_and(|weak| weak.upgrade().is_none())
            {
                cx.global_mut::<Registry>().pages.remove(&key);
            }
            page.page.take();
            if let Some(frame) = page.frame.take() {
                cx.drop_image(frame, None);
            }
        })
        .detach();
        let fixed = spec.bridge || spec.composed;
        let css = if fixed { (spec.width, spec.height) } else { known_size(&spec.key).unwrap_or((spec.width, spec.height)) };
        let content = if fixed { None } else { known_size(&spec.key) };
        Self {
            spec,
            page: None,
            slot: None,
            frame: None,
            failed: None,
            css,
            scale: 1.,
            launch_scale: 1.,
            full: false,
            snap: false,
            content,
            _measure: None,
            cursor: CursorStyle::Arrow,
            clicked: 0,
            hidden: cx.try_global::<Registry>().is_some_and(|registry| registry.hidden),
            _settle: None,
            _open: None,
            _listen: None,
        }
    }

    pub(crate) fn live(&self) -> bool {
        self.page.is_some()
    }

    pub(crate) fn has_frame(&self) -> bool {
        self.frame.is_some()
    }

    // A page shown by no surface yet (the replay viewer's next and previous): started at the size it will be shown at.
    pub(crate) fn warm(&mut self, css: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        if self.page.is_none() && self._open.is_none() {
            self.launch_scale = scale;
            self.css = (css.0.round().max(1.), css.1.round().max(1.));
            self.scale = scale;
            self.activate(cx);
        } else {
            let launch = self.launch_scale;
            self.want(Mode::Full, css, scale, launch, cx);
        }
    }

    // The document Chrome loads for this spec.
    fn document(&self, extra: &str) -> String {
        if self.spec.composed {
            return self.spec.html.to_string();
        }
        let theme = self.spec.theme.map(doc::theme_name);
        let html = doc::absolute_files(&self.spec.html, self.spec.origin.as_deref());
        doc::compose(&html, &self.spec.title, self.spec.interactive, extra, theme)
    }

    // A page whose size is given (prototypes, replay pages): never measured, never the shared live card.
    fn fixed(&self) -> bool {
        self.spec.bridge || self.spec.composed
    }

    // Takes one picture of the page and closes its tab (the replay card's thumbnail); the picture stays.
    pub(crate) fn snapshot(&mut self, cx: &mut Context<Self>) {
        if !self.snap {
            self.snap = true;
            self.activate(cx);
        }
    }

    // The canvas a Scale surface fits: the measured page, never less than the declared canvas.
    fn page_size(&self) -> (f32, f32) {
        self.content.unwrap_or((self.spec.width, self.spec.height))
    }

    // Measures the page once without a screencast, so the card takes its final size before going live.
    pub(crate) fn measure(&mut self, cx: &mut Context<Self>) {
        if self.fixed() || self.content.is_some() || self.page.is_some() || self._open.is_some() || self._measure.is_some() || self.spec.html.is_empty() {
            return;
        }
        let page_doc = self.document("");
        let (css, renderer, launch) = ((self.spec.width, self.spec.height), cx.svg_renderer(), self.launch_scale);
        let (notify, _) = async_channel::bounded(1);
        let slot = Arc::new(Slot::new(notify));
        let measuring = cx.background_spawn(async move {
            open_page(&renderer, launch, page_doc, css, 1., Open::Measure, slot).map(|(_, size)| size)
        });
        self._measure = Some(cx.spawn(async move |this, cx| {
            let size = measuring.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(Some(size)) = size {
                    this.set_content(size);
                }
                cx.notify();
            });
        }));
    }

    fn set_content(&mut self, size: (f32, f32)) {
        let size = (size.0.max(self.spec.width), size.1.max(self.spec.height));
        remember_size(&self.spec.key, size);
        self.content = Some(size);
    }

    pub(crate) fn sync(&mut self, spec: PageSpec, cx: &mut Context<Self>) {
        if spec == self.spec {
            return;
        }
        // A thumbnail is a still picture; a new theme or page takes a new one.
        if self.snap && self.page.is_none() && self._open.is_none() {
            self.spec = spec;
            self.activate(cx);
            return;
        }
        if let Some(theme) = spec.theme
            && self.spec.theme != spec.theme
        {
            // The page's theme script listens for this, so a toggle never reloads it (web: fxTheme).
            self.eval(&format!("postMessage({{fxTheme:'{}'}},'*')", doc::theme_name(theme)));
        }
        self.spec = spec;
        cx.notify();
    }

    fn eval(&self, expression: &str) {
        if let Some(page) = &self.page {
            page.chrome.send(
                "Runtime.evaluate",
                json!({ "expression": expression }),
                Some(&page.session),
            );
        }
    }

    // Hands a message to the page's bridge, as the web card's postMessage does.
    pub(crate) fn post(&self, message: Value) {
        self.eval(&format!("postMessage({message},'*')"));
    }

    // The bridge's named values and window.proto values, or None when the page is not live or does not answer.
    pub(crate) fn collect(&self, cx: &mut Context<Self>) -> Task<Option<Map<String, Value>>> {
        let Some(page) = &self.page else {
            return Task::ready(None);
        };
        let (chrome, session) = (page.chrome.clone(), page.session.clone());
        cx.background_spawn(async move {
            let expression = "new Promise(r=>{const t=setTimeout(()=>r(null),1500);const f=e=>{const d=e.data;if(d&&d.proto===1&&d.op==='values'){clearTimeout(t);removeEventListener('message',f);r(d.values)}};addEventListener('message',f);postMessage({proto:1,op:'collect'},'*')})";
            let reply = chrome
                .call(
                    "Runtime.evaluate",
                    json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }),
                    Some(&session),
                )
                .ok()?;
            reply.pointer("/result/value")?.as_object().cloned()
        })
    }

    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        match &self.page {
            // The file is written again first, so the reload comes up in the current theme and spec.
            Some(page) => {
                let _ = std::fs::write(&page.file, self.document(if self.spec.bridge && !self.spec.composed { doc::PROTO_BRIDGE } else { "" }));
                page.chrome.send("Page.reload", json!({}), Some(&page.session));
            }
            None => self.activate(cx),
        }
    }

    pub(crate) fn activate(&mut self, cx: &mut Context<Self>) {
        if self.page.is_some() || self._open.is_some() || self.spec.html.is_empty() {
            return;
        }
        if !self.fixed() {
            let me = cx.entity().downgrade();
            let previous = cx.default_global::<Registry>().live_card.replace(me.clone());
            if let Some(previous) = previous.and_then(|weak| weak.upgrade())
                && previous.entity_id() != me.entity_id()
            {
                previous.update(cx, |page, cx| {
                    if !page.full {
                        page.deactivate(cx)
                    }
                });
            }
        }
        self.failed = None;
        let (notify, changes) = async_channel::bounded(1);
        let slot = Arc::new(Slot::new(notify));
        self.slot = Some(slot.clone());
        let page_doc = self.document(if self.spec.bridge { doc::PROTO_BRIDGE } else { "" });
        let (css, scale, launch_scale) = (self.css, self.scale, self.launch_scale);
        let kind = if self.spec.bridge {
            Open::Bridge
        } else if self.content.is_some() || self.spec.composed {
            Open::Cast
        } else {
            Open::MeasureAndCast
        };
        let renderer = cx.svg_renderer();
        let opening = cx.background_spawn(async move {
            open_page(&renderer, launch_scale, page_doc, css, scale, kind, slot)
        });
        self._measure = None;
        self._open = Some(cx.spawn(async move |this, cx| {
            let result = opening.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((page, size)) => {
                        if let Some(size) = size {
                            this.set_content(size);
                            this.css = this.page_size();
                        }
                        // A surface asked for another size while the tab opened; frames only show once they match it.
                        let applied = size.unwrap_or(css);
                        if applied != this.css || (this.scale - scale).abs() >= 0.02 {
                            metrics(&page.chrome, &page.session, this.css, this.scale);
                            this.page = Some(page);
                            this.settle(cx);
                        } else {
                            this.page = Some(page);
                        }
                        if this.hidden {
                            this.pause_screencast();
                        }
                    }
                    Err(error) => this.failed = Some(error),
                }
                this.pull(cx);
            });
        }));
        self._listen = Some(cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.pull(cx)).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.hidden, hidden) == hidden {
            return;
        }
        if hidden {
            self.pause_screencast();
        } else if let Some(page) = &self.page {
            // Restarting the screencast sends a fresh frame; a static page may not, so settle takes a screenshot.
            metrics(&page.chrome, &page.session, self.css, self.scale);
            self.settle(cx);
        }
    }

    fn pause_screencast(&self) {
        if let Some(page) = &self.page {
            page.chrome.send("Page.stopScreencast", json!({}), Some(&page.session));
        }
    }

    fn deactivate(&mut self, cx: &mut Context<Self>) {
        self._open = None;
        self._listen = None;
        self._settle = None;
        self.page = None;
        self.slot = None;
        if let Some(frame) = self.frame.take() {
            cx.drop_image(frame, None);
        }
        self.cursor = CursorStyle::Arrow;
        cx.notify();
    }

    fn pull(&mut self, cx: &mut Context<Self>) {
        let Some(slot) = self.slot.clone() else { return };
        // Chrome went away: back to the picture; Replay or the next hover starts a new Chrome.
        if slot.closed.load(std::sync::atomic::Ordering::Acquire) {
            self.deactivate(cx);
            self.failed = Some("Chrome stopped".into());
            return;
        }
        if let Some((frame, shot)) = slot.frame.lock().ok().and_then(|mut frame| frame.take()) {
            // Right after a density change the screencast still sends a frame or two at the old one; showing it
            // would upscale a small bitmap, so it waits for a frame at the target density (asked for below).
            // Only a frame at the requested width is painted, the first one included: one from before the
            // viewport applied would show the page at another layout, scaled.
            let want = (self.css.0 * self.scale).round();
            let got = frame.size(0).width.0 as f32;
            if (got - want).abs() <= (want * 0.03).max(2.) {
                if let Some(old) = self.frame.replace(frame) {
                    cx.drop_image(old, None);
                }
                if self.snap && self._settle.is_none() {
                    self.close_after_snapshot(cx);
                }
            } else {
                cx.drop_image(frame, None);
                if !shot {
                    self.settle(cx);
                }
            }
        }
        if let Some(cursor) = slot.cursor.lock().ok().and_then(|mut cursor| cursor.take()) {
            self.cursor = css_cursor(&cursor);
        }
        // The bridge says hello while the page loads, before its handle is here to answer; those wait in the slot.
        let events = if self.page.is_some() {
            slot.events.lock().map(|mut events| std::mem::take(&mut *events)).unwrap_or_default()
        } else {
            Vec::new()
        };
        for event in events {
            cx.emit(PageEvent::Bridge(event));
        }
        cx.notify();
    }

    // Entrance animations get time to finish before the tab closes on the last picture.
    fn close_after_snapshot(&mut self, cx: &mut Context<Self>) {
        self._settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            let _ = this.update(cx, |this, cx| {
                this._settle = None;
                this._open = None;
                this._listen = None;
                this.page = None;
                this.slot = None;
                cx.notify();
            });
        }));
    }

    // A static page sends no new screencast frame after a density change, so a screenshot at that density stands in.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self._settle.is_some() {
            return;
        }
        self._settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
            let _ = this.update(cx, |this, _| this._settle = None);
            let _ = this.update(cx, |this, _| {
                if let (Some(page), Some(slot)) = (&this.page, &this.slot) {
                    page.chrome.capture(&page.session, slot);
                }
            });
        }));
    }

    // A surface asks for its viewport; the card's request waits while a full-screen surface owns the page.
    fn want(&mut self, mode: Mode, css: (f32, f32), scale: f32, launch_scale: f32, cx: &mut Context<Self>) {
        if mode == Mode::Card && self.full {
            return;
        }
        if self.page.is_none() {
            self.launch_scale = launch_scale;
        }
        let css = (css.0.round().max(1.), css.1.round().max(1.));
        let same = css == self.css && (scale - self.scale).abs() < 0.02;
        self.css = css;
        self.scale = scale;
        if same {
            return;
        }
        if let Some(page) = self.page.as_ref().filter(|_| !self.hidden) {
            metrics(&page.chrome, &page.session, css, scale);
            self.settle(cx);
        }
    }

    fn mouse(&self, kind: &str, point: (f64, f64), button: Option<MouseButton>, clicks: usize, mods: gpui::Modifiers, wheel: (f32, f32)) {
        let Some(page) = &self.page else { return };
        let (w, h) = (f64::from(self.css.0), f64::from(self.css.1));
        let (button, mask) = match button {
            Some(MouseButton::Left) => ("left", 1),
            Some(MouseButton::Right) => ("right", 2),
            Some(MouseButton::Middle) => ("middle", 4),
            _ => ("none", 0),
        };
        let (x, y) = (point.0.clamp(0., w), point.1.clamp(0., h));
        let mut params = json!({
            "type": kind,
            "x": x,
            "y": y,
            "modifiers": input::modifiers(mods) as u8,
            "button": button,
            "buttons": if kind == "mouseReleased" { 0 } else { mask },
            "clickCount": clicks.min(3),
        });
        if kind == "mouseWheel" {
            params["deltaX"] = json!(wheel.0);
            params["deltaY"] = json!(wheel.1);
        }
        page.chrome.send("Input.dispatchMouseEvent", params, Some(&page.session));
        if kind == "mouseMoved"
            && let Some(slot) = &self.slot
        {
            page.chrome.query_cursor(&page.session, slot, x, y);
        }
    }

    fn key(&self, key: &Keystroke, down: bool, repeat: bool, cx: &mut Context<Self>) {
        let Some(page) = &self.page else { return };
        if input::is_paste(key) {
            if down
                && let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                && text.len() <= 64 * 1024
            {
                page.chrome.send("Input.insertText", json!({ "text": text }), Some(&page.session));
            }
            return;
        }
        let input = input::key_input(key, down);
        let kind = if !down {
            "keyUp"
        } else if input.text.is_empty() {
            "rawKeyDown"
        } else {
            "keyDown"
        };
        let mut params = json!({
            "type": kind,
            "key": input.key,
            "code": input.code,
            "windowsVirtualKeyCode": input.key_code,
            "nativeVirtualKeyCode": input.key_code,
            "modifiers": input.mods as u8,
            "autoRepeat": repeat,
        });
        if kind == "keyDown" {
            params["text"] = json!(input.text);
            params["unmodifiedText"] = json!(input.text);
        }
        page.chrome.send("Input.dispatchKeyEvent", params, Some(&page.session));
    }
}

fn css_cursor(css: &str) -> CursorStyle {
    match css {
        "pointer" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "crosshair" => CursorStyle::Crosshair,
        "grab" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "ew-resize" => CursorStyle::ResizeLeftRight,
        "ns-resize" => CursorStyle::ResizeUpDown,
        "col-resize" => CursorStyle::ResizeColumn,
        "row-resize" => CursorStyle::ResizeRow,
        _ => CursorStyle::Arrow,
    }
}

// The screencast renders at the emulated device scale, so the frames arrive at the pixels the card or dialog draws.
fn metrics(chrome: &Chrome, session: &str, css: (f32, f32), scale: f32) {
    let (width, height) = css;
    chrome.send(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": width as u32, "height": height as u32, "deviceScaleFactor": scale, "mobile": false }),
        Some(session),
    );
    chrome.send("Page.stopScreencast", json!({}), Some(session));
    chrome.send(
        "Page.startScreencast",
        json!({
            "format": "png",
            "maxWidth": (width * scale).ceil() as u32,
            "maxHeight": (height * scale).ceil() as u32,
            "everyNthFrame": 1,
        }),
        Some(session),
    );
}

// Runs off the UI thread: starts Chrome if needed, opens a tab on the page file and starts its screencast.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    // A prototype: bridge binding, screencast at the box it is given.
    Bridge,
    // A render_ui page whose size is known.
    Cast,
    // A render_ui page: measure first, then screencast at the whole page.
    MeasureAndCast,
    // Only the size; the tab closes right after.
    Measure,
}

fn open_page(
    renderer: &gpui::SvgRenderer,
    launch_scale: f32,
    page_doc: String,
    css: (f32, f32),
    scale: f32,
    kind: Open,
    slot: Arc<Slot>,
) -> Result<(Page, Option<(f32, f32)>), String> {
    let bridge = kind == Open::Bridge;
    let chrome = Chrome::shared(renderer, launch_scale)?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    page_doc.hash(&mut hasher);
    let file = chrome.pages_dir.join(format!("{:016x}-{}.html", hasher.finish(), slot_id(&slot)));
    // Owns everything opened from here on; an early return drops it, which closes the tab and removes the file.
    let mut page = Page {
        chrome: chrome.clone(),
        target: String::new(),
        session: String::new(),
        file: file.clone(),
    };
    std::fs::write(&file, page_doc).map_err(|e| e.to_string())?;
    let target = chrome.call("Target.createTarget", json!({ "url": "about:blank" }), None)?;
    page.target = target["targetId"].as_str().ok_or("no target id")?.to_owned();
    let attached = chrome.call(
        "Target.attachToTarget",
        json!({ "targetId": page.target, "flatten": true }),
        None,
    )?;
    page.session = attached["sessionId"].as_str().ok_or("no session id")?.to_owned();
    let session = page.session.clone();
    chrome.route(&session, slot);
    chrome.send("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }), Some(&session));
    if bridge {
        chrome.call("Runtime.addBinding", json!({ "name": "__protoHost" }), Some(&session))?;
        // Binding calls are only reported once Runtime is enabled.
        chrome.call("Runtime.enable", json!({}), Some(&session))?;
    }
    chrome.call("Page.enable", json!({}), Some(&session))?;
    let url = chrome::file_url(&file);
    // The web's sandbox="allow-scripts": the page never leaves its file, opens windows, submits forms or reads other files.
    chrome.guard(&session, &page.target, &url)?;
    let loaded = chrome.on_load(&session);
    chrome.call("Page.navigate", json!({ "url": url }), Some(&session))?;
    loaded
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|_| "The page did not load".to_owned())?;
    let mut size = None;
    let mut css = css;
    if matches!(kind, Open::Measure | Open::MeasureAndCast) {
        chrome.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": css.0 as u32, "height": css.1 as u32, "deviceScaleFactor": 1, "mobile": false }),
            Some(&session),
        )?;
        let measured = chrome.call(
            "Runtime.evaluate",
            json!({ "expression": MEASURE, "awaitPromise": true, "returnByValue": true }),
            Some(&session),
        )?;
        if let Some([w, h]) = measured.pointer("/result/value").and_then(Value::as_array).map(|v| [v.first().and_then(Value::as_f64), v.get(1).and_then(Value::as_f64)])
            && let (Some(w), Some(h)) = (w, h)
        {
            let measured = ((w as f32).clamp(1., 8000.), (h as f32).clamp(1., 8000.));
            css = (css.0.max(measured.0), css.1.max(measured.1));
            size = Some(css);
        }
    }
    if kind != Open::Measure {
        metrics(&chrome, &session, css, scale);
    }
    Ok((page, size))
}

// Two pages of the same HTML (a card and a measure pass) get files of their own.
fn slot_id(slot: &Arc<Slot>) -> usize {
    Arc::as_ptr(slot) as usize
}

struct SurfaceView {
    page: Entity<LivePage>,
    mode: Mode,
    fit: Fit,
    inert: bool,
    staged: Option<Staged>,
    focus: FocusHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    // A press started on this surface: moves and the release go to the page even outside its bounds.
    dragging: Rc<Cell<bool>>,
}

impl SurfaceView {
    fn new(page: Entity<LivePage>, mode: Mode, fit: Fit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        observe_visibility(window, cx);
        if mode == Mode::Full {
            let launch = window.scale_factor();
            page.update(cx, |page, cx| {
                page.full = true;
                page.launch_scale = if page.live() { page.launch_scale } else { launch };
                page.activate(cx);
                cx.notify();
            });
            let owned = page.downgrade();
            cx.on_release(move |_, cx| {
                if let Some(page) = owned.upgrade() {
                    page.update(cx, |page, cx| {
                        page.full = false;
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        Self {
            page,
            mode,
            fit,
            inert: false,
            staged: None,
            focus: cx.focus_handle(),
            bounds: Rc::new(Cell::new(None)),
            dragging: Rc::new(Cell::new(false)),
        }
    }

    // The CSS viewport and device scale this surface shows the page at.
    fn viewport(&self, window: &Window, cx: &App) -> ((f32, f32), f32) {
        let page = self.page.read(cx);
        let spec = &page.spec;
        let size = page.page_size();
        let scale = window.scale_factor();
        // A staged surface knows its size before layout; the first render must not ask for the declared canvas.
        if let Some(staged) = self.staged {
            return match self.fit {
                Fit::Reflow => ((staged.width, staged.height), scale),
                Fit::Scale => (size, (scale * staged.width / size.0).clamp(0.25, 8.)),
            };
        }
        match (self.fit, self.bounds.get()) {
            (Fit::Scale, Some(bounds)) => (
                size,
                (scale * f32::from(bounds.size.width) / size.0).clamp(0.25, 8.),
            ),
            (Fit::Scale, None) if self.mode == Mode::Full => (size, scale * full_zoom(size, window)),
            (Fit::Reflow, Some(bounds)) => (
                (f32::from(bounds.size.width), f32::from(bounds.size.height)),
                scale,
            ),
            _ => ((spec.width, spec.height), scale),
        }
    }

    fn page_point(&self, position: Point<Pixels>, cx: &App) -> Option<(f64, f64)> {
        let bounds = self.bounds.get()?;
        let css = self.page.read(cx).css;
        let zoom = f32::from(bounds.size.width) / css.0;
        if zoom <= 0. {
            return None;
        }
        let x = f32::from(position.x - bounds.origin.x) / zoom;
        let y = f32::from(position.y - bounds.origin.y) / zoom;
        Some((f64::from(x), f64::from(y)))
    }

    // The card yields paint and input to the full-screen surface while it is open.
    fn shows(&self, cx: &App) -> bool {
        self.mode == Mode::Full || !self.page.read(cx).full
    }

    fn active(&self, cx: &App) -> bool {
        !self.inert && self.shows(cx)
    }

    fn mouse(&self, kind: &str, position: Point<Pixels>, button: Option<MouseButton>, clicks: usize, mods: gpui::Modifiers, wheel: Point<Pixels>, cx: &mut App) {
        if !self.active(cx) {
            return;
        }
        let Some(point) = self.page_point(position, cx) else { return };
        let zoom = self
            .bounds
            .get()
            .map_or(1., |b| f32::from(b.size.width) / self.page.read(cx).css.0)
            .max(0.1);
        let wheel = (-f32::from(wheel.x) / zoom, -f32::from(wheel.y) / zoom);
        self.page.read(cx).mouse(kind, point, button, clicks, mods, wheel);
    }
}

// The full-screen dialog: centered with the kit's 16 px edge margin on every side, like the web's inset .focus (styles.css:1520).
const DIALOG_MARGIN: f32 = 16.;
// The dialog's own 16 px padding top and bottom, its 14 px title row and the 16 px gap under it (measured).
const DIALOG_CHROME_H: f32 = 16. + 16. + 14. + 16.;

pub(crate) fn full_dialog_width(window: &Window) -> Pixels {
    window.viewport_size().width - px(2. * DIALOG_MARGIN)
}

// The stage under the dialog title, in which the page is contain-fit.
fn full_room(window: &Window) -> (f32, f32) {
    let viewport = window.viewport_size();
    (
        f32::from(viewport.width) - 2. * DIALOG_MARGIN - 32.,
        (f32::from(viewport.height) - 2. * DIALOG_MARGIN - DIALOG_CHROME_H).max(100.),
    )
}

// Contain-fit: the whole page, never cropped, zoomed up to 3x like the web's stage.
fn full_zoom(size: (f32, f32), window: &Window) -> f32 {
    let (room_w, room_h) = full_room(window);
    (room_w / size.0).min(room_h / size.1).clamp(0.05, 3.)
}

// Room the prototype dialog leaves for the page between its tabs and its form.
pub(crate) fn full_reflow_height(window: &Window) -> f32 {
    (full_room(window).1 - 110.).max(200.)
}

impl Render for SurfaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (css, scale) = self.viewport(window, cx);
        let (mode, launch) = (self.mode, window.scale_factor());
        self.page.update(cx, |page, cx| page.want(mode, css, scale, launch, cx));
        let active = self.active(cx);
        let shows = self.shows(cx);
        let page = self.page.read(cx);
        let spec = page.spec.clone();
        let (w, h) = page.page_size();
        let frame = page.frame.clone().filter(|_| shows);
        // Painted at one scale for both axes, anchored top left: a frame for an older height is cropped or
        // short for a moment instead of stretched.
        let box_w = self.staged.map(|s| s.width).or(self.bounds.get().map(|b| f32::from(b.size.width))).unwrap_or(page.css.0);
        let frame_h = frame.as_ref().map(|f| {
            let size = f.size(0);
            box_w * size.height.0 as f32 / (size.width.0 as f32).max(1.)
        });
        let failed = page.failed.clone();
        let cursor = if active { page.cursor } else { CursorStyle::Arrow };
        let bounds = self.bounds.clone();
        let (dragging, me) = (self.dragging.clone(), cx.entity().downgrade());
        let io = canvas(move |b, _, _| bounds.set(Some(b)), move |_, _, window, _| {
            // gpui sends a div's move and up only while it is hovered, so a drag listens window-wide until release.
            if !dragging.get() {
                return;
            }
            let moved = me.clone();
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let _ = moved.update(cx, |view, cx| {
                        view.mouse("mouseMoved", event.position, event.pressed_button, 0, event.modifiers, Point::default(), cx);
                    });
                }
            });
            let (released, dragging) = (me.clone(), dragging.clone());
            window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture && dragging.replace(false) {
                    let _ = released.update(cx, |view, cx| {
                        let clicks = view.page.read(cx).clicked;
                        view.mouse("mouseReleased", event.position, Some(event.button), clicks, event.modifiers, Point::default(), cx);
                        cx.notify();
                    });
                }
            });
        })
            .absolute()
            .inset_0()
            .size_full();
        let label = if spec.title.is_empty() { "Visual".to_owned() } else { spec.title.clone() };
        let radius = self.staged.map_or(0., |staged| staged.radius);
        let mut stage = div()
            .id("live-frame")
            .role(gpui::Role::Document)
            .aria_label(label)
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .cursor(cursor)
            .map(|stage| match (self.staged, self.mode, self.fit) {
                (Some(staged), _, _) => stage.flex_none().w(px(staged.width)).h(px(staged.height)).rounded(px(staged.radius)),
                // The web's .vbox: the canvas at its own size, scaled down to fit the column.
                // The whole page shows: fit to the column, and to the room the chat leaves when it is tall,
                // so the card with its header fits on screen (window less the app bars, composer and card header).
                (None, Mode::Card, Fit::Scale) => {
                    let height = f32::from(window.viewport_size().height);
                    let cap = (0.8 * height).min(height - 260.).max(200.);
                    stage.w_full().max_w(px(w.min(cap * w / h))).mx_auto().aspect_ratio(w / h)
                }
                // The web's .pro-box: the column's width up to the canvas, at the canvas height.
                (None, Mode::Card, Fit::Reflow) => stage.w_full().max_w(px(w)).h(px(h)),
                (None, Mode::Full, Fit::Scale) => {
                    let zoom = full_zoom((w, h), window);
                    stage.flex_none().w(px(w * zoom)).h(px(h * zoom))
                }
                (None, Mode::Full, Fit::Reflow) => stage.w_full().h(px(full_reflow_height(window))),
            })
            .child(io)
            .when_some(spec.still.clone().filter(|_| frame.is_none() && self.fit == Fit::Scale), |stage, still| {
                stage.child(img(still).absolute().inset_0().size_full().object_fit(ObjectFit::Contain))
            })
            .when_some(frame.zip(frame_h), |stage, (frame, h)| {
                stage.child(img(frame).absolute().top_0().left_0().w(px(box_w)).h(px(h)).object_fit(ObjectFit::Fill).rounded(px(radius)))
            })
            .when(self.mode == Mode::Card && self.fit == Fit::Scale && self.staged.is_none(), |stage| {
                stage.on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                    if *hovered && view.active(cx) {
                        view.page.update(cx, |page, cx| page.activate(cx));
                    }
                }))
            })
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, _, cx| {
                // Esc stays with the full-screen dialog, which closes on it.
                if view.mode == Mode::Full && event.keystroke.key == "escape" {
                    return;
                }
                if view.active(cx) && view.page.read(cx).live() {
                    view.page.update(cx, |page, cx| page.key(&event.keystroke, true, event.is_held, cx));
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| {
                if view.active(cx) && view.page.read(cx).live() {
                    view.page.update(cx, |page, cx| page.key(&event.keystroke, false, false, cx));
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                if view.dragging.get() {
                    return;
                }
                if view.active(cx) && !view.page.read(cx).live() && view.fit == Fit::Scale {
                    view.page.update(cx, |page, cx| page.activate(cx));
                }
                view.mouse("mouseMoved", event.position, event.pressed_button, 0, event.modifiers, Point::default(), cx);
            }));
        if (spec.interactive || self.mode == Mode::Full) && self.staged.is_none() {
            // A page that scrolls takes the wheel; a still one leaves it to the chat (web: pointer-events).
            stage = stage.on_scroll(cx.listener(|view, event: &gpui::ScrollEvent, _, cx| {
                if view.active(cx) && view.page.read(cx).live() {
                    view.mouse("mouseWheel", event.position, None, 0, event.modifiers, event.delta.pixel_delta(px(40.)), cx);
                    cx.stop_propagation();
                }
            }));
        }
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            stage = stage
                .on_mouse_down(
                    button,
                    cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                        if !view.active(cx) {
                            return;
                        }
                        view.focus.focus(window, cx);
                        view.page.update(cx, |page, cx| {
                            page.activate(cx);
                            page.clicked = event.click_count;
                        });
                        view.mouse("mousePressed", event.position, Some(event.button), event.click_count, event.modifiers, Point::default(), cx);
                        view.dragging.set(true);
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(|view, event: &gpui::MouseUpEvent, _, cx| {
                        if view.dragging.get() {
                            return;
                        }
                        let clicks = view.page.read(cx).clicked;
                        view.mouse("mouseReleased", event.position, Some(event.button), clicks, event.modifiers, Point::default(), cx);
                    }),
                );
        }
        // No Chrome: the picture stays, with a short note on why it is not live.
        stage.when_some(failed, |stage, failed| {
            use gpui_component::ActiveTheme as _;
            stage.child(
                div()
                    .absolute()
                    .left(px(8.))
                    .bottom(px(8.))
                    .max_w(px(w - 16.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_color(cx.theme().muted_foreground)
                    .text_size(px(12.))
                    .truncate()
                    .child(format!("Live view unavailable: {failed}")),
            )
        })
    }
}
