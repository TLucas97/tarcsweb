// Replay card and viewer: web Rich.tsx ReplayCard and Replay.tsx ReplayViewer, with pages live in the app's Chrome.
use super::*;
use crate::live_frame::{self, Fit, LivePage, Mode as SurfaceMode, PageEvent, PageSpec, Staged};
use crate::protocol::{ReplayPage, ServerMessage, ServerMessageReplayTheme};
use gpui::{
    AnyView, AppContext as _, Bounds, BoxShadow, Context, Entity, FocusHandle, Global, Hsla, Pixels,
    Render, ScrollHandle, Subscription, Task, canvas, point,
};
use gpui_component::scroll::ScrollableElement as _;
use serde_json::{Map, Value, json};
use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc, time::Instant};

// Web Replay.tsx: SEG_MAX, ADDED_MS, GAP and the quiz limits. MAX_H is the web's 20000 capped to a screencast Chrome can hold.
const SEG_MAX: usize = 24;
const ADDED_MS: u64 = 1200;
const MAX_H: f32 = 8000.;
const GAP: f32 = 12.;
const QUIZ_MAX: usize = 12;
const QUIZ_OPEN_MAX: usize = 4000;
const QUIZ_FOCUS_MS: u128 = 1500;
// Web styles.css: .fv-top/.fv-foot sit 16 px in, the bars are 42 px tall; the stage pads both ends past them (--rp-top/--rp-bot).
const BAR_INSET: f32 = 16.;
const BAR_H: f32 = 42.;
const STAGE_PAD: f32 = BAR_INSET + BAR_H + GAP;
// .rp inset 8px and border 1px; .rpstage scrollbar-gutter: stable both-edges with the app's 8px scrollbars.
const INSET: f32 = 8.;
const GUTTER: f32 = 8.;

// Web Replay.tsx and Rich.tsx icons, path for path.
const REPLAY_ICON: &str = "M2.8 8a5.2 5.2 0 1 0 1.6-3.8M2.6 2.4v2.9h2.9";
const PREV_ICON: &str = "M12.5 8h-9M7 4 3 8l4 4";
const NEXT_ICON: &str = "M3.5 8h9M9 4l4 4-4 4";
const OPEN_TAB_ICON: &str = "M12.5 9.5v3a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1h3M9.5 2.5h4v4M13.5 2.5l-6 6";
const SEND_ICON: &str = "M8 2.5v7.2M4.9 6.6 8 9.7l3.1-3.1M3 13.2h10";
const CLOSE_ICON: &str = "M4 4l8 8M12 4l-8 8";
const FULL_ICON: &str = "M7.5 1.5h3v3M10.5 1.5 7 5M4.5 10.5h-3v-3M1.5 10.5 5 7";

gpui::actions!(replay, [CloseReplay]);

fn icon(view_box: u8, path: &str, stroke: f32) -> gpui_component::Icon {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {view_box} {view_box}"><path d="{path}" fill="none" stroke="currentColor" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    gpui_component::Icon::empty().data(svg.as_bytes())
}

// What replay-load answered (web store.replays), by "session:item".
#[derive(Clone)]
pub(crate) struct Info {
    pub title: String,
    pub pages: Vec<ReplayPage>,
    pub themed: bool,
    pub quiz: Option<String>,
}

enum Load {
    // False once a request's answer was dropped (its session was left), so the card asks again.
    Loading(Rc<Cell<bool>>),
    Ready(Rc<Info>),
    Failed(String),
}

// Newest last; past INFOS_MAX the oldest goes. `refetched`: keys that already asked again after a 403/404.
#[derive(Default)]
struct Infos {
    loads: HashMap<String, Load>,
    order: Vec<String>,
    refetched: std::collections::HashSet<String>,
}

const INFOS_MAX: usize = 64;

impl Global for Infos {}

impl Infos {
    fn get(&self, key: &str) -> Option<&Load> {
        self.loads.get(key)
    }

    fn insert(&mut self, key: String, load: Load) {
        self.order.retain(|k| *k != key);
        self.order.push(key.clone());
        self.loads.insert(key, load);
        while self.order.len() > INFOS_MAX {
            let old = self.order.remove(0);
            self.loads.remove(&old);
            self.refetched.remove(&old);
        }
    }

    fn remove(&mut self, key: &str) {
        self.order.retain(|k| k != key);
        self.loads.remove(key);
    }
}

// A capture fixture puts its replay here, as replay-load would.
pub(crate) fn remember_info(key: String, info: Info, cx: &mut App) {
    cx.default_global::<Infos>().insert(key, Load::Ready(Rc::new(info)));
}

// A closed session's grants are revoked (server/session.ts close → revokeAll), so its replays are asked for again.
pub(crate) fn forget_closed(open: impl Fn(&str) -> bool, cx: &mut App) {
    let Some(infos) = cx.try_global::<Infos>() else { return };
    let gone: Vec<String> = infos.order.iter().filter(|key| !open(key.split(':').next().unwrap_or_default())).cloned().collect();
    let infos = cx.global_mut::<Infos>();
    for key in gone {
        infos.remove(&key);
        infos.refetched.remove(&key);
    }
}

// A page URL that answers 403/404 was revoked (its session reopened): forget the replay once so it is loaded again.
fn refetch_on_gone(key: &str, url: &str, error: &str, cx: &mut App) -> bool {
    let gone = error.ends_with("(HTTP 404)") || error.ends_with("(HTTP 403)");
    let infos = cx.default_global::<Infos>();
    if !gone || !infos.refetched.insert(key.to_owned()) {
        return false;
    }
    infos.remove(key);
    cx.default_global::<Docs>().0.retain(|(u, _)| u != url);
    true
}

// Fetched page HTML by URL (web replayDoc.ts docs), oldest dropped first.
const DOCS_MAX: usize = 40;

#[derive(Default)]
struct Docs(Vec<(String, Option<Result<Arc<str>, String>>)>);

impl Global for Docs {}

