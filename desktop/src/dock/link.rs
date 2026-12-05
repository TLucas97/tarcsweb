use std::{cell::Cell, collections::HashSet, rc::Rc, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _, FontWeight, Hsla, InteractiveElement, IntoElement, LineFragment, ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    TextRun, Window, div, point, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, FocusableExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};

use super::{ChromeMenu, path_icon};
use crate::{
    conversation::local_time,
    protocol::{
        ClientMessage, LinkFeedItem, LinkFeedItemAuthor, LinkFeedItemFrom, LinkFeedItemKind, LinkPeer, LinkPeerState,
        LinkState, LinkStateCase1Request, LinkStateErrorStatus, ServerMessage,
    },
    shell::Desktop,
    theme::{CODE_FONT, Palette, UI_FONT},
};

pub(super) const LINK_GLYPH: &str = "M4.9 7.1 7.1 4.9M4.4 5.4 3.1 6.7a1.9 1.9 0 0 0 2.7 2.7l1.3-1.3M7.6 6.6l1.3-1.3a1.9 1.9 0 0 0-2.7-2.7L4.9 3.9";
// Web `.pop.lk-pop` is 340px with its 1px ring outside; the native border sits inside the box.
pub(super) const POPOVER_WIDTH: f32 = 342.;
const FAIL: &str = "This code didn't work. Ask for a new one";
const CONTENT_MAX: usize = 12_000;
const SECRET_NAME_MAX: usize = 100;
const FILES_SHOWN: usize = 4;
const HOLD: Duration = Duration::from_millis(1200);
const COPIED: Duration = Duration::from_millis(1400);
const SHAKE_MS: f32 = 280.;
// The web's chrome type roles (--fs-caption, --fs-meta, --fs-ui, --fs-body); --ts only scales the conversation.
const CAPTION: f32 = 12.;
const META: f32 = 13.;
const UI: f32 = 14.;
const BODY: f32 = 15.;

#[derive(Default)]
pub(crate) struct LinkUi {
    // "✓ Linked" stays on the Join button briefly before the linked view takes over.
    hold: Option<Instant>,
    // Editing the code hides the failure, which lives in server state until the next try.
    cleared: bool,
    shake: Option<Instant>,
    copied: Option<(Option<String>, Instant)>,
    sent_to: HashSet<String>,
    code: Option<Entity<InputState>>,
    ask_relay: bool,
    relay_save: Option<String>,
    note: Option<Entity<InputState>>,
    invite_focus: Option<FocusHandle>,
    cancel_focus: Option<FocusHandle>,
    secret_inputs: Vec<Subscription>,
    pending_wake: Option<bool>,
    wash: HashSet<String>,
    lock: bool,
    secret_name: Option<Entity<InputState>>,
    secret_value: Option<Entity<InputState>>,
    shown: HashSet<String>,
    env_item: Option<String>,
    env_path: Option<Entity<InputState>>,
    env_events: Option<Subscription>,
    invite_span: Option<(f64, f64)>,
    capture_loaded: bool,
    // Where the popover hangs, taken from the chip once per opening as the web's place() does.
    pub(super) anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    tick: Option<Task<()>>,
    _inputs: Vec<Subscription>,
}

enum Phase<'a> {
    Inviting { code: &'a str, relay: Option<&'a str>, expires_at: f64, request: Option<&'a LinkStateCase1Request> },
    Joining { code: &'a str, status: &'a LinkStateErrorStatus, sas: Option<&'a [String]>, error: Option<&'a str> },
    Linked { peer: &'a LinkPeer, sas: &'a [String], feed: &'a [LinkFeedItem], wake: bool },
}

fn phase(link: &LinkState) -> Option<Phase<'_>> {
    match link {
        LinkState::Case1 { code, relay, expires_at, request, .. } => {
            Some(Phase::Inviting { code, relay: relay.as_deref(), expires_at: *expires_at, request: request.as_ref() })
        }
        LinkState::Error { code, status, sas, error, .. } => {
            Some(Phase::Joining { code, status, sas: sas.as_deref(), error: error.as_deref() })
        }
        LinkState::Case3 { peer, sas, feed, wake, .. } => Some(Phase::Linked { peer, sas, feed, wake: wake.is_some() }),
        LinkState::Unknown(_) => None,
    }
}

// Incoming notes the user has not opened the link view for.
fn unread(link: Option<&LinkState>) -> usize {
    match link.and_then(phase) {
        Some(Phase::Linked { feed, .. }) => feed
            .iter()
            .filter(|f| is_unread(f))
            .count(),
        _ => 0,
    }
}

fn is_unread(item: &LinkFeedItem) -> bool {
    item.from == LinkFeedItemFrom::Peer && item.author != LinkFeedItemAuthor::App && item.seen.is_none()
}

fn live_secret(item: &LinkFeedItem, now: f64) -> bool {
    item.kind == LinkFeedItemKind::Secret && item.from == LinkFeedItemFrom::Peer
        && !item.text.is_empty() && item.expires_at.is_some_and(|expiry| expiry > now)
}

fn valid_secret(name: &str, value: &str) -> bool {
    name.len() <= SECRET_NAME_MAX
        && name.bytes().next().is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !value.trim().is_empty()
        && value.encode_utf16().count() <= CONTENT_MAX
}

fn masked_secret(value: &str) -> String {
    let mut rest = value;
    for _ in 0..2 {
        let Some((prefix, next)) = rest.split_once('_') else { break };
        if !(2..=6).contains(&prefix.len()) || !prefix.bytes().all(|byte| byte.is_ascii_alphabetic()) || next.is_empty() {
            break;
        }
        rest = next;
    }
    format!("{}••••••••••••", &value[..value.len() - rest.len()])
}

