// Live render_ui / ask_prototype pages: cards paint frames from the app's own headless Chrome and forward input.
// The card and Focus surface share one LivePage per canvas.
mod chrome;
mod doc;
pub(crate) mod input;
pub(crate) use doc::{compose_replay, theme_name};

// Stops the app's Chrome; main registers it for app quit.
pub(crate) fn stop() {
    chrome::stop();
}

use crate::theme::{Appearance, Palette, focus_overlay::{FocusMode, FocusOverlay, close_focus, focus_lite, open_focus}};
use chrome::{Chrome, Slot};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, CursorStyle, ElementId, Entity, EventEmitter,
    FocusHandle, Global, InteractiveElement, IntoElement, Keystroke, MouseButton, ObjectFit,
    ParentElement, Pixels, Point, Render, RenderImage, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, WeakEntity, Window, canvas, div, img,
    prelude::FluentBuilder, px, size,
};
use serde_json::{Map, Value, json};
use std::{
    cell::Cell,
    collections::HashMap,
    hash::{Hash, Hasher},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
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
    Ready,
}

pub(crate) fn known_size(_: &str) -> Option<(f32, f32)> {
    // The surrounding card uses the declared canvas if no measured size is available.
    None
}

#[derive(Default)]
struct Registry {
    pages: HashMap<SharedString, WeakEntity<LivePage>>,
    // The main window is hidden: every page pauses its screencast, warmed replay neighbours included.
    hidden: bool,
    focus_open: bool,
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

pub(crate) fn set_focus_open(open: bool, cx: &mut App) {
    let registry = cx.default_global::<Registry>();
    if std::mem::replace(&mut registry.focus_open, open) == open {
        return;
    }
    let pages: Vec<_> = registry.pages.values().filter_map(WeakEntity::upgrade).collect();
    for page in pages {
        page.update(cx, |page, cx| page.update_cast(cx));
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

pub(crate) fn open_full(spec: PageSpec, palette: Palette, window: &mut Window, cx: &mut App) {
    let page = page_for(spec.clone(), cx);
    let (width, height) = page.read(cx).page_size();
    let title: SharedString = if spec.title.is_empty() {
        tr("Visual").into()
    } else {
        spec.title.clone().into()
    };
    let focus = FocusOverlay::new(title, palette, FocusMode::Fixed(size(px(width), px(height))), move |stage, _, _| {
        div().size_full().flex().items_center().justify_center().child(
            surface(page.clone(), Mode::Full, Fit::Scale).staged(Staged {
                width: f32::from(stage.size.width),
                height: f32::from(stage.size.height),
                radius: 0.,
            }).page_wheel(),
        )
    });
    open_focus(focus, window, cx);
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
        let lite = self.1.upgrade().is_some_and(|desktop| desktop.read(cx).lite_mode());
        let view = window.use_keyed_state(id, cx, |window, cx| {
            let page = page_for(spec, cx);
            SurfaceView::new(page, Mode::Card, Fit::Scale, window, cx)
        });
        let page = view.read(cx).page.clone();
        page.update(cx, |page, cx| page.sync(self.0, cx));
        view.update(cx, |view, _| view.lite = lite);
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
    page_wheel: bool,
}

// A frame at a size its parent decides, inside a parent that scrolls (the replay stage): the wheel stays with the parent.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Staged {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

pub(crate) fn surface(page: Entity<LivePage>, mode: Mode, fit: Fit) -> Surface {
    Surface { page, mode, fit, inert: false, staged: None, page_wheel: false }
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

    pub(crate) fn page_wheel(mut self) -> Self {
        self.page_wheel = true;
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
            view.page_wheel = self.page_wheel;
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
    frame: Option<Frame>,
    failed: Option<String>,
    // The viewport in CSS px and the device scale it is emulated at.
    css: (f32, f32),
    scale: f32,
    // The window scale Chrome was started at.
    launch_scale: f32,
    // A full-screen surface owns the viewport; the card shows its picture meanwhile.
    full: bool,
    full_viewport: Option<(f32, f32)>,
    visible: bool,
    casting: Option<bool>,
    reduced_motion: bool,
    manual_play: bool,
    // A thumbnail: the tab closes once the page has settled, keeping its last picture.
    snap: bool,
    cursor: CursorStyle,
    clicked: usize,
    // The window is hidden or minimized: the screencast stays stopped until it shows again.
    hidden: bool,
    first_frame_deadline: Option<Task<()>>,
    _settle: Option<Task<()>>,
    _activate: Option<Task<()>>,
    _open: Option<Task<()>>,
    _listen: Option<Task<()>>,
}

#[derive(Clone)]
struct Frame {
    image: Arc<RenderImage>,
    css: (f32, f32),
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
                cx.drop_image(frame.image, None);
            }
        })
        .detach();
        let css = (spec.width, spec.height);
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
            full_viewport: None,
            visible: false,
            casting: None,
            reduced_motion: false,
            manual_play: false,
            snap: false,
            cursor: CursorStyle::Arrow,
            clicked: 0,
            hidden: cx.try_global::<Registry>().is_some_and(|registry| registry.hidden),
            first_frame_deadline: None,
            _settle: None,
            _activate: None,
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

    pub(crate) fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub(crate) fn full_frame_ready(&self) -> bool {
        self.failed.is_some()
            || self.frame.as_ref().is_some_and(|frame| Some(frame.css) == self.full_viewport)
    }

    // A page shown by no surface yet (the replay viewer's next and previous): started at the size it will be shown at.
    pub(crate) fn warm(&mut self, css: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        // Replay pages belong to Focus even before a surface can paint them.
        self.full = true;
        self.visible = true;
        self.want(Mode::Full, css, scale, scale, cx);
        self.update_cast(cx);
        if self.failed.is_none() {
            self.activate(cx);
        }
    }

    // The document Chrome loads for this spec.
    fn document(&self, extra: &str) -> String {
        if self.spec.composed {
            return self.spec.html.to_string();
        }
        let theme = self.spec.theme.map(doc::theme_name);
        let html = doc::absolute_files(&self.spec.html, self.spec.origin.as_deref());
        let composed = doc::compose(&html, &self.spec.title, self.spec.interactive, extra, theme);
        if self.spec.bridge {
            composed
        } else {
            doc::visual_canvas(&composed, self.spec.width, self.spec.height)
        }
    }

    fn visual(&self) -> bool {
        !self.spec.bridge && !self.spec.composed
    }

    // Takes one picture of the page and closes its tab (the replay card's thumbnail); the picture stays.
    pub(crate) fn snapshot(&mut self, cx: &mut Context<Self>) {
        if !self.snap {
            self.snap = true;
            self.visible = true;
            self.activate(cx);
        }
    }

    fn page_size(&self) -> (f32, f32) {
        (self.spec.width, self.spec.height)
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
        self.manual_play = true;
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
        self.failed = None;
        let (notify, changes) = async_channel::bounded(1);
        let slot = Arc::new(Slot::new(notify));
        self.slot = Some(slot.clone());
        let page_doc = self.document(if self.spec.bridge { doc::PROTO_BRIDGE } else { "" });
        let (css, scale, launch_scale) = (self.css, self.scale, self.launch_scale);
        let renderer = cx.svg_renderer();
        let reduced_motion = self.reduced_motion;
        let opening = cx.background_spawn(async move {
            open_page(&renderer, launch_scale, page_doc, css, scale, reduced_motion, slot)
        });
        self._open = Some(cx.spawn(async move |this, cx| {
            let result = opening.await;
            let _ = this.update(cx, |this, cx| {
                this._open = None;
                match result {
                    Ok(page) => {
                        this.page = Some(page);
                        this.update_cast(cx);
                    }
                    Err(error) => this.fail(error, cx),
                }
                this.pull(cx);
                cx.notify();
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

    fn activate_after_layout(&mut self, cx: &mut Context<Self>) {
        if self._activate.is_some() || self._open.is_some() || self.live() {
            return;
        }
        // Wayland can report a provisional scale before the first configure.
        self._activate = Some(cx.spawn(async move |page, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
            let _ = page.update(cx, |page, cx| {
                page._activate = None;
                if page.should_cast(cx) {
                    page.activate(cx);
                }
            });
        }));
    }

    fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.hidden, hidden) == hidden {
            return;
        }
        self.update_cast(cx);
    }

    fn should_cast(&self, cx: &App) -> bool {
        let covered = !self.full && cx.try_global::<Registry>().is_some_and(|registry| registry.focus_open);
        self.visible && !self.hidden && !covered
    }

    fn update_cast(&mut self, cx: &mut Context<Self>) {
        let running = self.should_cast(cx);
        if self.casting == Some(running) {
            return;
        }
        if let Some(page) = &self.page {
            self.casting = Some(running);
            if self.visual() {
                page.chrome.send("Page.setWebLifecycleState", json!({
                    "state": if running { "active" } else { "frozen" }
                }), Some(&page.session));
            }
            if running {
                set_motion(&page.chrome, &page.session, self.reduced_motion);
                metrics(&page.chrome, &page.session, self.css, self.scale);
                self.settle(cx);
                if self.spec.composed && self.spec.interactive && self.frame.is_none() {
                    self.first_frame_deadline = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                        let _ = this.update(cx, |page, cx| page.fail("The page did not paint".into(), cx));
                    }));
                }
            } else {
                self.first_frame_deadline = None;
                page.chrome.send("Page.stopScreencast", json!({}), Some(&page.session));
            }
        }
    }

    fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.first_frame_deadline = None;
        self._open = None;
        self._listen = None;
        self._settle = None;
        self.page = None;
        self.slot = None;
        self.casting = None;
        if let Some(frame) = self.frame.take() {
            cx.drop_image(frame.image, None);
        }
        self.cursor = CursorStyle::Arrow;
        cx.notify();
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.deactivate(cx);
        self.failed = Some(error);
        cx.emit(PageEvent::Ready);
    }