// The page's HTML once fetched; asks for it the first time. None while it loads.
fn page_doc(url: &str, cx: &mut App) -> Option<Result<Arc<str>, String>> {
    if let Some((_, doc)) = cx.default_global::<Docs>().0.iter().find(|(u, _)| u == url) {
        return doc.clone();
    }
    let docs = &mut cx.global_mut::<Docs>().0;
    docs.push((url.to_owned(), None));
    if docs.len() > DOCS_MAX {
        docs.remove(0);
    }
    let owned = url.to_owned();
    let fetching = cx.background_spawn(async move { fetch(&owned).map(Arc::from) });
    let url = url.to_owned();
    cx.spawn(async move |cx| {
        let doc = fetching.await;
        let _ = cx.update(|cx| {
            let docs = &mut cx.default_global::<Docs>().0;
            if let Some(entry) = docs.iter_mut().find(|(u, _)| *u == url) {
                entry.1 = Some(doc);
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

// GET on the app's own server (or a fixture's file), as the web's fetch(url).
fn fetch(url: &str) -> Result<String, String> {
    use std::io::{Read as _, Write as _};
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read_to_string(path).map(|html| inline_styles(&html)).map_err(|e| e.to_string());
    }
    let rest = url.strip_prefix("http://").ok_or("The page did not load")?;
    let (host, path) = rest.split_once('/').map_or((rest, "/".to_owned()), |(h, p)| (h, format!("/{p}")));
    if !(host.starts_with("127.0.0.1:") || host.starts_with("localhost:")) {
        return Err("The page did not load".into());
    }
    let mut stream = std::net::TcpStream::connect(host).map_err(|e| e.to_string())?;
    let timeout = Some(std::time::Duration::from_secs(10));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    // The server's own cap (server/files.ts FILE_MAX) plus room for the headers; one byte more means too large.
    let cap = (32u64 << 20) + 64 * 1024;
    stream.take(cap + 1).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    if raw.len() as u64 > cap {
        return Err("The page is too large".into());
    }
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("The page did not load")?;
    let head = String::from_utf8_lossy(&raw[..at]);
    let status = head.split_whitespace().nth(1).unwrap_or("0");
    if status != "200" {
        return Err(format!("The page did not load (HTTP {status})"));
    }
    let body = &raw[at + 4..];
    let length = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok()).flatten()
    });
    if length.is_some_and(|length| length != body.len()) {
        return Err("The page did not load completely".into());
    }
    Ok(String::from_utf8_lossy(body).into_owned())
}

// A fixture page links its stylesheet by file://, which the server would rewrite and live pages may not load.
fn inline_styles(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<link rel=\"stylesheet\" href=\"file://") {
        let start = at + "<link rel=\"stylesheet\" href=\"file://".len();
        let Some(end) = rest[start..].find("\">") else { break };
        out.push_str(&rest[..at]);
        let css = std::fs::read_to_string(&rest[start..start + end]).unwrap_or_default();
        out.push_str(&format!("<style>{css}</style>"));
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out
}

// The page's URL on the app's server; a fixture's file:// URL as is.
fn absolute(url: &str, origin: Option<&str>) -> Option<String> {
    if url.starts_with("file://") || url.starts_with("http://") {
        return Some(url.to_owned());
    }
    let path = url.strip_prefix('/').filter(|path| !path.starts_with(['/', '\\']))?;
    Some(format!("{}/{path}", origin?.trim_end_matches('/')))
}

fn composed(raw: &str, url: &str, theme: Option<crate::theme::Appearance>) -> Arc<str> {
    live_frame::compose_replay(raw, url, theme.map(live_frame::theme_name)).into()
}

// Opens `url` in the Browser panel; the system browser takes it when the panel cannot.
fn open_in_panel(desktop: &WeakEntity<Desktop>, url: String, window: &mut Window, cx: &mut App) {
    let shown = desktop
        .update(cx, |app, cx| app.open_in_browser_panel(url.clone(), window, cx))
        .unwrap_or(false);
    if !shown {
        cx.open_url(&url);
    }
}

// Web replayDoc.ts pageTabUrl: a themed replay's page opens dark while the app is dark.
fn open_tab(desktop: &WeakEntity<Desktop>, page: &ReplayPage, themed: bool, dark: bool, window: &mut Window, cx: &mut App) {
    let origin = live_frame::origin(desktop, cx);
    let Some(url) = absolute(&page.url, origin.as_deref()) else { return };
    let suffix = if themed && dark { if url.contains('?') { "&theme=dark" } else { "?theme=dark" } } else { "" };
    open_in_panel(desktop, format!("{url}{suffix}"), window, cx);
}

// Web replayDoc.ts replayText.
fn replay_text(info: &Info, pngs: &[(String, String)]) -> String {
    let lines = info
        .pages
        .iter()
        .map(|p| match pngs.iter().find(|(id, _)| *id == p.id) {
            Some((_, png)) => format!("- {} · {}: {png}", p.id, p.title),
            None => format!("- {} · {}", p.id, p.title),
        })
        .collect::<Vec<_>>();
    let n = info.pages.len();
    format!("Replay \"{}\" ({n} page{}):\n{}", info.title, if n == 1 { "" } else { "s" }, lines.join("\n"))
}

fn dark(p: Palette) -> bool {
    p.appearance != crate::theme::Appearance::Light
}

fn shadow(p: Palette) -> Vec<BoxShadow> {
    // Web .fv-chip: 0 8px 24px -12px rgb(var(--sh) / calc(.3 * var(--sha))).
    let color: Hsla = match p.appearance {
        crate::theme::Appearance::Light => gpui::rgba(0x3c321e4d).into(),
        crate::theme::Appearance::Dark => gpui::rgba(0x0000007a).into(),
        crate::theme::Appearance::Carbon => gpui::rgba(0x00000099).into(),
    };
    vec![BoxShadow { color, offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(-12.), inset: false }]
}

pub(super) fn render_replay_card(
    id: &str,
    name: &str,
    page: f64,
    partial: bool,
    result: Option<&ServerEvent>,
    ctx: &BlockContext<'_>,
) -> AnyElement {
    let (pngs, error) = match result {
        Some(ServerEvent::ToolResult { page_pngs, error, .. }) => (
            page_pngs.iter().flatten().map(|p| (p.id.clone(), p.png.clone())).collect(),
            error.clone(),
        ),
        _ => (Vec::new(), None),
    };
    ReplayCard {
        target: Target::new(id, ctx),
        name: name.to_owned(),
        page,
        partial,
        pngs,
        error,
        p: ctx.palette,
        scale: ctx.text_scale,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct ReplayCard {
    target: Target,
    name: String,
    page: f64,
    partial: bool,
    pngs: Vec<(String, String)>,
    error: Option<String>,
    p: Palette,
    scale: TextScale,
}

// The card's replay-load, once per key (web ReplayCard's effect).
// Marks its Loading entry stale when local_request drops the callback unanswered.
struct Pending(Rc<Cell<bool>>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

fn load(key: String, target: Target, p: Palette, pending: Pending, window: &mut Window, cx: &mut App) {
    let context = BlockContext {
        session_id: &target.session,
        palette: p,
        text_scale: TextScale::default(),
        desktop: target.desktop.clone(),
        find: None,
    };
    let request = ClientMessage::ReplayLoad { session_id: target.session.clone(), id: target.id.clone() };
    super::super::local_request::local_request(window, cx, &context, request, move |response, window, cx| {
        let _pending = pending;
        let load = match response {
            Ok(ServerMessage::Replay { error: Some(error), .. }) | Err(error) => Load::Failed(error),
            Ok(ServerMessage::Replay { title, pages, quiz, theme, .. }) => Load::Ready(Rc::new(Info {
                title,
                pages,
                themed: theme == Some(ServerMessageReplayTheme::Auto),
                quiz,
            })),
            _ => Load::Failed("The replay is unavailable.".into()),
        };
        cx.default_global::<Infos>().insert(key, load);
        window.refresh();
    });
}

impl RenderOnce for ReplayCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let key = format!("{}:{}", self.target.session, self.target.id);
        let Some(desktop) = self.target.desktop.upgrade() else {
            return div().into_any_element();
        };
        let app = desktop.read(cx);
        // A relayed replay lives on its own session's grants, which go when that session closes.
        let closed = app.relayed_card_target(&self.target.id).is_some_and(|(_, _, open)| !open);
        let online = app.store.connected() && app.stress.is_none();
        let origin = app.web_url();
        let state = cx.default_global::<Infos>().get(&key).and_then(|load| Some(match load {
            Load::Loading(alive) if !alive.get() => return None,
            Load::Loading(_) => None,
            Load::Ready(info) => Some(Ok(info.clone())),
            Load::Failed(error) => Some(Err(error.clone())),
        }));
        if state.is_none() && !self.partial && online && !closed {
            let alive = Rc::new(Cell::new(true));
            cx.default_global::<Infos>().insert(key.clone(), Load::Loading(alive.clone()));
            // Outside the render pass, as the old metadata loader did: the request may answer at once.
            let (target, p, load_key) = (self.target.clone(), self.p, key.clone());
            window.defer(cx, move |window, cx| load(load_key, target, p, Pending(alive), window, cx));
        }
        let info = state.clone().flatten().and_then(Result::ok);
        let pages = info.as_ref().map_or(&[][..], |info| info.pages.as_slice());
        let start = ((self.page as usize).max(1) - 1).min(pages.len().saturating_sub(1));
        let title = info.as_ref().map_or_else(|| title(&self.name, "Replay"), |info| title(&info.title, "Replay"));
        let open: Rc<dyn Fn(usize, &mut Window, &mut App)> = {
            let (desktop, key, session, info, pngs) =
                (self.target.desktop.clone(), key.clone(), self.target.session.clone(), info.clone(), self.pngs.clone());
            Rc::new(move |page: usize, window: &mut Window, cx: &mut App| {
                if let Some(info) = info.clone().filter(|info| !info.pages.is_empty()) {
                    open_viewer(desktop.clone(), key.clone(), session.clone(), info, pngs.clone(), page, window, cx);
                }
            })
        };
        let scale = self.scale;
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(p.line)
            .bg(color(p, "--surface2", p.soft))
            .text_size(scale.size(crate::theme::TypeRole::Meta))
            .text_color(p.muted)
            .child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .rounded(px(5.))
                    .bg(p.soft)
                    .text_size(scale.size(crate::theme::TypeRole::Caption))
                    .font_family(CODE_FONT)
                    .child("replay"),
            )
            .child(div().min_w_0().text_color(p.ink).child(title.clone()))
            .when(!pages.is_empty(), |el| {
                let n = pages.len();
                el.child(
                    div()
                        .flex_none()
                        .text_size(scale.size(crate::theme::TypeRole::Caption))
                        .text_color(p.faint)
                        .child(format!("{n} page{}", if n > 1 { "s" } else { "" })),
                )
            })
            .child(div().flex_1());
        // Web .fh-acts: send the page list, open in browser, full screen; 22 px icons that show on hover.
        let mut actions = Vec::new();
        if let Some(info) = info.clone().filter(|info| !info.pages.is_empty()) {
            let text = replay_text(&info, &self.pngs);
            let target = self.target.clone();
            actions.push(
                header_button("replay-send-list", SEND_ICON, 16, "Attach the replay's page list to your message", p)
                    .on_click(move |_, window, cx| {
                        let _ = target.desktop.update(cx, |app, cx| {
                            if app.is_selected(&target.session) && app.can_write() {
                                app.attach_text(text.clone(), window, cx);
                            }
                        });
                    })
                    .into_any_element(),
            );
            let (tab_desktop, first, themed) = (self.target.desktop.clone(), info.pages.get(start).cloned().unwrap_or_else(|| info.pages[0].clone()), info.themed);
            actions.push(
                header_button("replay-open-tab", OPEN_TAB_ICON, 16, "Open in browser", p)
                    .on_click(move |_, window, cx| open_tab(&tab_desktop, &first, themed, dark(p), window, cx))
                    .into_any_element(),
            );
            let full = open.clone();
            actions.push(
                header_button("replay-full", FULL_ICON, 12, "Open the replay full screen", p)
                    .on_click(move |_, window, cx| full(start, window, cx))
                    .into_any_element(),
            );
        }
        let failed = state.clone().flatten().and_then(Result::err).or(self.error.clone());
        let body = if let Some(error) = failed {
            message(p, &error, true).into_any_element()
        } else if closed {
            message(p, "Not available: its session is closed.", false).into_any_element()
        } else if let Some(info) = info.clone() {
            self.body(&info, start, origin, open, cx).into_any_element()
        } else {
            message(p, "Loading the replay…", false).into_any_element()
        };
        let frame = div()
            .id("replay-frame")
            .relative()
            .role(Role::Group)
            .aria_label(format!("replay · {title}"))
            .max_w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .text_size(scale.size(crate::theme::TypeRole::Ui))
            .line_height(px(21. * scale.multiplier()));
        // Web .frame is max-content wide; a flex row sizes it to its content.
        div()
            .w_full()
            .flex()
            .child(HoverFrame {
                key: "replay-frame-hover".into(),
                frame,
                replay: false,
                trailing_action: None,
                header: Some(header),
                actions: div().id("replay-actions").flex().flex_none().items_center().gap(px(4.)).children(actions),
                body,
            })
            .into_any_element()
    }
}

fn header_button(id: &'static str, path: &str, view_box: u8, label: &'static str, p: Palette) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_color(p.faint)
        .cursor_pointer()
        .hover(|s| s.bg(p.soft).text_color(p.ink))
        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label).build(window, cx))
        .child(icon(view_box, path, if view_box == 12 { 1.4 } else { 1.5 }).size(px(13.)))
}