fn mmss(ms: f64) -> String {
    let secs = (ms.max(0.) / 1000.).ceil() as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[derive(Clone, Copy, PartialEq)]
enum Chip {
    Idle,
    Wait,
    Work,
    Req,
    On,
    Off,
}

fn chip_of(link: Option<&LinkState>) -> (Chip, String) {
    match link.and_then(phase) {
        None => (Chip::Idle, "Link".into()),
        Some(Phase::Inviting { request: Some(request), .. }) => (Chip::Req, format!("{} wants to link", request.name)),
        Some(Phase::Inviting { .. }) => (Chip::Wait, "Waiting for link".into()),
        Some(Phase::Joining { status, .. }) => {
            (if *status == LinkStateErrorStatus::Failed { Chip::Idle } else { Chip::Wait }, "Link".into())
        }
        Some(Phase::Linked { peer, .. }) => {
            (match peer.state { LinkPeerState::Offline => Chip::Off, LinkPeerState::Working => Chip::Work, _ => Chip::On }, peer.name.clone())
        }
    }
}

// The server may send the code with or without its dash.
fn clean(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

fn parse_invite(raw: &str) -> Option<(String, Option<&str>)> {
    let mut parts = raw.split_whitespace();
    let code = parts.next()?;
    let relay = parts.next();
    if parts.next().is_some() {
        return None;
    }
    match code.as_bytes() {
        [a, b, c, b'-', d, e, f] if [*a, *b, *c, *d, *e, *f].iter().all(u8::is_ascii_alphanumeric) => {}
        bytes if bytes.len() == 6 && bytes.iter().all(u8::is_ascii_alphanumeric) => {}
        _ => return None,
    }
    Some((clean(code), relay))
}

fn pretty(raw: &str) -> String {
    let code = clean(raw);
    if code.len() > 3 { format!("{}-{}", &code[..3], &code[3..]) } else { code }
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64)
}

fn initial(name: &str) -> String {
    name.trim().chars().next().map_or("?".into(), |c| c.to_uppercase().collect())
}

// Web keyframes [0,-6,5,-3,2,0] over 280ms, each swing easing out on its own.
fn shake_offset(elapsed_ms: f32) -> f32 {
    const X: [f32; 6] = [0., -6., 5., -3., 2., 0.];
    let step = SHAKE_MS / 5.;
    if elapsed_ms >= SHAKE_MS {
        return 0.;
    }
    let index = (elapsed_ms / step) as usize;
    let local = super::popover::bezier((elapsed_ms - index as f32 * step) / step, 0., 0., 0.58, 1.);
    X[index] + (X[index + 1] - X[index]) * local
}

struct Tones {
    green: Hsla,
    green_t: Hsla,
    green_l: Hsla,
    red_t: Hsla,
    track: Hsla,
    go: Hsla,
    on_go: Hsla,
    coral_soft: Hsla,
}

fn tones(p: &Palette) -> Tones {
    let token = |name: &str, fallback: Hsla| p.appearance.color(name).unwrap_or(fallback);
    Tones {
        green: token("--green", p.accent_text),
        green_t: token("--greenT", p.soft),
        green_l: token("--greenL", p.line2),
        red_t: token("--redT", p.soft),
        track: token("--track", p.soft),
        go: token("--accent-solid", p.accent),
        on_go: token("--on-accent", p.bg),
        coral_soft: token("--coral-soft", p.line2),
    }
}

fn text_width(window: &Window, text: &str, family: &'static str, size: Pixels, weight: FontWeight) -> Pixels {
    let mut font = gpui::font(family);
    font.weight = weight;
    let run = TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(text.to_owned().into(), size, &[run], None).width
}

fn tnum() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

impl Desktop {
    pub(crate) fn observe_link(&mut self, message: &ServerMessage, window: &mut Window, cx: &mut Context<Self>) {
        if let ServerMessage::Settings { settings, reply } = message {
            self.sync_link_relay_input(settings, window, cx);
            if let Some(reply) = reply
                && reply.error.is_none()
                && self.dock_motion.link.relay_save.as_ref() == Some(&reply.id)
            {
                self.dock_motion.link.relay_save = None;
                self.dock_motion.link.ask_relay = false;
                if self.dock_motion.menu_open(&ChromeMenu::Link)
                    && let Some(session_id) = self.store.current.clone()
                {
                    self.request(ClientMessage::LinkInvite { session_id });
                }
            }
            return;
        }
        let ServerMessage::Link { session_id, link } = message else { return };
        if !self.is_selected(session_id) {
            return;
        }
        let old = self.store.links.get(session_id).and_then(phase);
        let next = link.as_ref().and_then(phase);
        let open = self.dock_motion.menu_open(&ChromeMenu::Link);
        let ui = &mut self.dock_motion.link;
        let entering_link = matches!(old, Some(Phase::Joining { .. }))
            && matches!(next, Some(Phase::Linked { .. }));
        if entering_link && open {
            let start = Instant::now();
            ui.hold = Some(start);
            cx.spawn_in(window, async move |desktop, cx| {
                cx.background_executor().timer(HOLD).await;
                let _ = desktop.update_in(cx, |app, window, cx| {
                    if app.dock_motion.link.hold == Some(start) {
                        app.dock_motion.link.hold = None;
                        if app.dock_motion.menu_open(&ChromeMenu::Link) {
                            app.focus_link_first(window, cx);
                        }
                        cx.notify();
                    }
                });
            }).detach();
        }
        if let Some(Phase::Inviting { expires_at, .. }) = next
            && ui.invite_span.is_none_or(|(previous, _)| previous != expires_at)
        {
            let total = (((expires_at - now_ms()) / 60_000.).ceil() * 60_000.).max(60_000.);
            ui.invite_span = Some((expires_at, total));
            ui.copied = None;
        }
        if let Some(Phase::Joining { status, .. }) = next
            && !matches!(old, Some(Phase::Joining { status: previous, .. }) if previous == status)
        {
            if *status == LinkStateErrorStatus::Failed {
                ui.cleared = false;
                ui.shake = (!cx.reduce_motion()).then(Instant::now);
            }
            if open {
                let target = if *status == LinkStateErrorStatus::Failed { &ui.invite_focus } else { &ui.cancel_focus };
                if let Some(focus) = target {
                    focus.focus(window, cx);
                }
            }
        }
        if let Some(Phase::Linked { feed, wake, .. }) = next {
            if !matches!(old, Some(Phase::Linked { wake: previous, .. }) if previous == wake) {
                ui.pending_wake = None;
            }
            ui.sent_to.retain(|id| feed.iter().any(|item| item.id == *id));
            ui.shown.retain(|id| feed.iter().any(|item| item.id == *id && live_secret(item, now_ms())));
            if open {
                ui.wash.retain(|id| feed.iter().any(|item| item.id == *id));
                ui.wash.extend(feed.iter().filter(|item| is_unread(item)).map(|item| item.id.clone()));
            }
        }
        if next.is_none() && matches!(old, Some(Phase::Linked { .. })) && open {
            self.close_chrome_menu(window, cx);
        }
        if open && unread(link.as_ref()) > 0 {
            self.request(ClientMessage::LinkSeen { session_id: session_id.clone() });
        }
    }

    pub(super) fn dismiss_link_ui(&mut self) {
        let ui = &mut self.dock_motion.link;
        ui.ask_relay = false;
        ui.relay_save = None;
        ui.tick = None;
        ui.hold = None;
        ui.copied = None;
        ui.wash.clear();
        ui.lock = false;
        ui.secret_name = None;
        ui.secret_value = None;
        ui.shown.clear();
        ui.env_path = None;
        ui.env_events = None;
        ui.env_item = None;
        ui.secret_inputs.clear();
    }

    pub(crate) fn reset_link_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.menu_open(&ChromeMenu::Link) {
            self.close_chrome_menu(window, cx);
        }
        self.dock_motion.link = LinkUi::default();
    }

    pub(super) fn open_link(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_selected(&id) {
            self.select(id.clone(), window, cx);
        }
        if !self.is_selected(&id) { return; }
        self.show_link_popover(window, cx);
    }

    pub(crate) fn show_link_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_link_inputs(window, cx);
        self.ensure_link_relay_input(window, cx);
        if !self.dock_motion.menu_open(&ChromeMenu::Link) {
            self.dock_motion.link.anchor.set(None);
            self.toggle_chrome_menu(ChromeMenu::Link, point(px(0.), px(0.)), window, cx);
            if !self.dock_motion.menu_open(&ChromeMenu::Link) {
                return;
            }
            self.start_link_tick(window, cx);
        }
        if let Some(id) = self.store.current.clone()
            && let Some(Phase::Linked { feed, .. }) = self.store.links.get(&id).and_then(phase)
        {
            let fresh = feed.iter().filter(|item| is_unread(item)).map(|item| item.id.clone());
            let wash = &mut self.dock_motion.link.wash;
            wash.extend(fresh);
            if !wash.is_empty() {
                self.request(ClientMessage::LinkSeen { session_id: id });
            }
        }
        self.focus_link_first(window, cx);
        cx.notify();
    }

    // TARCSWEB_GPUI_CAPTURE_LINK=<file.json> applies a local link state to the current session, as the web captures do.
    pub(crate) fn capture_link_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.link.capture_loaded { return; }
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_LINK") else { return };
        let Some(session_id) = self.store.current.clone() else { return };
        self.dock_motion.link.capture_loaded = true;
        let link = std::fs::read_to_string(path).ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|fixture| {
                let state = fixture.get("link").unwrap_or(&fixture);
                (!state.is_null()).then(|| serde_json::from_value::<LinkState>(state.clone()).ok()).flatten()
            });
        let message = ServerMessage::Link { session_id, link };
        self.observe_link(&message, window, cx);
        self.store.apply_message(message);
        cx.notify();
    }

    pub(crate) fn capture_link_popover(&mut self, _join: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.capture_link_fixture(window, cx);
        self.show_link_popover(window, cx);
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_LINK") else { return };
        let Some(fixture) = std::fs::read_to_string(path).ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else { return };
        let preview = &fixture["preview"];
        if let Some(invite) = preview["invite"].as_str() && let Some(input) = &self.dock_motion.link.code {
            input.update(cx, |input, cx| {
                input.set_value(invite.to_owned(), window, cx);
                input.focus(window, cx);
            });
        }
        if let Some(name) = preview["name"].as_str() {
            self.flip_link_lock(true, window, cx);
            let ui = &self.dock_motion.link;
            if let (Some(n), Some(v)) = (&ui.secret_name, &ui.secret_value) {
                n.update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
                v.update(cx, |input, cx| {
                    input.set_value(preview["value"].as_str().unwrap_or_default().to_owned(), window, cx);
                    input.focus(window, cx);
                });
            }
        }
        if let Some(id) = preview["show"].as_str() { self.dock_motion.link.shown.insert(id.into()); }
        if let Some(id) = preview["env"].as_str() { self.begin_link_env(id.into(), window, cx); }
        if preview["copied"] == true || preview["copied"].is_string() {
            self.dock_motion.link.copied = Some((preview["copied"].as_str().map(str::to_owned), Instant::now()));
        }
        if let Some(ids) = preview["sent"].as_array() {
            self.dock_motion.link.sent_to.extend(ids.iter().filter_map(|id| id.as_str()).map(str::to_owned));
            window.blur(cx);
        }
        if preview["show"].is_string() { window.blur(cx); }
        cx.notify();
    }

    fn toggle_link_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.menu_open(&ChromeMenu::Link) {
            self.close_chrome_menu(window, cx);
        } else {
            self.show_link_popover(window, cx);
        }
    }

    fn focus_link_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &self.dock_motion.link;
        let link = self.store.current.as_ref().and_then(|id| self.store.links.get(id));
        match link.and_then(phase) {
            Some(Phase::Linked { .. }) if ui.hold.is_none() => {
                if let Some(input) = &ui.note {
                    input.update(cx, |input, cx| input.focus(window, cx));
                }
            }
            Some(Phase::Joining { status, .. }) if *status != LinkStateErrorStatus::Failed => {
                if let Some(focus) = &ui.cancel_focus { focus.focus(window, cx); }
            }
            _ => {
                if let Some(focus) = &ui.invite_focus { focus.focus(window, cx); }
            }
        }
    }

    // Ticks once a second only while the popover is open, for "Expires in m:ss".
    fn start_link_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        self.dock_motion.link.tick = Some(cx.spawn_in(window, async move |desktop, cx| loop {
            executor.timer(Duration::from_secs(1)).await;
            let on = desktop
                .update(cx, |app, cx| {
                    let on = app.dock_motion.menu_open(&ChromeMenu::Link);
                    if on {
                        cx.notify();
                    }
                    on
                })
                .unwrap_or(false);
            if !on {
                break;
            }
        }));
    }

    fn ensure_link_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.dock_motion.link;
        if ui.invite_focus.is_none() {
            ui.invite_focus = Some(cx.focus_handle());
            ui.cancel_focus = Some(cx.focus_handle());
        }
        if ui.code.is_none() {
            let code = cx.new(|cx| InputState::new(window, cx));
            let events = cx.subscribe_in(&code, window, |app, _, event: &InputEvent, _, cx| {
                match event {
                    InputEvent::Change => app.dock_motion.link.cleared = true,
                    InputEvent::PressEnter { .. } => app.link_join(cx),
                    _ => {}
                }
                cx.notify();
            });
            ui.code = Some(code);
            ui._inputs.push(events);
        }
        if ui.note.is_none() {
            let note = cx.new(|cx| InputState::new(window, cx).validate(|text, _| text.encode_utf16().count() <= CONTENT_MAX));
            let events = cx.subscribe_in(&note, window, |app, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    app.send_link_note(window, cx);
                }
                cx.notify();
            });
            ui.note = Some(note);
            ui._inputs.push(events);
        }
    }

    fn link_code(&self, cx: &gpui::App) -> String {
        self.dock_motion.link.code.as_ref().map_or_else(String::new, |input| input.read(cx).value().to_string())
    }

    fn link_join(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone() else { return };
        let text = self.link_code(cx);
        let Some((code, relay)) = parse_invite(&text) else { return };
        let locked = matches!(
            self.store.links.get(&session_id).and_then(phase),
            Some(Phase::Joining { status: LinkStateErrorStatus::Connecting | LinkStateErrorStatus::WaitingApproval, .. })
        ) || self.dock_motion.link.hold.is_some();
        if locked {
            return;
        }
        self.dock_motion.link.cleared = false;
        let relay = relay.map(str::to_owned);
        self.request(ClientMessage::LinkJoin { session_id, code, relay });
        cx.notify();
    }

    fn send_link_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone() else { return };
        let Some(input) = self.dock_motion.link.note.clone() else { return };
        let text = input.read(cx).value().trim().to_owned();
        if !text.is_empty() && text.encode_utf16().count() <= CONTENT_MAX {
            self.request(ClientMessage::LinkNote { session_id, text });
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn link_send(&mut self, message: ClientMessage, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.request(message);
        if close {
            self.close_chrome_menu(window, cx);
        }
        cx.notify();
    }

    // Room the chip takes in the title row, estimated like the branch chip for the notice stack.
    pub(crate) fn link_chip_width(&self) -> f32 {
        let link = self.store.current.as_ref().and_then(|id| self.store.links.get(id));
        if link.is_none() && !self.dock_motion.menu_open(&ChromeMenu::Link) {
            return 0.;
        }
        let (_, label) = chip_of(link);
        let badge = if unread(link) > 0 { 22. } else { 0. };
        37. + label.chars().count().min(20) as f32 * 7. + badge
    }

    pub(super) fn render_link_chip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let id = self.store.current.as_ref()?;
        let link = self.store.links.get(id);
        let open = self.dock_motion.menu_open(&ChromeMenu::Link);
        if link.is_none() && !open {
            return None;
        }
        let p = self.palette;
        let t = tones(&p);
        let (kind, label) = chip_of(link);
        let (color, ring, bg) = match kind {
            Chip::Req => (p.amber, p.amber, Some(p.amber_bg)),
            Chip::Off => (p.muted, p.line2, None),
            _ => (p.ink, t.coral_soft, None),
        };
        let bg = bg.or((open).then_some(p.soft));
        let dot = div().flex_none().size(px(7.)).rounded_full();
        let dot = match kind {
            Chip::Idle | Chip::Off => dot.border(px(1.5)).border_color(p.faint),
            Chip::On => dot.bg(t.green),
            _ => dot.bg(p.amber),
        };
        let anchor = self.dock_motion.link.anchor.clone();
        let follow = open;
        let req = kind == Chip::Req;
        let notes = unread(link);
        let a11y = format!(
            "Session link: {label}{}{}",
            match kind { Chip::Off => ", offline", Chip::Work => ", working", _ => "" },
            match notes { 0 => String::new(), 1 => ", 1 new note".into(), n => format!(", {n} new notes") }
        );
        Some(
            div()
                .relative()
                .flex_none()
                .ml(px(3.))
                .child(
                    div()
                        .id("link-chip")
                        .role(Role::Button)
                        .aria_label(a11y)
                        .aria_expanded(open)
                        .focusable()
                        .tab_stop(true)
                        .when_some(self.dock_motion.chrome_trigger(&ChromeMenu::Link), |chip, focus| chip.track_focus(focus))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(22.))
                        // Web padding 9 inside an inset ring; the native border takes 1px of it.
                        .px(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(ring)
                        .when_some(bg, |chip, bg| chip.bg(bg))
                        .when(!req, |chip| chip.hover(|style| style.bg(p.soft)))
                        .active(|style| style.bg(if req { p.amber_bg.blend(p.ink.opacity(0.06)) } else { p.hover }))
                        .focus_visible(|style| style.shadow(vec![super::coral_halo(p)]))
                        .text_size(px(META))
                        .text_color(color)
                        .whitespace_nowrap()
                        .child(dot)
                        .child(div().max_w(px(140.)).truncate().child(label))
                        .when(notes > 0, |chip| chip.child(
                            div().flex_none().min_w(px(16.)).h(px(16.)).px(px(4.)).mr(px(-4.)).rounded_full()
                                .bg(p.amber).text_color(t.on_go).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD)
                                .flex().items_center().justify_center()
                                .child(notes.to_string()),
                        ))
                        .on_click(cx.listener(|app, _: &gpui::ClickEvent, window, cx| app.toggle_link_popover(window, cx))),
                )
                .child(
                    gpui::canvas(
                        move |bounds, window, _| {
                            if follow && anchor.get().is_none() {
                                anchor.set(Some(bounds));
                                window.on_next_frame(|window, _| window.refresh());
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_link_popover(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let Some(id) = self.store.current.clone() else { return div().into_any_element() };
        let link = self.store.links.get(&id);
        let view = match link.and_then(phase) {
            Some(Phase::Linked { peer, sas, feed, wake }) if self.dock_motion.link.hold.is_none() => {
                self.link_linked(&id, peer, sas, feed, wake, window, cx)
            }
            Some(Phase::Inviting { request: Some(request), .. }) => self.link_request(&id, request, window, cx),
            Some(Phase::Inviting { code, relay, expires_at, .. }) => self.link_invite(&id, code, relay, expires_at, window, cx),
            phase => self.link_start(&id, phase, window, cx),
        };
        // The web body line height; GPUI's default is taller.
        div().flex().flex_col().min_h_0().line_height(gpui::relative(1.5)).child(view).into_any_element()
    }

    fn link_button(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Button {
        let p = self.palette;
        Button::new(id)
            .cursor_pointer()
            .ghost()
            .h(px(30.))
            .px(px(11.))
            .rounded(px(8.))
            .bg(p.soft)
            .border_1()
            .border_color(p.line2)
            .text_size(px(UI))
            .text_color(p.ink)
            .child(label.into())
    }

    fn link_emojis(&self, sas: &[String], size: f32, gap: f32) -> gpui::Stateful<gpui::Div> {
        div()
            .id("link-sas")
            .role(Role::Image)
            .aria_label(format!("Link emojis: {}", sas.join(" ")))
            .flex()
            .gap(px(gap))
            .text_size(px(size))
            .line_height(px(size))
            .children(sas.iter().map(|emoji| div().child(emoji.clone())))
    }

    fn link_avatar(&self, name: &str) -> gpui::Div {
        let t = tones(&self.palette);
        div()
            .flex_none()
            .size(px(20.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.track)
            .text_color(self.palette.ink)
            .text_size(px(11.))
            .font_weight(FontWeight::BOLD)
            .child(initial(name))
    }

    fn link_code_text(&self, text: &str, color: Hsla, window: &Window) -> gpui::Div {
        let size = px(26.);
        let cell = text_width(window, "0", CODE_FONT, size, FontWeight::NORMAL) + size * 0.12;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .font_family(CODE_FONT)
            .text_size(size)
            .text_color(color)
            .children(text.chars().map(|c| div().flex_none().w(cell).child(c.to_string())))
    }

    fn link_first_button(&self, button: Button, focus: &FocusHandle, window: &Window) -> Button {
        let p = self.palette;
        button.track_focus(focus).focus_ring(false).when(focus.is_focused(window), |button| {
            Styled::shadow(button, vec![
                gpui::BoxShadow::new(px(0.), px(0.), p.accent_text).spread_radius(px(4.)),
                gpui::BoxShadow::new(px(0.), px(0.), p.surface).spread_radius(px(2.)),
            ])
        })
    }

    fn link_request(&self, id: &str, request: &LinkStateCase1Request, window: &Window, cx: &Context<Self>) -> AnyElement {
        let answer = |accept| {
            let session_id = id.to_owned();
            cx.listener(move |app, _: &gpui::ClickEvent, _, _| {
                app.request(ClientMessage::LinkAnswer { session_id: session_id.clone(), accept });
            })
        };
        div().flex().flex_col().gap(px(12.)).p(px(2.))
            .child(self.link_who(&request.name, None))
            .child(self.link_emojis(&request.sas, 22., 10.))
            .child(div().flex().gap(px(8.))
                .child(self.link_button("link-decline", "Decline")
                    .flex_1().h(px(34.))
                    .when_some(self.dock_motion.link.invite_focus.as_ref(), |button, focus| self.link_first_button(button, focus, window))
                    .on_click(answer(false)))
                .child(self.link_go_button("link-accept", "Accept", false, false, false, cx)
                    .flex_1().h(px(34.)).on_click(answer(true))))
            .into_any_element()
    }

    fn link_relay_prompt(&self, cx: &Context<Self>) -> AnyElement {
        let error = self.dock_motion.link.relay_save.as_ref().filter(|_| self.panel_ui.settings_request.is_none())
            .and(self.panel_ui.settings_result.as_ref());
        div().flex().flex_col().gap(px(8.))
            .children(self.link_relay_field(cx.listener(|app, _, _, cx| {
                if app.panel_ui.settings_request.is_none() {
                    app.save_link_relay(cx);
                    app.dock_motion.link.relay_save = app.panel_ui.settings_request.clone();
                }
            }), cx))
            .children(error.map(|error| div().id("link-relay-error").role(Role::Alert)
                .text_color(self.palette.red).text_size(px(META)).child(error.clone())))
            .into_any_element()
    }

    fn copy_link_text(&mut self, item: Option<String>, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        let start = Instant::now();
        self.dock_motion.link.copied = Some((item, start));
        cx.spawn(async move |desktop, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = desktop.update(cx, |app, cx| {
                if app.dock_motion.link.copied.as_ref().is_some_and(|(_, at)| *at == start) {
                    app.dock_motion.link.copied = None;
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn link_invite(&self, id: &str, code: &str, relay: Option<&str>, expires_at: f64, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let left = expires_at - now_ms();
        let live = left > 0.;
        if !live && self.store.settings.as_ref().and_then(|s| s.link_relay.as_ref()).is_none() {
            return self.link_relay_prompt(cx);
        }
        let code = pretty(code);
        let line = relay.map(|relay| format!("{code} {relay}"));
        let full = line.clone().unwrap_or_else(|| code.clone());
        let copied = matches!(&ui.copied, Some((None, _)));
        let label = if !live { "New code" } else if copied { "Copied" } else { "Copy invite" };
        let session_id = id.to_owned();
        let cancel_id = session_id.clone();
        let span = ui.invite_span.map_or(600_000., |(_, span)| span);
        let fraction = (left / span).clamp(0., 1.) as f32;
        div().flex().flex_col().gap(px(8.))
            .child(div().flex().items_center().gap(px(10.)).px(px(2.)).pt(px(2.))
                .child(self.link_code_text(if live { &code } else { "···-···" }, if live { p.ink } else { p.faint }, window)
                    .id("link-code").aria_label(if live { format!("Code {code}") } else { "No code".into() }))
                .when(live, |row| row.child(
                    div().relative().flex_none().size(px(18.)).rounded_full().border_1().border_color(p.amber.opacity(0.45))
                        .child(gpui::canvas(|bounds, _, _| bounds.center(), move |_, center, window, _| {
                            let mut path = gpui::PathBuilder::fill();
                            path.move_to(center);
                            let steps = (fraction * 48.).ceil() as usize;
                            for step in 0..=steps {
                                let angle = (step as f32 / 48.).min(fraction) * std::f32::consts::TAU;
                                path.line_to(center + point(px(angle.sin() * 7.), px(-angle.cos() * 7.)));
                            }
                            path.close();
                            if let Ok(path) = path.build() { window.paint_path(path, p.amber); }
                        }).absolute().inset_0()),
                )))
            .children(line.filter(|_| live).map(|line| div().mx(px(2.)).mb(px(2.)).truncate()
                .font_family(CODE_FONT).text_size(px(META)).text_color(p.muted).child(line)))
            .child(self.link_go_button("link-copy", label, false, copied, false, cx).w_full().h(px(34.))
                .when_some(ui.invite_focus.as_ref(), |button, focus| self.link_first_button(button, focus, window))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if expires_at > now_ms() {
                        app.copy_link_text(None, full.clone(), cx);
                    } else if !live {
                        app.request(ClientMessage::LinkInvite { session_id: session_id.clone() });
                    }
                })))
            .child(div().flex().items_center().justify_between().mt(px(2.))
                .child(div().pl(px(2.)).text_size(px(META)).text_color(p.muted).font_features(tnum())
                    .child(if live { mmss(left) } else { "Expired".into() }))
                .child(self.link_button("link-cancel", "Cancel").on_click(cx.listener(move |app, _, window, cx| {
                    app.link_send(ClientMessage::LinkClose { session_id: cancel_id.clone() }, true, window, cx);
                }))))
            .into_any_element()
    }

    // Web `.lk-btn.go`, and its busy, linked and disabled looks for the stateful Link button.
    fn link_go_button(&self, id: impl Into<gpui::ElementId>, label: &'static str, busy: bool, ok: bool, disabled: bool, cx: &Context<Self>) -> Button {
        let p = self.palette;
        let t = tones(&p);
        let (bg, fg, ring) = if ok {
            (t.green_t, t.green, Some(t.green_l))
        } else if busy {
            (p.soft, p.muted, Some(p.line2))
        } else {
            (t.go, t.on_go, None)
        };
        let hover = if ok || busy || disabled { bg } else { p.accent };
        Button::new(id)
            .cursor_pointer()
            .custom(ButtonCustomVariant::new(cx).color(bg).foreground(fg).hover(hover).active(hover))
            .h(px(30.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(bg)
            .when_some(ring, |button, ring| button.border_1().border_color(ring))
            .text_size(px(UI))
            .text_color(fg)
            .font_weight(if busy { FontWeight::NORMAL } else { FontWeight::SEMIBOLD })
            .when(disabled && !busy && !ok, |button| button.opacity(0.45))
            .child(label)
    }

    fn link_who(&self, name: &str, state: Option<&LinkPeerState>) -> gpui::Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(self.link_avatar(name))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(BODY))
                    // Chrome keeps the 22.5px line; GPUI rounds it down, so the card came out 1px short.
                    .line_height(px(23.))
                    .child(name.to_owned()),
            )
            .children(state.map(|state| {
                let (label, color) = match state {
                    LinkPeerState::Working => ("Working", Some(p.amber)),
                    LinkPeerState::Waiting => ("Waiting", Some(p.red)),
                    LinkPeerState::Offline => ("Offline", None),
                    _ => ("Idle", None),
                };
                let dot = div().size(px(7.)).rounded_full();
                div()
                    .ml_auto()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(META))
                    .text_color(color.unwrap_or(p.muted))
                    .child(match (state, color) {
                        (LinkPeerState::Offline, _) => dot.border(px(1.5)).border_color(p.faint),
                        (_, Some(color)) => dot.bg(color),
                        _ => dot.bg(p.faint),
                    })
                    .child(label)
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn link_input(&self, input: &Entity<InputState>, label: impl Into<SharedString>, placeholder: &str,
        size: f32, height: f32, mono: bool, readonly: bool, reserved: f32, failed: bool,
        window: &Window, cx: &Context<Self>,
    ) -> gpui::Div {
        let p = self.palette;
        let focused = !readonly && input.focus_handle(cx).is_focused(window);
        let ring = if failed { p.red } else if focused { tones(&p).coral_soft } else { p.line2 };
        div().relative().min_w_0().h(px(height)).rounded(px(8.)).bg(p.bg)
            .border(px(if focused && !failed { 1.5 } else { 1. })).border_color(ring)
            .text_color(if readonly { p.muted } else { p.ink })
            .when(mono, |field| field.font_family(CODE_FONT))
            .child(Input::new(input).appearance(false).h_full().w_full()
                .pl(px(if focused { 8.5 } else { 9. })).pr(px(reserved))
                .text_size(px(size)).readonly(readonly).aria_label(label))
            .when(!placeholder.is_empty() && input.read(cx).value().is_empty(), |field| {
                field.child(div().absolute().left(px(9.)).top_0().bottom_0().flex().items_center()
                    .text_size(px(size)).text_color(p.faint).child(placeholder.to_owned()))
            })
    }

    fn link_start(&self, id: &str, phase: Option<Phase<'_>>, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        if ui.ask_relay {
            return self.link_relay_prompt(cx);
        }
        let hold = ui.hold.is_some();
        let (status, sas, error, join_code) = match phase {
            Some(Phase::Joining { code, status, sas, error }) => (Some(status), sas, error, code),
            Some(Phase::Linked { sas, .. }) if hold => (None, Some(sas), None, ""),
            _ => (None, None, None, ""),
        };
        let failed = status == Some(&LinkStateErrorStatus::Failed) && !ui.cleared;
        let busy = matches!(status, Some(LinkStateErrorStatus::Connecting | LinkStateErrorStatus::WaitingApproval));
        let locked = busy || hold;
        let text = self.link_code(cx);
        let has_action = !text.is_empty() && !locked;
        let shift = ui.shake.map_or(0., |at| {
            let elapsed = at.elapsed().as_secs_f32() * 1000.;
            if elapsed < SHAKE_MS { window.request_animation_frame(); }
            shake_offset(elapsed)
        });
        let id = id.to_owned();
        let cancel = id.clone();
        div().flex().flex_col().gap(px(10.))
            .when(!locked, |view| view
                .child(self.link_go_button("link-invite", "Invite someone", false, false, false, cx).w_full().h(px(34.))
                    .when_some(ui.invite_focus.as_ref(), |button, focus| self.link_first_button(button, focus, window))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if app.store.settings.as_ref().and_then(|s| s.link_relay.as_ref()).is_some() {
                            app.request(ClientMessage::LinkInvite { session_id: id.clone() });
                        } else {
                            app.dock_motion.link.ask_relay = true;
                            let setup = app.ensure_link_relay_input(window, cx);
                            setup.update(cx, |input, cx| input.focus(window, cx));
                        }
                        cx.notify();
                    })))
                .child(div().h(px(1.)).bg(p.line)))
            .children(ui.code.as_ref().map(|code| {
                let field = if locked && text.is_empty() {
                    div().flex().items_center().h(px(38.)).px(px(9.)).rounded(px(8.))
                        .bg(p.bg).border_1().border_color(p.line2).font_family(CODE_FONT)
                        .text_color(p.muted).text_size(px(UI)).child(pretty(join_code))
                } else {
                    self.link_input(code, "Invite", "Paste an invite", UI, 38., !text.is_empty(),
                        locked, if has_action { 65. } else { 9. }, failed, window, cx)
                };
                field.left(px(shift)).when(has_action, |field| field.child(
                    div().absolute().right(px(3.)).top(px(3.))
                        .child(self.link_go_button("link-join", "Link", false, false, parse_invite(&text).is_none(), cx)
                            .on_click(cx.listener(|app, _, _, cx| app.link_join(cx)))),
                ))
            }))
            .when(failed, |view| view.child(div().id("link-error").role(Role::Alert).mt(px(-4.)).ml(px(2.))
                .text_size(px(META)).text_color(p.red).child(error.unwrap_or(FAIL).to_owned())))
            .when_some(sas, |view, sas| view.child(div().my(px(2.)).flex().justify_center().child(self.link_emojis(sas, 18., 8.))))
            .when(locked, |view| view.child(self.link_go_button(
                "link-join-status", if hold { "✓ Linked" } else { "Waiting for approval" }, busy, hold, true, cx,
            ).disabled(true).w_full().h(px(34.))))
            .when(busy, |view| view.child(div().flex().justify_end().child(
                self.link_button("link-join-cancel", "Cancel")
                    .when_some(ui.cancel_focus.as_ref(), |button, focus| self.link_first_button(button, focus, window))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.link_send(ClientMessage::LinkClose { session_id: cancel.clone() }, false, window, cx);
                    })),
            )))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn link_linked(
        &self,
        id: &str,
        peer: &LinkPeer,
        sas: &[String],
        feed: &[LinkFeedItem],
        wake: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let t = tones(&p);
        let off = peer.state == LinkPeerState::Offline;
        let overlap: HashSet<&str> = peer.overlap.iter().map(String::as_str).collect();
        let files: Vec<&str> = if peer.same_repo {
            peer.overlap.iter().map(String::as_str)
                .chain(peer.files.iter().map(String::as_str).filter(|file| !overlap.contains(file)))
                .collect()
        } else {
            Vec::new()
        };
        let caption = px(CAPTION);
        let tag = |label: String, bg: Hsla, fg: Hsla| {
            div()
                .flex_none()
                .px(px(6.))
                .rounded(px(5.))
                .bg(bg)
                .text_color(fg)
                .text_size(caption)
                .line_height(caption * 1.6)
                .child(label)
        };
        let line = match (off, &peer.line) {
            (true, _) => local_time::clock(peer.last_seen).map(|time| format!("Last seen {time}")),
            (false, line) => line.clone().filter(|line| !line.is_empty()),
        };
        let card = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(3.))
            .px(px(11.))
            .py(px(9.))
            .rounded(px(10.))
            .bg(p.bg)
            .border_1()
            .border_color(p.line)
            .child(self.link_who(&peer.name, Some(&peer.state)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .mt(px(5.))
                    .text_size(px(UI))
                    .child(div().min_w_0().truncate().child(peer.title.clone()))
                    .when(peer.same_repo, |row| row.child(tag("same repo".into(), p.amber_bg, p.amber))),
            )
            .children(line.map(|line| {
                let size = px(META);
                div()
                    .text_size(size)
                    // Web 18.85px (1.45); rounded up as Chrome's layout ends up.
                    .line_height(px(19.))
                    .line_clamp(2)
                    .text_color(p.muted)
                    .child(line)
            }))
            .when(peer.same_repo && (peer.branch.is_some() || !files.is_empty()), |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .mt(px(4.))
                        .font_family(CODE_FONT)
                        .text_size(caption)
                        .text_color(p.faint)
                        .children(peer.branch.clone().map(|branch| div().truncate().text_color(p.muted).child(branch)))
                        .children(files.iter().take(FILES_SHOWN).map(|file| {
                            let shared = overlap.contains(file);
                            div()
                                .truncate()
                                .when(shared, |row| row.text_color(p.amber))
                                .child(if shared { format!("{file} · you too") } else { (*file).to_owned() })
                        }))
                        .when(files.len() > FILES_SHOWN, |list| {
                            list.child(div().child(format!("+{} more", files.len() - FILES_SHOWN)))
                        }),
                )
            });

        let ui_size = px(UI);
        let meta = px(META);
        let time_width = text_width(window, "00:00", UI_FONT, meta, FontWeight::NORMAL);
        let column = px(POPOVER_WIDTH - 2. - 36.) - time_width - px(12.);
        let ui = &self.dock_motion.link;
        let now = now_ms();
        let held: Vec<_> = feed.iter().filter(|item| item.kind != LinkFeedItemKind::Secret
            && item.held.is_some() && !ui.sent_to.contains(&item.id)).map(|item| &item.id).collect();
        let mut prev_new = false;
        let items = feed.iter().enumerate().map(|(index, item)| {
            let new = ui.wash.contains(&item.id);
            let after_new = std::mem::replace(&mut prev_new, new);
            let secret = item.kind == LinkFeedItemKind::Secret;
            let live = secret && live_secret(item, now);
            let tags = if live { Vec::new() } else { self.link_tags(item, &peer.name) };
            let tag_width: Pixels = tags.iter().map(|(label, _)| {
                text_width(window, label, UI_FONT, caption, FontWeight::NORMAL) + px(18.)
            }).fold(px(0.), |sum, width| sum + width);
            // The tags sit inline before the text, so its first line is shorter, as in the web's inline flow.
            let (first, rest) = if secret {
                (String::new(), String::new())
            } else if tags.is_empty() {
                (item.text.clone(), String::new())
            } else {
                let mut wrapper = window.text_system().line_wrapper(gpui::font(UI_FONT), ui_size);
                let fragments = [LineFragment::element(tag_width, 1), LineFragment::text(&item.text)];
                match wrapper.wrap_line(&fragments, column, gpui::IndentAdjustment::NoIndent).next() {
                    Some(boundary) if boundary.ix > 1 => {
                        let mut cut = (boundary.ix - 1).min(item.text.len());
                        // The web breaks only at spaces here; GPUI would also break after "/" or "-".
                        if !item.text[cut..].starts_with(char::is_whitespace)
                            && !item.text[..cut].ends_with(char::is_whitespace)
                        {
                            cut = item.text[..cut].rfind(char::is_whitespace).map_or(0, |space| space + 1);
                        }
                        (item.text[..cut].trim_end().to_owned(), item.text[cut..].trim_start().to_owned())
                    }
                    Some(_) => (String::new(), item.text.clone()),
                    None => (item.text.clone(), String::new()),
                }
            };
            let app_item = item.author == LinkFeedItemAuthor::App;
            let is_held = !secret && item.held.is_some();
            let sent = self.dock_motion.link.sent_to.contains(&item.id);
            let item_id = item.id.clone();
            let session = id.to_owned();
            div()
                .flex()
                .gap(px(12.))
                .px(px(6.))
                .py(px(8.))
                .when(index > 0, |row| row.border_t_1().border_color(if new || after_new { p.line.opacity(0.) } else { p.line }))
                .when(new, |row| row.rounded(px(8.)).bg(p.amber_bg))
                .when(new && after_new, |row| row.mt(px(4.)))
                .text_size(ui_size)
                .line_height(ui_size * 1.45)
                .child(
                    div()
                        .flex_none()
                        .pt(px(1.))
                        .text_size(meta)
                        .text_color(p.faint)
                        .font_features(tnum())
                        .children(local_time::clock(item.at)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(if app_item || off { p.muted } else { p.ink })
                        .when(live, |message| message.child(self.link_secret_card(id, item, now, window, cx)))
                        .when(!live, |message| message.child(
                            div()
                                .flex()
                                .items_center()
                                .children(tags.into_iter().map(|(label, kind)| {
                                    let (bg, fg) = match kind {
                                        "me" => (t.green_t, t.green),
                                        "wait" => (t.red_t, p.red),
                                        _ => (p.amber_bg, p.amber),
                                    };
                                    tag(label, bg, fg).mr(px(6.))
                                }))
                                .child(if secret {
                                    div().flex().items_center().gap(px(6.)).min_w_0().text_color(p.muted)
                                        .child(self.link_lock_icon(if item.from == LinkFeedItemFrom::Peer { p.faint } else { p.amber }))
                                        .child(div().truncate().font_family(CODE_FONT).text_size(meta)
                                            .child(item.name.clone().unwrap_or_else(|| "Secret".into())))
                                } else {
                                    div().min_w_0().child(first)
                                }),
                        ))
                        .when(!rest.is_empty(), |message| message.child(div().child(rest)))
                        .when(is_held || sent, |message| {
                            message.child(if sent {
                                div()
                                    .mt(px(6.))
                                    .h(px(26.))
                                    .flex()
                                    .items_center()
                                    .text_size(meta)
                                    .text_color(t.green)
                                    .child("Sent to your agent")
                                    .into_any_element()
                            } else {
                                div().flex().flex_wrap().gap(px(6.)).mt(px(6.))
                                    .child(self.link_button(SharedString::from(format!("link-forward-{item_id}")), "Send to my agent")
                                        .h(px(26.)).text_size(meta)
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if app.request(ClientMessage::LinkForward { session_id: session.clone(), item_id: item_id.clone() }) {
                                                app.dock_motion.link.sent_to.insert(item_id.clone());
                                                cx.notify();
                                            }
                                        })))
                                    .when(held.len() > 1 && held[0] == &item.id, |row| {
                                        let session_id = id.to_owned();
                                        let item_ids: Vec<_> = held.iter().map(|id| (*id).clone()).collect();
                                        row.child(self.link_button("link-forward-all", "Send all").h(px(26.)).text_size(meta)
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                for item_id in &item_ids {
                                                    if app.request(ClientMessage::LinkForward {
                                                        session_id: session_id.clone(),
                                                        item_id: item_id.clone(),
                                                    }) {
                                                        app.dock_motion.link.sent_to.insert(item_id.clone());
                                                    }
                                                }
                                                cx.notify();
                                            })))
                                    })
                                    .into_any_element()
                            })
                        }),
                )
        });
        let feed_view = (!feed.is_empty()).then(|| {
            div()
                .id("link-feed")
                .role(Role::List)
                .aria_label(format!("Activity with {}", peer.name))
                .flex_shrink(1.)
                .min_h_0()
                .max_h(px(260.))
                .px(px(2.))
                .overflow_y_scroll()
                .children(items)
        });

        let wake = ui.pending_wake.unwrap_or(wake);
        let wake_session = id.to_owned();
        let track = div().relative().flex_none().w(px(30.)).h(px(18.)).rounded_full()
            .bg(if wake { t.go } else { t.track }).border_1()
            .border_color(p.muted.opacity(if wake { 0. } else { 1. }))
            .child(div().absolute().top(px(1.)).left(px(if wake { 13. } else { 1. }))
                .size(px(14.)).rounded_full().bg(p.surface).shadow_sm());
        let switch = div().id("link-wake").role(Role::Switch)
            .aria_toggled(if wake { gpui::accesskit::Toggled::True } else { gpui::accesskit::Toggled::False })
            .aria_label("Wake on notes").focusable().tab_stop(true).cursor_pointer()
            .focus_visible(|style| style.shadow(vec![super::coral_halo(p)]))
            .flex().items_center().gap(px(8.)).text_size(px(UI)).whitespace_nowrap()
            .child(track).child("Wake on notes")
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.request(ClientMessage::LinkWake { session_id: wake_session.clone(), on: !wake }) {
                    app.dock_motion.link.pending_wake = Some(!wake);
                    cx.notify();
                }
            }));
        let session = id.to_owned();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .min_h_0()
            .child(card)
            .children(feed_view)
            .child(self.link_composer(peer, window, cx))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(switch)
                    .child(self.link_emojis(sas, 15., 6.).ml_auto())
                    .child(self.link_button("link-unlink", "Unlink").on_click(cx.listener(move |app, _, window, cx| {
                        app.link_send(ClientMessage::LinkClose { session_id: session.clone() }, true, window, cx)
                    }))),
            )
            .into_any_element()
    }

    fn link_lock_icon(&self, color: Hsla) -> gpui_component::Icon {
        path_icon(12, "M3.6 5.2h4.8a1.3 1.3 0 0 1 1.3 1.3v2.7a1.3 1.3 0 0 1-1.3 1.3H3.6a1.3 1.3 0 0 1-1.3-1.3V6.5a1.3 1.3 0 0 1 1.3-1.3zM3.9 5.2V3.9a2.1 2.1 0 0 1 4.2 0v1.3")
            .size(px(12.)).text_color(color)
    }

    fn flip_link_lock(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.dock_motion.link;
        ui.lock = on;
        if on && ui.secret_name.is_none() {
            let name = cx.new(|cx| InputState::new(window, cx));
            let value = cx.new(|cx| InputState::new(window, cx).masked(true)
                .validate(|text, _| text.encode_utf16().count() <= CONTENT_MAX));
            ui.secret_inputs.push(cx.subscribe_in(&name, window, |app, input, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => {
                        if let Some(value) = &app.dock_motion.link.secret_value {
                            value.update(cx, |input, cx| input.focus(window, cx));
                        }
                    }
                    InputEvent::Change => {
                        let raw = input.read(cx).value();
                        let filtered = raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .skip_while(char::is_ascii_digit).take(SECRET_NAME_MAX).collect::<String>();
                        if filtered != raw.as_ref() {
                            let end = filtered.len();
                            input.update(cx, |input, cx| {
                                input.set_value(filtered, window, cx);
                                input.set_selected_range(end..end, cx);
                            });
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }));
            ui.secret_inputs.push(cx.subscribe_in(&value, window, |app, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    app.send_link_secret(window, cx);
                }
                cx.notify();
            }));
            ui.secret_name = Some(name);
            ui.secret_value = Some(value);
        }
        if let Some(input) = if on { &ui.secret_name } else { &ui.note } {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    fn send_link_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone() else { return };
        let ui = &self.dock_motion.link;
        let (Some(name), Some(value)) = (&ui.secret_name, &ui.secret_value) else { return };
        let name = name.read(cx).value().to_string();
        let value = value.read(cx).value().to_string();
        if ui.lock && valid_secret(&name, &value)
            && self.request(ClientMessage::LinkSecret { session_id, name, value })
        {
            let ui = &mut self.dock_motion.link;
            ui.secret_name = None;
            ui.secret_value = None;
            ui.secret_inputs.clear();
            self.flip_link_lock(false, window, cx);
        }
    }

    fn link_composer(&self, peer: &LinkPeer, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let lock = ui.lock;
        let toggle = Button::new("link-lock").ghost().size(px(34.)).p(px(0.)).flex_none().rounded(px(8.))
            .bg(if lock { p.amber_bg } else { p.bg }).border_1()
            .border_color(if lock { p.amber } else { p.line2 }).cursor_pointer()
            .accessibility_label(if lock { "Back to a note" } else { "Send a secret" })
            .child(self.link_lock_icon(if lock { p.amber } else { p.muted }).size(px(13.)))
            .on_click(cx.listener(move |app, _, window, cx| app.flip_link_lock(!lock, window, cx)));
        let row = div().flex().gap(px(6.)).child(toggle);
        let box_view = div().flex_none().flex().flex_col().gap(px(10.));
        if let (true, Some(name), Some(value)) = (lock, &ui.secret_name, &ui.secret_value) {
            let ready = valid_secret(&name.read(cx).value(), &value.read(cx).value());
            return box_view
                .child(row.child(self.link_input(name, "Secret name", "NAME", UI, 34., true, false, 9., false, window, cx).flex_1()))
                .child(self.link_input(value, "Secret value", "Value", UI, 34., true, false, 9., false, window, cx))
                .child(div().flex().justify_end().mt(px(-2.))
                    .child(self.link_go_button("link-send-secret", "Send secret", false, false, !ready, cx)
                        .on_click(cx.listener(|app, _, window, cx| app.send_link_secret(window, cx)))));
        }
        let placeholder = format!("Note to {}", peer.name);
        box_view.child(row.children(ui.note.as_ref().map(|note| {
            self.link_input(note, placeholder.clone(), &placeholder, UI, 34., false, false, 56., false, window, cx)
                .flex_1()
                .child(div().absolute().right(px(7.)).top_0().bottom_0().flex().items_center()
                    .child(Button::new("link-send-note").ghost().px(px(5.)).h(px(17.)).rounded(px(5.))
                        .border_1().border_b_2().border_color(p.line).bg(p.surface)
                        .font_family(CODE_FONT).text_size(px(CAPTION)).text_color(p.faint)
                        .accessibility_label("Send note").child("Enter")
                        .on_click(cx.listener(|app, _, window, cx| app.send_link_note(window, cx)))))
        })))
    }

    pub(crate) fn current_link_secret(&self, session: &str, item_id: &str) -> Option<&LinkFeedItem> {
        let now = now_ms();
        match self.store.links.get(session).and_then(phase) {
            Some(Phase::Linked { feed, .. }) => feed.iter().find(|item| item.id == item_id && live_secret(item, now)),
            _ => None,
        }
    }

    fn begin_link_env(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store.current.as_ref().is_some_and(|session| self.current_link_secret(session, &id).is_some()) {
            cx.notify();
            return;
        }
        let cwd = self.store.current.as_ref()
            .and_then(|id| self.store.roster.iter().find(|session| session.id == *id))
            .map_or("", |session| session.cwd.as_str());
        let path = std::path::Path::new(cwd).join(".env").to_string_lossy().into_owned();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(path));
        let events = cx.subscribe_in(&input, window, |app, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) { app.save_link_env(cx); }
            cx.notify();
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let ui = &mut self.dock_motion.link;
        ui.env_path = Some(input);
        ui.env_item = Some(id);
        ui.env_events = Some(events);
        cx.notify();
    }

    pub(super) fn cancel_link_env(&mut self, cx: &mut Context<Self>) -> bool {
        let ui = &mut self.dock_motion.link;
        if ui.env_item.take().is_none() { return false; }
        ui.env_path = None;
        ui.env_events = None;
        cx.notify();
        true
    }

    fn save_link_env(&mut self, cx: &mut Context<Self>) {
        let ui = &self.dock_motion.link;
        let (Some(session_id), Some(item_id), Some(input)) = (
            self.store.current.clone(), ui.env_item.as_ref(), ui.env_path.as_ref(),
        ) else { return };
        let path = input.read(cx).value().trim().to_owned();
        if !path.is_empty() && self.current_link_secret(&session_id, item_id).is_some()
            && self.request(ClientMessage::LinkEnv { session_id, item_id: item_id.clone(), path })
        {
            self.cancel_link_env(cx);
        }
    }

    fn link_secret_card(&self, session: &str, item: &LinkFeedItem, now: f64, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let item_id = item.id.clone();
        let show_id = item_id.clone();
        let env_id = item_id.clone();
        let session_id = session.to_owned();
        let shown = ui.shown.contains(&item.id);
        let copied = ui.copied.as_ref().is_some_and(|(id, _)| id.as_ref() == Some(&item.id));
        let controls = if ui.env_item.as_ref() == Some(&item.id) && let Some(input) = &ui.env_path {
            div().flex().flex_col().gap(px(6.))
                .child(self.link_input(input, ".env file", "", META, 30., true, false, 7., false, window, cx))
                .child(div().flex().justify_end().gap(px(6.))
                    .child(self.link_go_button((SharedString::from(item.id.clone()), 0usize), "Save", false, false, input.read(cx).value().trim().is_empty(), cx)
                        .h(px(28.)).px(px(10.)).text_size(px(META))
                        .on_click(cx.listener(|app, _, _, cx| app.save_link_env(cx))))
                    .child(self.link_button((SharedString::from(item.id.clone()), 1usize), "Cancel").h(px(28.)).px(px(9.)).text_size(px(META))
                        .on_click(cx.listener(|app, _, _, cx| { app.cancel_link_env(cx); }))))
        } else {
            div().flex().flex_wrap().gap(px(6.))
                .child(self.link_go_button(SharedString::from(format!("link-secret-copy-{item_id}")),
                    if copied { "Copied" } else { "Copy" }, false, copied, false, cx)
                    .h(px(28.)).min_w(px(68.)).px(px(10.)).text_size(px(META))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(item) = app.current_link_secret(&session_id, &item_id) {
                            app.copy_link_text(Some(item_id.clone()), item.text.clone(), cx);
                        } else {
                            cx.notify();
                        }
                    })))
                .child(self.link_button(SharedString::from(format!("link-secret-show-{show_id}")), if shown { "Hide" } else { "Show" })
                    .h(px(28.)).px(px(9.)).text_size(px(META)).when(shown, |button| button.bg(p.hover))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.store.current.as_ref().is_some_and(|session| app.current_link_secret(session, &show_id).is_some()) {
                            let shown = &mut app.dock_motion.link.shown;
                            if !shown.remove(&show_id) { shown.insert(show_id.clone()); }
                        }
                        cx.notify();
                    })))
                .child(self.link_button(SharedString::from(format!("link-secret-env-{env_id}")), "Add to .env")
                    .h(px(28.)).px(px(9.)).text_size(px(META))
                    .on_click(cx.listener(move |app, _, window, cx| app.begin_link_env(env_id.clone(), window, cx))))
        };
        div().flex().flex_col().min_w_0().px(px(9.)).pt(px(7.)).pb(px(9.))
            .rounded(px(8.)).bg(p.surface).border_1().border_color(p.line2)
            .child(div().flex().items_center().gap(px(7.)).text_size(px(META))
                .child(self.link_lock_icon(p.amber))
                .child(div().flex_1().min_w_0().truncate().font_family(CODE_FONT).text_color(p.ink)
                    .child(item.name.clone().unwrap_or_else(|| "Secret".into())))
                .child(div().flex_none().text_color(p.muted).font_features(tnum())
                    .child(mmss(item.expires_at.unwrap_or_default() - now))))
            .child(div().min_w_0().mt(px(6.)).mb(px(9.)).font_family(CODE_FONT)
                .text_size(px(META)).line_height(px(19.5)).text_color(if shown { p.ink } else { p.muted })
                .child(if shown { item.text.clone() } else { masked_secret(&item.text) }))
            .child(controls)
    }

    fn link_tags(&self, item: &LinkFeedItem, name: &str) -> Vec<(String, &'static str)> {
        if item.author == LinkFeedItemAuthor::App {
            return Vec::new();
        }
        let peer = item.from == LinkFeedItemFrom::Peer;
        let kind = match item.kind {
            LinkFeedItemKind::Waiting => {
                Some((if peer { "Waiting on you".to_owned() } else { format!("Waiting on {name}") }, "wait"))
            }
            LinkFeedItemKind::Tests => Some(("Tests".to_owned(), "tests")),
            _ => None,
        };
        if peer && let Some(kind) = kind {
            return vec![kind];
        }
        let agent = item.author == LinkFeedItemAuthor::Agent;
        let who = if peer {
            (if agent { format!("{name}'s agent") } else { name.to_owned() }, "peer")
        } else {
            (if agent { "Your agent".to_owned() } else { "You".to_owned() }, "me")
        };
        std::iter::once(who).chain(kind).collect()
    }
}

pub(super) fn link_menu_icon() -> gpui_component::Icon {
    path_icon(12, LINK_GLYPH)
}