    fn pull(&mut self, cx: &mut Context<Self>) {
        let Some(slot) = self.slot.clone() else { return };
        // Chrome went away: back to the picture; Replay or the next hover starts a new Chrome.
        if slot.closed.load(std::sync::atomic::Ordering::Acquire) {
            self.fail("Chrome stopped".into(), cx);
            return;
        }
        let mut changed = false;
        if let Some((image, shot)) = slot.frame.lock().ok().and_then(|mut frame| frame.take()) {
            let got = image.size(0);
            let matches = [
                (got.width.0, self.css.0),
                (got.height.0, self.css.1),
            ].into_iter().all(|(pixels, css)| (pixels as f32 - css * self.scale).abs() <= 2.);
            if self.casting == Some(true) && matches {
                changed = true;
                self.first_frame_deadline = None;
                if let Some(old) = self.frame.replace(Frame { image, css: self.css }) {
                    cx.drop_image(old.image, None);
                } else {
                    cx.emit(PageEvent::Ready);
                }
                if self.snap && self._settle.is_none() {
                    self.close_after_snapshot(cx);
                }
            } else {
                cx.drop_image(image, None);
                if self.casting == Some(true) && !shot {
                    self.settle(cx);
                }
            }
        }
        if let Some(cursor) = slot.cursor.lock().ok().and_then(|mut cursor| cursor.take()) {
            let cursor = css_cursor(&cursor);
            changed |= std::mem::replace(&mut self.cursor, cursor) != cursor;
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
        if changed {
            cx.notify();
        }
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
                this.casting = None;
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
                if this.casting == Some(true) && let (Some(page), Some(slot)) = (&this.page, &this.slot) {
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
        if css == self.css && (scale - self.scale).abs() * css.0.max(css.1) < 0.5 {
            return;
        }
        self.css = css;
        self.scale = scale;
        if let Some(page) = self.page.as_ref().filter(|_| self.casting == Some(true)) {
            metrics(&page.chrome, &page.session, css, scale);
            self.settle(cx);
        }
    }

    fn mouse(&self, kind: &str, point: (f64, f64), button: Option<MouseButton>, clicks: usize, mods: gpui::Modifiers, wheel: (f32, f32)) {
        let Some(page) = &self.page else { return };
        let (button, mask) = match button {
            Some(MouseButton::Left) => ("left", 1),
            Some(MouseButton::Right) => ("right", 2),
            Some(MouseButton::Middle) => ("middle", 4),
            _ => ("none", 0),
        };
        let (x, y) = if mask == 0 {
            point
        } else {
            // Chrome drops drags outside its viewport, including a captured pointer's release.
            (point.0.clamp(0.5, f64::from(self.css.0 - 0.5)), point.1.clamp(0.5, f64::from(self.css.1 - 0.5)))
        };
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
            page.chrome.query_cursor(&page.session, slot, x, y, self.visual());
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

pub(crate) fn failure_text(error: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if let Some(error) = error.strip_prefix("Chrome did not start: ") {
        return Cow::Owned(trf("Chrome did not start: {error}", &[("error", &error)]));
    }
    if let Some(status) = error.strip_prefix("The page did not load (HTTP ").and_then(|text| text.strip_suffix(')')) {
        return Cow::Owned(trf("The page did not load (HTTP {status})", &[("status", &status)]));
    }
    if let Some(method) = error.strip_suffix(" timed out") {
        return Cow::Owned(trf("{method} timed out", &[("method", &method)]));
    }
    Cow::Borrowed(match error {
        "The page did not paint" => tr("The page did not paint"),
        "The page did not load" => tr("The page did not load"),
        "The page is empty" => tr("The page is empty"),
        "The page is too large" => tr("The page is too large"),
        "The page did not load completely" => tr("The page did not load completely"),
        "The page is unavailable" => tr("The page is unavailable"),
        "The replay is unavailable." => tr("The replay is unavailable."),
        "The local server did not answer." => tr("The local server did not answer."),
        "Not connected." => tr("Not connected."),
        "Chrome stopped" => tr("Chrome stopped"),
        "Chrome is not reading" => tr("Chrome is not reading"),
        "Chrome lock poisoned" => tr("Chrome lock poisoned"),
        "no target id" => tr("no target id"),
        "no session id" => tr("no session id"),
        "Live cards need Linux or macOS." => tr("Live cards need Linux or macOS."),
        "No Chrome or Chromium was found for live cards." => tr("No Chrome or Chromium was found for live cards."),
        "No cache folder for live cards." => tr("No cache folder for live cards."),
        _ => error,
    })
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

fn set_motion(chrome: &Chrome, session: &str, reduced: bool) {
    chrome.send("Emulation.setEmulatedMedia", json!({
        "features": [{"name": "prefers-reduced-motion", "value": if reduced { "reduce" } else { "no-preference" }}]
    }), Some(session));
}

// Runs off the UI thread while Chrome opens the page file.
fn open_page(
    renderer: &gpui::SvgRenderer,
    launch_scale: f32,
    page_doc: String,
    css: (f32, f32),
    scale: f32,
    reduced_motion: bool,
    slot: Arc<Slot>,
) -> Result<Page, String> {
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
    chrome.call("Runtime.addBinding", json!({ "name": "__protoHost" }), Some(&session))?;
    chrome.call("Runtime.enable", json!({}), Some(&session))?;
    chrome.call("Page.enable", json!({}), Some(&session))?;
    set_motion(&chrome, &session, reduced_motion);
    chrome.call("Emulation.setDeviceMetricsOverride", json!({
        "width": css.0 as u32, "height": css.1 as u32, "deviceScaleFactor": scale, "mobile": false
    }), Some(&session))?;
    let url = chrome::file_url(&file);
    // The web's sandbox="allow-scripts": the page never leaves its file, opens windows, submits forms or reads other files.
    chrome.guard(&session, &page.target, &url)?;
    let loaded = chrome.on_load(&session);
    let navigation = chrome.call("Page.navigate", json!({ "url": url }), Some(&session))?;
    if let Some(error) = navigation["errorText"].as_str() {
        return Err(error.to_owned());
    }
    loaded
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|_| "The page did not load".to_owned())?;
    Ok(page)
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
    page_wheel: bool,
    inline_frame: Option<Frame>,
    lite: bool,
    focus: FocusHandle,
    _keys: Subscription,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    layout: Rc<Cell<Option<SurfaceLayout>>>,
    // A press started on this surface: moves and the release go to the page even outside its bounds.
    dragging: Rc<Cell<Option<MouseButton>>>,
}

#[derive(Clone, Copy, PartialEq)]
struct SurfaceLayout {
    css: (f32, f32),
    scale: f32,
    launch: f32,
    visible: bool,
    lite: bool,
    reduced_motion: bool,
}

impl SurfaceView {
    fn new(page: Entity<LivePage>, mode: Mode, fit: Fit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        observe_visibility(window, cx);
        let focus = cx.focus_handle();
        if mode == Mode::Full {
            page.update(cx, |page, cx| {
                page.full = true;
                cx.notify();
            });
            cx.subscribe_in(&page, window, |view, _, event: &PageEvent, window, cx| {
                if matches!(event, PageEvent::Bridge(message) if message == "escape")
                    && view.active(cx) && view.focus.is_focused(window)
                {
                    close_focus(window, cx);
                }
            }).detach();
        }
        cx.on_release(|view, cx| {
            view.page.update(cx, |page, cx| {
                if view.mode == Mode::Full {
                    page.full = false;
                    page.full_viewport = None;
                } else if page.full {
                    return;
                }
                page.visible = false;
                page.update_cast(cx);
                cx.notify();
            });
        }).detach();
        let weak = cx.entity().downgrade();
        let key_focus = focus.clone();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if !key_focus.is_focused(window) {
                return;
            }
            let _ = weak.update(cx, |view, cx| {
                let page = view.page.read(cx);
                if view.active(cx) && page.live()
                    && !(page.spec.composed && event.keystroke.key == "escape")
                {
                    view.page.update(cx, |page, cx| page.key(&event.keystroke, true, false, cx));
                    cx.stop_propagation();
                }
            });
        });
        Self {
            page,
            mode,
            fit,
            inert: false,
            staged: None,
            page_wheel: false,
            inline_frame: None,
            lite: false,
            focus,
            _keys: keys,
            bounds: Rc::new(Cell::new(None)),
            layout: Rc::new(Cell::new(None)),
            dragging: Rc::new(Cell::new(None)),
        }
    }

    fn apply_layout(&mut self, layout: SurfaceLayout, cx: &mut Context<Self>) {
        let mode = self.mode;
        self.page.update(cx, |page, cx| {
            if mode == Mode::Card && page.full {
                return;
            }
            let reduced = layout.reduced_motion || (layout.lite && !page.manual_play);
            if std::mem::replace(&mut page.reduced_motion, reduced) != reduced
                && let Some(handle) = &page.page
            {
                set_motion(&handle.chrome, &handle.session, reduced);
            }
            page.visible = layout.visible;
            page.want(mode, layout.css, layout.scale, layout.launch, cx);
            if mode == Mode::Full {
                page.full_viewport = Some(page.css);
            }
            page.update_cast(cx);
            if layout.visible && !page.hidden && page.failed.is_none()
                && (mode == Mode::Full || !layout.lite || page.spec.still.is_none() || page.manual_play || page.spec.interactive)
            {
                page.activate_after_layout(cx);
            }
        });
    }

    // The card yields paint and input to the full-screen surface while it is open.
    fn shows(&self, cx: &App) -> bool {
        self.mode == Mode::Full || !self.page.read(cx).full
    }

    fn active(&self, cx: &App) -> bool {
        !self.inert && self.shows(cx)
            && (self.page.read(cx).spec.interactive || self.mode == Mode::Full)
    }

    fn mouse(&self, kind: &str, position: Point<Pixels>, button: Option<MouseButton>, clicks: usize, mods: gpui::Modifiers, wheel: Point<Pixels>, cx: &mut App) {
        if !self.active(cx) {
            return;
        }
        let Some(bounds) = self.bounds.get() else { return };
        let page = self.page.read(cx);
        let css = page.css;
        let (zx, zy) = if self.fit == Fit::Scale && !page.visual() {
            (f32::from(bounds.size.width) / css.0, f32::from(bounds.size.height) / css.1)
        } else { (1., 1.) };
        if zx <= 0. || zy <= 0. {
            return;
        }
        let x = f32::from(position.x - bounds.origin.x) / zx;
        let y = f32::from(position.y - bounds.origin.y) / zy;
        let point = (f64::from(x), f64::from(y));
        let wheel = (-f32::from(wheel.x) / zx, -f32::from(wheel.y) / zy);
        self.page.read(cx).mouse(kind, point, button, clicks, mods, wheel);
    }
}

impl Render for SurfaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active(cx);
        let shows = self.shows(cx);
        let page = self.page.read(cx);
        let (w, h) = page.page_size();
        let visual = page.visual();
        let frame = if shows {
            if self.mode == Mode::Card && let Some(frame) = &page.frame {
                self.inline_frame = Some(frame.clone());
            }
            page.frame.clone()
        } else {
            self.inline_frame.clone()
        };
        let still = (frame.is_none() && self.fit == Fit::Scale).then(|| page.spec.still.clone()).flatten();
        let interactive = page.spec.interactive;
        let label: SharedString = if page.spec.title.is_empty() {
            tr("Visual").into()
        } else {
            page.spec.title.clone().into()
        };
        let cursor = if active { page.cursor } else { CursorStyle::Arrow };
        let bounds = self.bounds.clone();
        let layout = self.layout.clone();
        let fit = self.fit;
        let radius = self.staged.map_or(px(0.), |staged| px(staged.radius));
        let reduced_motion = cx.reduce_motion();
        let lite = self.lite || focus_lite(cx);
        let (dragging, me) = (self.dragging.clone(), cx.entity().downgrade());
        let on_layout = me.clone();
        let io = canvas(move |b, window, cx| {
            bounds.set(Some(b));
            let launch = window.scale_factor();
            let (css, scale) = match fit {
                Fit::Scale if !visual => ((w, h), (launch * f32::from(b.size.width) / w).clamp(0.05, 8.)),
                _ => ((f32::from(b.size.width).round(), f32::from(b.size.height).round()), launch),
            };
            let next = SurfaceLayout {
                css,
                scale,
                launch,
                visible: shows && !b.intersect(&window.content_mask().bounds).is_empty(),
                lite,
                reduced_motion,
            };
            if layout.replace(Some(next)) != Some(next) {
                window.defer(cx, move |_, cx| {
                    let _ = on_layout.update(cx, |view, cx| view.apply_layout(next, cx));
                });
            }
        }, move |b, _, window, _| {
            if let Some(frame) = frame {
                let image = match fit {
                    Fit::Scale => b,
                    Fit::Reflow => Bounds::new(b.origin, size(px(frame.css.0), px(frame.css.1))),
                };
                let _ = window.paint_image(b, image, gpui::Corners::all(radius), frame.image, 0, false);
            }
            if !active {
                return;
            }
            let moved = me.clone();
            let pressed = dragging.clone();
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture && let Some(button) = pressed.get() {
                    let _ = moved.update(cx, |view, cx| {
                        view.mouse("mouseMoved", event.position, Some(button), 0, event.modifiers, Point::default(), cx);
                    });
                }
            });
            let (released, dragging) = (me.clone(), dragging.clone());
            window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture && dragging.get() == Some(event.button) {
                    dragging.set(None);
                    let _ = released.update(cx, |view, cx| {
                        let clicks = view.page.read(cx).clicked;
                        view.mouse("mouseReleased", event.position, Some(event.button), clicks, event.modifiers, Point::default(), cx);
                    });
                    cx.stop_propagation();
                }
            });
        })
            .absolute()
            .inset_0()
            .size_full();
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
                (None, Mode::Full, _) => stage.size_full(),
            })
            .when_some(still, |stage, still| {
                stage.child(img(still).absolute().inset_0().size_full().object_fit(ObjectFit::Contain))
            })
            .child(io)
            .on_key_up(cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| {
                if view.active(cx) && view.page.read(cx).live() {
                    view.page.update(cx, |page, cx| page.key(&event.keystroke, false, false, cx));
                    cx.stop_propagation();
                }
            }))
            .on_hover(cx.listener(|view, hovered: &bool, window, cx| {
                if !hovered && view.dragging.get().is_none() {
                    view.mouse("mouseMoved", window.mouse_position(), None, 0, Default::default(), Point::default(), cx);
                }
            }))
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                if view.dragging.get().is_none() {
                    view.mouse("mouseMoved", event.position, None, 0, event.modifiers, Point::default(), cx);
                }
            }));
        if (interactive || self.mode == Mode::Full) && (self.staged.is_none() || self.page_wheel) {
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
                        if !view.active(cx) || !view.page.read(cx).live() {
                            return;
                        }
                        view.focus.focus(window, cx);
                        view.page.update(cx, |page, _| {
                            page.clicked = event.click_count;
                        });
                        view.mouse("mousePressed", event.position, Some(event.button), event.click_count, event.modifiers, Point::default(), cx);
                        view.dragging.set(Some(event.button));
                        cx.stop_propagation();
                    }),
                );
        }
        stage
    }
}
use crate::i18n::{tr, trf};