impl ReplayCard {
    // Web .rpcard: the first page's live preview, the page list and "Open replay".
    fn body(&self, info: &Rc<Info>, start: usize, origin: Option<String>, open: Rc<dyn Fn(usize, &mut Window, &mut App)>, cx: &mut App) -> Div {
        let p = self.p;
        let scale = self.scale;
        let p0 = info.pages.get(start);
        let thumb = p0.map(|p0| {
            let (w, h) = (p0.width.max(1.) as f32, p0.height.max(1.) as f32);
            let k = (264. / w).min(240. / h);
            let url = absolute(&p0.url, origin.as_deref());
            let theme = info.themed.then_some(p.appearance);
            let doc = url.as_deref().and_then(|url| page_doc(url, cx));
            if let (Some(Err(error)), Some(url)) = (&doc, url.as_deref()) {
                let key = format!("{}:{}", self.target.session, self.target.id);
                if refetch_on_gone(&key, url, error, cx) {
                    cx.refresh_windows();
                }
            }
            let preview = doc.and_then(Result::ok).map(|raw| {
                let spec = PageSpec {
                    key: format!("replay-thumb:{}:{}", self.target.session, self.target.id).into(),
                    html: composed(&raw, url.as_deref().unwrap_or_default(), theme),
                    title: p0.title.clone(),
                    width: w,
                    height: h,
                    interactive: false,
                    theme,
                    still: None,
                    bridge: false,
                    origin: None,
                    composed: true,
                };
                let page = live_frame::page_for(spec, cx);
                page.update(cx, |page, cx| page.snapshot(cx));
                live_frame::surface(page, SurfaceMode::Card, Fit::Scale)
                    .inert(true)
                    .staged(Staged { width: w * k, height: h * k, radius: 0. })
            });
            let go = open.clone();
            // Web: a dark app keeps the model's page on white paper unless the replay follows the theme.
            div()
                .id("replay-thumb")
                .role(Role::Button)
                .aria_label("Open replay")
                .flex_none()
                .relative()
                .w(px(264.))
                .h(px(240.))
                .rounded(px(8.))
                .overflow_hidden()
                .shadow(vec![BoxShadow { color: p.line, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false }])
                .when(dark(p), |el| el.bg(if info.themed { p.surface } else { gpui::white() }))
                .cursor_pointer()
                .on_click(move |_, window, cx| go(start, window, cx))
                .children(preview)
        });
        let rows = info.pages.iter().enumerate().map(|(i, page)| {
            let go = open.clone();
            let png = self.pngs.iter().find(|(id, _)| *id == page.id).and_then(|(_, png)| crate::conversation::local_image_path(png));
            let target = self.target.clone();
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .id(("replay-row", i))
                        .role(Role::Button)
                        .aria_label(format!("{} {}", page.id, page.title))
                        .flex()
                        .gap(px(10.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.soft).text_color(p.ink))
                        .on_click(move |_, window, cx| go(i, window, cx))
                        .child(div().flex_none().w(px(22.)).text_color(p.faint).child(page.id.clone()))
                        .child(page.title.clone()),
                )
                .children(png.map(|png| {
                    div()
                        .id(("replay-row-image", i))
                        .role(Role::Button)
                        .px(px(7.))
                        .py(px(1.))
                        .rounded(px(6.))
                        .text_size(scale.size(crate::theme::TypeRole::Meta))
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.soft).text_color(p.ink))
                        .child("Send image")
                        .on_click(move |_, window, cx| {
                            let _ = target.desktop.update(cx, |app, cx| {
                                if app.is_selected(&target.session) {
                                    app.attach_conversation_image(png.clone(), window, cx);
                                }
                            });
                        })
                }))
        });
        let go = open.clone();
        div()
            .flex()
            .gap(px(16.))
            .p(px(12.))
            .items_stretch()
            .children(thumb)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(220.))
                    .text_size(scale.size(crate::theme::TypeRole::Ui))
                    .child(div().flex().flex_col().gap(px(2.)).children(rows))
                    .child(
                        div()
                            .id("replay-open")
                            .role(Role::Button)
                            .aria_label("Open replay")
                            .mt_auto()
                            .self_start()
                            .flex()
                            .items_center()
                            .px(px(12.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .bg(p.fill)
                            .text_color(p.on_fill)
                            .cursor_pointer()
                            .hover(|s| s.bg(color(p, "--fill-hover", p.fill)))
                            .on_click(move |_, window, cx| go(start, window, cx))
                            .child("Open replay")
                            .child(
                                div()
                                    .ml(px(6.))
                                    .px(px(5.))
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_b_2()
                                    .border_color(p.on_fill.opacity(0.3))
                                    .text_size(scale.size(crate::theme::TypeRole::Caption))
                                    .font_family(CODE_FONT)
                                    .child("↵"),
                            ),
                    ),
            )
    }
}

// How many viewers exist; while one does, the app's shortcuts treat it as an open dialog.
#[derive(Default)]
struct Viewers(usize);

impl Global for Viewers {}

pub(crate) fn replay_open(cx: &App) -> bool {
    cx.try_global::<Viewers>().is_some_and(|viewers| viewers.0 > 0)
}

pub(crate) fn open_viewer(
    desktop: WeakEntity<Desktop>,
    key: String,
    session: String,
    info: Rc<Info>,
    pngs: Vec<(String, String)>,
    page: usize,
    window: &mut Window,
    cx: &mut App,
) {
    if info.pages.is_empty() {
        return;
    }
    let back = window.focused(cx);
    let weak = desktop.clone();
    let view = cx.new(|cx| ReplayViewer {
        desktop,
        session,
        key,
        i: page.min(info.pages.len().saturating_sub(1)),
        info,
        pngs,
        heights: HashMap::new(),
        pages: HashMap::new(),
        shown: None,
        opened: Instant::now(),
        revealed: None,
        focus: cx.focus_handle(),
        back,
        scroll: ScrollHandle::new(),
        frame: Rc::new(Cell::new(None)),
        panel: Rc::new(Cell::new(None)),
        picked: None,
        added: None,
        drafts: HashMap::new(),
        last_quiz: String::new(),
        in_page: false,
        left_page: None,
        loaded: std::collections::HashSet::new(),
    });
    cx.default_global::<Viewers>().0 += 1;
    cx.observe_release(&view, |_, cx| {
        let viewers = &mut cx.default_global::<Viewers>().0;
        *viewers = viewers.saturating_sub(1);
    })
    .detach();
    let focus = view.read(cx).focus.clone();
    focus.focus(window, cx);
    // Deferred: a caller may be inside a Desktop update.
    window.defer(cx, move |_, cx| {
        let _ = weak.update(cx, |app, cx| {
            app.replay = Some(AnyView::from(view));
            cx.notify();
        });
    });
}

pub(crate) struct ReplayViewer {
    desktop: WeakEntity<Desktop>,
    session: String,
    key: String,
    info: Rc<Info>,
    pngs: Vec<(String, String)>,
    i: usize,
    // Heights the pages reported (web: {replay:1,h}), by index; the manifest's until then.
    heights: HashMap<usize, f32>,
    // The current page and its neighbours, live, so paging swaps to a page that already painted.
    pages: HashMap<usize, (Entity<LivePage>, Subscription)>,
    // The last page that painted; it stays on screen until the current one has a frame.
    shown: Option<usize>,
    // The viewer appears with its first page's frame (or after a short wait), fading in like the web's frame.
    opened: Instant,
    revealed: Option<Instant>,
    focus: FocusHandle,
    // What had focus when the viewer opened; it gets it back on close.
    back: Option<FocusHandle>,
    scroll: ScrollHandle,
    // The page frame and the dialog panel in window coordinates, for the "Send to chat" pill.
    frame: Rc<Cell<Option<Bounds<Pixels>>>>,
    panel: Rc<Cell<Option<Bounds<Pixels>>>>,
    picked: Option<(String, f32, f32)>,
    added: Option<Task<()>>,
    // Quiz drafts by "replay:page", so paging away keeps the answers; dropped with the viewer.
    drafts: HashMap<String, Map<String, Value>>,
    last_quiz: String,
    // The page held focus at the last render (web: activeElement is the frame), and when it last lost it.
    in_page: bool,
    left_page: Option<Instant>,
    // Pages whose first height arrived since they (re)loaded.
    loaded: std::collections::HashSet<usize>,
}

impl ReplayViewer {
    // Focus inside the viewer but not on the viewer itself can only be the page surface.
    fn track_focus(&mut self, window: &Window, cx: &App) {
        let now = self.focus.contains_focused(window, cx) && !self.focus.is_focused(window);
        if self.in_page && !now {
            self.left_page = Some(Instant::now());
        }
        self.in_page = now;
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(back) = self.back.take() {
            back.focus(window, cx);
        }
        let _ = self.desktop.update(cx, |app, cx| {
            app.replay = None;
            cx.notify();
        });
    }

    // A fresh page starts at the top, with focus on the viewer so the keys keep working.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A fresh page earns trust only by being focused itself (web: frameLeft = 0 and focus on the stage).
        self.in_page = false;
        self.left_page = None;
        self.picked = None;
        self.added = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.focus.focus(window, cx);
    }

    // Paging stops at the ends; wrapping from the last page back to P1 reads as a glitch.
    fn go(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        if k >= self.info.pages.len() || k == self.i {
            return;
        }
        self.reset(window, cx);
        self.i = k;
        cx.notify();
    }

    fn replay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset(window, cx);
        self.loaded.remove(&self.i);
        if let Some((page, _)) = self.pages.get(&self.i) {
            page.update(cx, |page, cx| page.reload(cx));
        }
        cx.notify();
    }

    fn on_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            "n" | "ArrowRight" | "right" => self.go(self.i + 1, window, cx),
            "p" | "ArrowLeft" | "left" => {
                if self.i > 0 {
                    self.go(self.i - 1, window, cx)
                }
            }
            "r" => self.replay(window, cx),
            "Escape" | "escape" => self.close(window, cx),
            _ => return false,
        }
        true
    }

    fn post(&self, message: Value, cx: &App) {
        if let Some((page, _)) = self.pages.get(&self.i) {
            page.read(cx).post(message);
        }
    }

    fn draft_key(&self) -> String {
        format!("{}:{}", self.key, self.info.pages.get(self.i).map_or("", |page| page.id.as_str()))
    }

    fn bridge(&mut self, k: usize, message: &Value, window: &mut Window, cx: &mut Context<Self>) {
        if message.get("replay").and_then(Value::as_i64) != Some(1) {
            return;
        }
        if let Some(h) = message.get("h").and_then(Value::as_f64).filter(|h| *h > 0.) {
            self.heights.insert(k, (h as f32).ceil().min(MAX_H));
            // A (re)loaded page gets its quiz draft back (web: loaded()).
            if self.loaded.insert(k) && k == self.i
                && let Some(draft) = self.drafts.get(&self.draft_key())
            {
                self.post(json!({ "replayQuizDraft": draft }), cx);
            }
        } else if k != self.i {
            // A page warming off screen has no input; only its height counts.
        } else if let Some(key) = message.get("key").and_then(Value::as_str) {
            self.on_key(key, window, cx);
        } else if let Some(sel) = message.get("sel").and_then(Value::as_str) {
            if self.added.is_none() {
                let at = |k: &str| message.get(k).and_then(Value::as_f64).unwrap_or(0.) as f32;
                self.picked = (!sel.is_empty()).then(|| (sel.to_owned(), at("x"), at("y")));
            }
        } else if let Some(draft) = message.get("quizDraft").and_then(Value::as_object) {
            let kept = draft
                .iter()
                .filter(|(id, v)| quiz_id(id) && v.is_string())
                .take(QUIZ_MAX)
                .map(|(id, v)| (id.clone(), json!(v.as_str().unwrap_or_default().chars().take(QUIZ_OPEN_MAX).collect::<String>())))
                .collect();
            let key = self.draft_key();
            self.drafts.insert(key, kept);
        } else if let Some(quiz) = message.get("quiz").and_then(Value::as_object) {
            // Only while the page has focus or just lost it (web Replay.tsx:209), so a page cannot fill the composer on its own.
            self.track_focus(window, cx);
            let touched = self.in_page || self.left_page.is_some_and(|at| at.elapsed().as_millis() < QUIZ_FOCUS_MS);
            let answers = quiz_answers(quiz.get("answers"));
            let Some(page) = self.info.pages.get(self.i) else { return };
            let text = quiz_text(&self.info.title, &format!("{} · {}", page.id, page.title), self.info.quiz.as_deref(), &answers);
            let mark = format!("{}\n{text}", self.draft_key());
            let sent = touched
                && !answers.is_empty()
                && (mark == self.last_quiz
                    || self.desktop.update(cx, |app, cx| app.append_composer(&text, window, cx)).unwrap_or(false));
            if sent {
                self.last_quiz = mark;
                self.focus.focus(window, cx);
            }
            let outcome = if sent { "sent" } else if touched && !answers.is_empty() { "failed" } else { "refused" };
            self.post(json!({ "replayQuiz": outcome }), cx);
        }
        cx.notify();
    }

    fn to_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((text, _, _)) = self.picked.clone() else { return };
        let Some(page) = self.info.pages.get(self.i) else { return };
        let mut collapsed = text.clone();
        while collapsed.contains("\n\n\n") {
            collapsed = collapsed.replace("\n\n\n", "\n\n");
        }
        let quote = collapsed
            .split('\n')
            .map(|l| if l.trim().is_empty() { ">".to_owned() } else { format!("> {}", l.trim_end()) })
            .collect::<Vec<_>>()
            .join("\n");
        let body = format!("From the replay \"{}\", {} · {}:\n{quote}\n\n", self.info.title, page.id, page.title);
        if !self.desktop.update(cx, |app, cx| app.append_composer(&body, window, cx)).unwrap_or(false) {
            return;
        }
        self.focus.focus(window, cx);
        self.post(json!({ "replayClear": 1 }), cx);
        self.added = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(ADDED_MS)).await;
            let _ = this.update(cx, |this, cx| {
                this.added = None;
                this.picked = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    // The replay as loaded now: a refetch after revoked URLs brings new ones, which the viewer takes over.
    fn follow_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match cx.default_global::<Infos>().get(&self.key) {
            Some(Load::Ready(info)) if !Rc::ptr_eq(info, &self.info) => {
                self.info = info.clone();
                self.i = self.i.min(self.info.pages.len().saturating_sub(1));
                self.pages.clear();
                self.heights.clear();
                self.loaded.clear();
                self.shown = None;
            }
            Some(Load::Ready(_) | Load::Failed(_)) => {}
            Some(Load::Loading(alive)) if alive.get() => {}
            // Gone (refetch) or a dropped answer: ask again from here, as the card may be off screen.
            _ => {
                let Some(desktop) = self.desktop.upgrade() else { return };
                let app = desktop.read(cx);
                if !app.store.connected() || app.stress.is_some() {
                    return;
                }
                let p = app.palette;
                let id = self.key.split_once(':').map_or("", |(_, id)| id).to_owned();
                let target = Target { id, session: self.session.clone(), desktop: self.desktop.clone() };
                let alive = Rc::new(Cell::new(true));
                cx.default_global::<Infos>().insert(self.key.clone(), Load::Loading(alive.clone()));
                let key = self.key.clone();
                window.defer(cx, move |window, cx| load(key, target, p, Pending(alive), window, cx));
            }
        }
    }

    // Keeps the current page and its neighbours live at the stage's size; the current page's load error, if any.
    fn live(&mut self, origin: Option<&str>, p: Palette, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let theme = self.info.themed.then_some(p.appearance);
        let scale = window.scale_factor();
        let near = self.i.saturating_sub(1)..=(self.i + 1).min(self.info.pages.len().saturating_sub(1));
        self.pages.retain(|k, _| near.contains(k));
        self.loaded.retain(|k| near.contains(k));
        let mut failed = None;
        for k in near {
            let Some(page) = self.info.pages.get(k).cloned() else { continue };
            let Some(url) = absolute(&page.url, origin) else { continue };
            let raw = match page_doc(&url, cx) {
                Some(Ok(raw)) => raw,
                Some(Err(error)) if k == self.i && !refetch_on_gone(&self.key, &url, &error, cx) => {
                    failed = Some(error);
                    continue;
                }
                _ => continue,
            };
            let spec = PageSpec {
                key: format!("replay:{}:{k}", self.key).into(),
                html: composed(&raw, &url, theme),
                title: page.title.clone(),
                width: page.width.max(1.) as f32,
                height: page.height.max(1.) as f32,
                interactive: true,
                theme,
                still: None,
                bridge: true,
                origin: None,
                composed: true,
            };
            // A page already live takes the new spec: a theme toggle reaches it by message, `r` reloads in that theme.
            let live = match self.pages.get(&k) {
                Some((live, _)) => {
                    let live = live.clone();
                    live.update(cx, |live, cx| live.sync(spec, cx));
                    live
                }
                None => {
                    let live = live_frame::page_for(spec, cx);
                    let sub = cx.subscribe_in(&live, window, move |this, _, event: &PageEvent, window, cx| {
                        let PageEvent::Bridge(message) = event;
                        this.bridge(k, message, window, cx);
                    });
                    self.pages.insert(k, (live.clone(), sub));
                    live
                }
            };
            let height = self.height(k);
            live.update(cx, |live, cx| live.warm((width, height), scale, cx));
        }
        failed
    }

    fn height(&self, k: usize) -> f32 {
        self.heights.get(&k).copied().unwrap_or_else(|| self.info.pages.get(k).map_or(1., |page| page.height.max(1.) as f32))
    }
}

fn quiz_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

struct QuizAnswer {
    id: String,
    open: bool,
    answer: String,
    label: String,
}

// Web Replay.tsx quizAnswers: ids, choices and sizes are checked; only the user's own text is kept long.
fn quiz_answers(raw: Option<&Value>) -> Vec<QuizAnswer> {
    let mut seen = std::collections::HashSet::new();
    raw.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(QUIZ_MAX)
        .filter_map(|a| {
            let id = a.get("id")?.as_str()?;
            let answer = a.get("answer")?.as_str()?;
            if !quiz_id(id) || !seen.insert(id.to_owned()) {
                return None;
            }
            let open = a.get("kind").and_then(Value::as_str) == Some("open");
            if !open && !(answer.is_empty() || (answer.len() == 1 && ('a'..='h').contains(&answer.chars().next()?))) {
                return None;
            }
            let label = a
                .get("label")
                .and_then(Value::as_str)
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect())
                .unwrap_or_default();
            Some(QuizAnswer {
                id: id.to_owned(),
                open,
                answer: if open { answer.chars().take(QUIZ_OPEN_MAX).collect::<String>().trim().to_owned() } else { answer.to_owned() },
                label: if open { String::new() } else { label },
            })
        })
        .collect()
}

// Web Replay.tsx quizText: the shape the replay skill grades; the key comes from the server, never the page.
fn quiz_text(title: &str, at: &str, key: Option<&str>, answers: &[QuizAnswer]) -> String {
    let lines = answers
        .iter()
        .map(|a| {
            if a.open {
                if a.answer.is_empty() {
                    format!("- {} (open): no answer", a.id)
                } else {
                    let quoted = a.answer.split('\n').map(|l| format!("  > {l}")).collect::<Vec<_>>().join("\n");
                    format!("- {} (open):\n{quoted}", a.id)
                }
            } else if a.answer.is_empty() {
                format!("- {}: no answer", a.id)
            } else if a.label.is_empty() {
                format!("- {}: {}", a.id, a.answer)
            } else {
                format!("- {}: {} · page text \"{}\"", a.id, a.answer, a.label.replace('"', "'"))
            }
        })
        .collect::<Vec<_>>();
    let grade = key.map_or_else(|| "There is no quiz.json beside this replay".to_owned(), |key| format!("Grade them with the key in {key}"));
    format!("Quiz answers from the replay \"{title}\" ({at}). {grade}:\n{}\n\n", lines.join("\n"))
}

// Web .fv-ic: a 32 px icon button in the floating bars.
fn bar_button(id: &'static str, path: &str, label: &'static str, p: Palette) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_color(p.muted)
        .cursor_pointer()
        .hover(|s| s.bg(p.soft).text_color(p.ink))
        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label).build(window, cx))
        .child(icon(16, path, 1.5).size(px(16.)))
}

fn floating(p: Palette) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .p(px(4.))
        .border_1()
        .border_color(p.line)
        .rounded(px(12.))
        .bg(p.surface)
        .text_color(p.ink)
        .shadow(shadow(p))
}

impl Render for ReplayViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(desktop) = self.desktop.upgrade() else {
            return div().into_any_element();
        };
        let app = desktop.read(cx);
        let (p, scale, origin) = (app.palette, app.text_scale, app.web_url());
        // The conversation under the viewer changed; it closes with it.
        if !app.is_selected(&self.session) {
            let desktop = self.desktop.clone();
            window.defer(cx, move |_, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    app.replay = None;
                    cx.notify();
                });
            });
            return div().into_any_element();
        }
        self.track_focus(window, cx);
        self.follow_info(window, cx);
        let n = self.info.pages.len();
        let i = self.i.min(n.saturating_sub(1));
        let Some(page) = self.info.pages.get(i).cloned() else {
            let desktop = self.desktop.clone();
            window.defer(cx, move |_, cx| {
                let _ = desktop.update(cx, |app, cx| {
                    app.replay = None;
                    cx.notify();
                });
            });
            return div().into_any_element();
        };
        let title = title(&self.info.title, "Replay");
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        // Inside .rp's inset and border; every page takes the whole stage width less the scrollbar gutters.
        let (inner_w, inner_h) = (vw - 2. * INSET - 2., vh - 2. * INSET - 2.);
        let width = (inner_w - 2. * GUTTER).max(320.);
        let failed = self.live(origin.as_deref(), p, width, window, cx);
        let painted = |k: usize, cx: &App| self.pages.get(&k).is_some_and(|(live, _)| live.read(cx).has_frame());
        if painted(i, cx) {
            self.shown = Some(i);
        }
        // The current page once it painted, else the page before it, so the stage is never blank between pages.
        let showing = if painted(i, cx) { Some(i) } else { self.shown.filter(|k| painted(*k, cx)) };
        let stage_bg = if dark(p) { p.bg } else { gpui::white() };
        let frame_bounds = self.frame.clone();
        let errored = failed.is_some();
        let body = match (showing, failed) {
            (_, Some(error)) => message(p, &error, true).m_auto().into_any_element(),
            (Some(k), None) => div()
                .relative()
                .flex_none()
                .child(
                    live_frame::surface(self.pages[&k].0.clone(), SurfaceMode::Full, Fit::Reflow)
                        .inert(k != i)
                        .staged(Staged { width, height: self.height(k), radius: if dark(p) { 6. } else { 0. } }),
                )
                .child(canvas(move |bounds, _, _| frame_bounds.set(Some(bounds)), |_, _, _, _| {}).absolute().size_full())
                .into_any_element(),
            (None, None) => div().into_any_element(),
        };
        // Revealed with the first frame, an error, or after 800 ms at the latest; then a 140 ms fade (web .rpstage iframe).
        if self.revealed.is_none() && (showing.is_some() || errored || self.opened.elapsed().as_millis() > 800) {
            self.revealed = Some(Instant::now());
        }
        let shown = match self.revealed {
            Some(_) if cx.reduce_motion() => 1.,
            Some(at) => (at.elapsed().as_secs_f32() / 0.14).min(1.),
            None => 0.,
        };
        if shown < 1. {
            window.request_animation_frame();
        }
        let stage = div()
            .id("replay-stage")
            .absolute()
            .inset_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(stage_bg)
            .child(
                div()
                    .w_full()
                    .min_h(px(inner_h))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .px(px(GUTTER))
                    .pt(px(STAGE_PAD))
                    .pb(px(STAGE_PAD))
                    .child(body),
            );
        let caption = scale.size(crate::theme::TypeRole::Caption);
        let chip = floating(p)
            .flex_shrink(1.)
            .min_w_0()
            .overflow_hidden()
            .h(px(BAR_H))
            .gap(px(10.))
            .pl(px(9.))
            .pr(px(14.))
            .py_0()
            .text_size(scale.size(crate::theme::TypeRole::Ui))
            .child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .rounded(px(5.))
                    .bg(p.soft)
                    .text_color(p.muted)
                    .text_size(caption)
                    .font_family(CODE_FONT)
                    .child("replay"),
            )
            .child(div().min_w_0().truncate().child(title.clone()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(caption)
                    .text_color(p.muted)
                    .child(format!("{} · {}", page.id, page.title)),
            );
        let png = self.pngs.iter().find(|(id, _)| *id == page.id).and_then(|(_, png)| crate::conversation::local_image_path(png));
        let (themed, session) = (self.info.themed, self.session.clone());
        let bar = floating(p)
            .flex_none()
            .ml_auto()
            .child(
                bar_button("replay-again", REPLAY_ICON, "Replay the page animation (r)", p)
                    .on_click(cx.listener(|this, _, window, cx| this.replay(window, cx))),
            )
            .children(png.map(|png| {
                let desktop = self.desktop.clone();
                bar_button("replay-send-image", SEND_ICON, "Attach this page's picture to your message", p).on_click(move |_, window, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        if app.is_selected(&session) {
                            app.attach_conversation_image(png.clone(), window, cx);
                        }
                    });
                })
            }))
            .child({
                let (desktop, tab) = (self.desktop.clone(), page.clone());
                bar_button("replay-open-tab", OPEN_TAB_ICON, "Open in browser", p)
                    .on_click(move |_, window, cx| open_tab(&desktop, &tab, themed, dark(p), window, cx))
            })
            .child(bar_button("replay-close", CLOSE_ICON, "Close (Esc)", p).on_click(cx.listener(|this, _, window, cx| this.close(window, cx))));
        let top = div()
            .absolute()
            .top(px(BAR_INSET))
            .left(px(BAR_INSET))
            .right(px(BAR_INSET))
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(chip)
            .child(bar);
        let segments = (n > 1 && n <= SEG_MAX).then(|| {
            div().flex().gap(px(3.)).min_w_0().children(self.info.pages.iter().enumerate().map(|(k, seg)| {
                let fill = if k == i { p.ink } else if k < i { p.line2 } else { color(p, "--track", p.line) };
                div()
                    .id(("replay-seg", k))
                    .role(Role::Button)
                    .aria_label(format!("{} · {}", seg.id, seg.title))
                    .w(px(26.))
                    .min_w(px(8.))
                    .flex_shrink(1.)
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .child(div().flex_1().h(px(4.)).rounded_full().bg(fill))
                    .on_click(cx.listener(move |this, _, window, cx| this.go(k, window, cx)))
            }))
        });
        let last = i + 1 >= n;
        let foot = floating(p)
            .text_size(scale.size(crate::theme::TypeRole::Ui))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .min_w(px(40.))
                    .pl(px(8.))
                    .text_size(scale.size(crate::theme::TypeRole::Meta))
                    .text_color(p.faint)
                    .child(div().text_color(p.ink).font_weight(gpui::FontWeight::SEMIBOLD).child((if n > 0 { i + 1 } else { 0 }).to_string()))
                    .child(format!(" / {n}")),
            )
            .children(segments)
            .child(
                bar_button("replay-prev", PREV_ICON, "Previous page (p)", p)
                    .ml(px(6.))
                    .when(i == 0, |el| el.opacity(0.35).cursor_default())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if i > 0 {
                            this.go(i - 1, window, cx)
                        }
                    })),
            )
            .child(
                div()
                    .id("replay-next")
                    .role(Role::Button)
                    .aria_label(if last { "Done" } else { "Next page" })
                    .flex_none()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(14.))
                    .pr(px(12.))
                    .rounded(px(8.))
                    .bg(p.fill)
                    .text_color(p.on_fill)
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p, "--fill-hover", p.fill)))
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if last { "Close (Esc)" } else { "Next page (n)" }).build(window, cx))
                    .child(if last { "Done" } else { "Next" })
                    .when(!last, |el| el.child(icon(16, NEXT_ICON, 1.6).size(px(15.))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if last {
                            this.close(window, cx)
                        } else {
                            this.go(i + 1, window, cx)
                        }
                    })),
            );
        let foot = div()
            .absolute()
            .bottom(px(BAR_INSET))
            .left(px(BAR_INSET))
            .right(px(BAR_INSET))
            .flex()
            .justify_center()
            .child(foot);
        // Web .rp-send: under the end of the selection, kept inside the dialog.
        let pill = self.picked.as_ref().zip(self.frame.get()).zip(self.panel.get()).map(|((picked, frame), panel)| {
            let (_, x, y) = picked;
            let (fx, fy) = (f32::from(frame.origin.x - panel.origin.x), f32::from(frame.origin.y - panel.origin.y));
            let (pw, ph) = (f32::from(panel.size.width), f32::from(panel.size.height));
            let left = (fx + x - 60.).min(pw - 150.).max(12.);
            let top = (fy + y + 8.).min(ph - 100.);
            div()
                .id("replay-send")
                .role(Role::Button)
                .absolute()
                .left(px(left))
                .top(px(top))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .h(px(30.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.line)
                .bg(p.surface)
                .text_color(p.ink)
                .text_size(scale.size(crate::theme::TypeRole::Meta))
                .shadow(shadow(p))
                .cursor_pointer()
                .child(icon(16, SEND_ICON, 1.5).size(px(14.)))
                .child(if self.added.is_some() { "Added" } else { "Send to chat" })
                .on_click(cx.listener(|this, _, window, cx| this.to_chat(window, cx)))
        });
        let panel_bounds = self.panel.clone();
        let scrim: Hsla = match p.appearance {
            crate::theme::Appearance::Light => gpui::rgba(0x2b2a272e).into(),
            crate::theme::Appearance::Dark => gpui::rgba(0x00000059).into(),
            crate::theme::Appearance::Carbon => gpui::rgba(0x0000008c).into(),
        };
        div()
            .id("replay-viewer")
            .absolute()
            .inset_0()
            .occlude()
            .opacity(shown)
            .bg(scrim)
            // Web closedby="any": a click on the backdrop closes.
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(
                div()
                    .id("replay-dialog")
                    .role(Role::Dialog)
                    .aria_label(format!("Replay: {title}"))
                    .absolute()
                    .inset(px(INSET))
                    .border_1()
                    .border_color(p.line)
                    .rounded(px(10.))
                    .bg(p.bg)
                    .text_color(p.ink)
                    .overflow_hidden()
                    .occlude()
                    .key_context("ReplayViewer")
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &CloseReplay, window, cx| this.close(window, cx)))
                    // A click outside the page takes focus from it, as the web stage and toolbar buttons do.
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.focus.focus(window, cx)))

                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        let mods = event.keystroke.modifiers;
                        if mods.control || mods.alt || mods.platform || mods.shift {
                            return;
                        }
                        // A modal: plain keys never reach the composer or the conversation underneath.
                        this.on_key(&event.keystroke.key, window, cx);
                        cx.stop_propagation();
                    }))
                    .child(canvas(move |bounds, _, _| panel_bounds.set(Some(bounds)), |_, _, _, _| {}).absolute().size_full())
                    .child(stage)
                    .vertical_scrollbar(&self.scroll)
                    .child(top)
                    .child(foot)
                    .children(pill),
            )
            .into_any_element()
    }
}
