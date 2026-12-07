use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, rc::Rc, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    TextRun, Window, div, point, prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    Disableable as _, FocusableExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
};

use super::{ChromeMenu, path_icon};
use crate::{
    conversation::local_time,
    i18n::{tr, trf},
    protocol::{
        ClientMessage, LinkAgentMode, LinkFeedItem, LinkFeedItemAuthor, LinkFeedItemFrom, LinkFeedItemKind, LinkPeer, LinkPeerState,
        LinkState, LinkStateCase1Request, LinkStateErrorStatus, LiteralBool, ServerMessage, ServerMessageLinkEnvResultConfirm,
    },
    shell::Desktop,
    theme::{CODE_FONT, Palette},
};

pub(super) const LINK_GLYPH: &str = "M4.9 7.1 7.1 4.9M4.4 5.4 3.1 6.7a1.9 1.9 0 0 0 2.7 2.7l1.3-1.3M7.6 6.6l1.3-1.3a1.9 1.9 0 0 0-2.7-2.7L4.9 3.9";
// Web `.pop.lk-pop` is 340px with its 1px ring outside; the native border sits inside the box.
pub(super) const POPOVER_WIDTH: f32 = 342.;
// The linked chat: 440px plus the same 1px ring.
pub(super) const CHAT_WIDTH: f32 = 442.;
pub(super) const CHAT_HEIGHT: f32 = 820.;
pub(super) const EXPANDED_WIDTH: f32 = 1080.;
pub(super) const EXPANDED_HEIGHT: f32 = 780.;
const RAIL_WIDTH: f32 = 300.;
const SENT_SHOWN: usize = 3;
// How far above the newest message the reader may be before new ones raise "Jump to latest".
const AWAY: f32 = 48.;
const FAIL: &str = "This code didn't work. Ask for a new one";
const CONTENT_MAX: usize = 12_000;
const SECRET_NAME_MAX: usize = 100;
const FORWARD_MAX: usize = 50;
const THEIRS_SHOWN: usize = 2;
const HOLD: Duration = Duration::from_millis(1200);
const COPIED: Duration = Duration::from_millis(1400);
const TIP_DELAY: Duration = Duration::from_millis(350);
const ENV_DONE: Duration = Duration::from_millis(2400);
const SHAKE_MS: f32 = 280.;
// The web's chrome type roles (--fs-caption, --fs-meta, --fs-ui, --fs-body); --ts only scales the conversation.
const CAPTION: f32 = 12.;
const META: f32 = 13.;
const UI: f32 = 14.;
const BODY: f32 = 15.;
const EXPAND_GLYPH: &str = "M8 2h3v3M11 2 7.5 5.5M5 11H2V8M2 11l3.5-3.5";
const COLLAPSE_GLYPH: &str = "M7.5 5.5H11M7.5 5.5V2M5.5 7.5H2M5.5 7.5V11M7.5 5.5l4-4M5.5 7.5l-4 4";
const CLOSE_GLYPH: &str = "M3.5 3.5l6 6M9.5 3.5l-6 6";
const AGENT_MODES: [(LinkAgentMode, &str, &str); 3] = [
    (LinkAgentMode::Off, "Off##link", "Notes wait for you. Your agent's notes are drafts you send."),
    (LinkAgentMode::Tell, "Tell me", "Your agent tells you when a note arrives. Its notes are drafts you send."),
    (LinkAgentMode::Auto, "Auto-send##link", "Your agent tells you when notes arrive and sends its notes without asking."),
];

// What to do with a value once `link-reveal` answers.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LinkReveal {
    Copy,
    Show,
    // From a heads-up card: copy and say so in the toast.
    Notice,
}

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
    note: Option<Entity<TextareaState>>,
    note_for: Option<String>,
    invite_focus: Option<FocusHandle>,
    cancel_focus: Option<FocusHandle>,
    secret_inputs: Vec<Subscription>,
    pending_agent: Option<LinkAgentMode>,
    agent_hover: Option<(usize, Instant)>,
    lock: bool,
    secret_name: Option<Entity<InputState>>,
    secret_value: Option<Entity<InputState>>,
    secret_pending: bool,
    secret_error: Option<String>,
    // Shown values only; cleared on hide, expiry, link end, close and disconnect.
    values: HashMap<String, String>,
    reveals: HashMap<String, LinkReveal>,
    gone: HashSet<String>,
    env_item: Option<String>,
    env_rail: bool,
    env_path: Option<Entity<InputState>>,
    env_events: Option<Subscription>,
    env_pending: bool,
    env_confirm: Option<(String, String, String)>,
    env_note: Option<(String, bool, String)>,
    invite_span: Option<(f64, f64)>,
    capture_loaded: bool,
    pub(super) expanded: bool,
    feed_scroll: ScrollHandle,
    // The feed's scroll range last frame; a change while at the bottom keeps it pinned there.
    feed_max: Rc<Cell<Pixels>>,
    away: bool,
    jump: bool,
    newest: Option<String>,
    scroll_to: RefCell<Option<String>>,
    theirs_open: bool,
    // Notes unseen when the view opened, or landing while it is open, keep a ring until it closes.
    wash: HashSet<String>,
    // Where the popover hangs, taken from the chip once per opening as the web's place() does.
    pub(super) anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    tick: Option<Task<()>>,
    _inputs: Vec<Subscription>,
}

enum Phase<'a> {
    Inviting { code: &'a str, relay: Option<&'a str>, expires_at: f64, request: Option<&'a LinkStateCase1Request> },
    Joining { code: &'a str, status: &'a LinkStateErrorStatus, sas: Option<&'a [String]>, error: Option<&'a str> },
    Linked { peer: &'a LinkPeer, sas: &'a [String], feed: &'a [LinkFeedItem], agent: &'a LinkAgentMode },
}

fn phase(link: &LinkState) -> Option<Phase<'_>> {
    match link {
        LinkState::Case1 { code, relay, expires_at, request, .. } => {
            Some(Phase::Inviting { code, relay: relay.as_deref(), expires_at: *expires_at, request: request.as_ref() })
        }
        LinkState::Error { code, status, sas, error, .. } => {
            Some(Phase::Joining { code, status, sas: sas.as_deref(), error: error.as_deref() })
        }
        LinkState::Case3 { peer, sas, feed, agent, .. } => Some(Phase::Linked { peer, sas, feed, agent }),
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

// Values never ride in the link state; `live` says the server can still hand this one out.
fn live_secret(item: &LinkFeedItem, now: f64) -> bool {
    item.kind == LinkFeedItemKind::Secret && item.from == LinkFeedItemFrom::Peer
        && item.live.is_some() && item.expires_at.is_some_and(|expiry| expiry > now)
}

fn is_event(item: &LinkFeedItem) -> bool {
    item.author == LinkFeedItemAuthor::App || item.kind == LinkFeedItemKind::Event
}

fn valid_secret(name: &str, value: &str) -> bool {
    name.len() <= SECRET_NAME_MAX
        && name.bytes().next().is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !value.trim().is_empty()
        && value.encode_utf16().count() <= CONTENT_MAX
}

fn mmss(end: f64, now: f64) -> String {
    let secs = ((end - now).max(0.) / 1000.).ceil() as u64;
    if secs > 0 {
        crate::display_time::change_at(end - (secs - 1) as f64 * 1000.);
    }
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
        None => (Chip::Idle, tr("Link##noun").into()),
        Some(Phase::Inviting { request: Some(request), .. }) => (Chip::Req, trf("{name} wants to link", &[("name", &request.name)])),
        Some(Phase::Inviting { .. }) => (Chip::Wait, tr("Waiting for link").into()),
        Some(Phase::Joining { status, .. }) => {
            (if *status == LinkStateErrorStatus::Failed { Chip::Idle } else { Chip::Wait }, tr("Link##noun").into())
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

fn state_label(state: &LinkPeerState) -> &'static str {
    tr(match state {
        LinkPeerState::Working => "Working",
        LinkPeerState::Waiting => "Waiting",
        LinkPeerState::Offline => "Offline",
        _ => "Idle",
    })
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
    // Link sizes follow the text-size setting the way the dock rows do.
    fn fs(&self, base: f32) -> Pixels {
        self.text_scale.shell(base)
    }

    pub(crate) fn observe_link(&mut self, message: &ServerMessage, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            ServerMessage::Settings { settings, reply } => {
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
            ServerMessage::Hello { .. } => {
                self.link_disconnected();
                return;
            }
            ServerMessage::LinkReveal { session_id, item_id, value } => {
                self.link_revealed(session_id, item_id, value.clone(), cx);
                return;
            }
            ServerMessage::LinkEnvResult { session_id, item_id, path, ok, message, confirm } => {
                if !self.is_selected(session_id) { return; }
                let ui = &mut self.dock_motion.link;
                ui.env_pending = false;
                if confirm.as_ref() == Some(&ServerMessageLinkEnvResultConfirm::Replace) {
                    ui.env_confirm = Some((item_id.clone(), path.clone(), message.clone()));
                } else {
                    ui.env_confirm = None;
                    ui.env_note = Some((item_id.clone(), *ok, message.clone()));
                    // The success line stays a moment, then the buttons come back.
                    if *ok {
                        let item = item_id.clone();
                        cx.spawn(async move |desktop, cx| {
                            cx.background_executor().timer(ENV_DONE).await;
                            let _ = desktop.update(cx, |app, cx| {
                                if app.dock_motion.link.env_note.as_ref().is_some_and(|(id, ok, _)| *ok && *id == item) {
                                    app.cancel_link_env(cx);
                                }
                            });
                        }).detach();
                    }
                }
                cx.notify();
                return;
            }
            ServerMessage::LinkSecretResult { session_id, ok, error } => {
                if !self.is_selected(session_id) { return; }
                let ui = &mut self.dock_motion.link;
                ui.secret_pending = false;
                if *ok {
                    ui.secret_error = None;
                    ui.secret_name = None;
                    ui.secret_value = None;
                    ui.secret_inputs.clear();
                    self.flip_link_lock(false, window, cx);
                } else {
                    ui.secret_error = Some(error.clone().unwrap_or_else(|| tr("Not sent").into()));
                }
                cx.notify();
                return;
            }
            _ => {}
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
                            app.dock_motion.link.feed_scroll.scroll_to_bottom();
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
        let mut placeholder = None;
        if let Some(Phase::Linked { feed, agent, peer, .. }) = next {
            if !matches!(old, Some(Phase::Linked { agent: previous, .. }) if previous == agent) {
                ui.pending_agent = None;
            }
            let now = now_ms();
            ui.sent_to.retain(|id| feed.iter().any(|item| item.id == *id));
            ui.values.retain(|id, _| feed.iter().any(|item| item.id == *id && live_secret(item, now)));
            ui.gone.retain(|id| feed.iter().any(|item| item.id == *id));
            if open {
                ui.wash.extend(feed.iter().filter(|item| is_unread(item)).map(|item| item.id.clone()));
            }
            // Feed is newest first; follow it at the bottom, or offer a jump when the reader scrolled up.
            let newest = feed.first();
            if newest.map(|item| &item.id) != ui.newest.as_ref() {
                let had = ui.newest.is_some();
                ui.newest = newest.map(|item| item.id.clone());
                let mine = newest.is_some_and(|item| item.from == LinkFeedItemFrom::Me && item.draft.is_none());
                if !ui.away || mine {
                    ui.feed_scroll.scroll_to_bottom();
                    ui.jump = false;
                } else if had {
                    ui.jump = true;
                }
            }
            if ui.note_for.as_deref() != Some(peer.name.as_str()) {
                ui.note_for = Some(peer.name.clone());
                placeholder = Some(trf("Note to {name}", &[("name", &peer.name)]));
            }
        } else {
            ui.values.clear();
            ui.reveals.clear();
            ui.newest = None;
            ui.jump = false;
            ui.away = false;
        }
        if let (Some(text), Some(note)) = (placeholder, ui.note.clone()) {
            note.update(cx, |note, cx| note.set_placeholder(text, window, cx));
        }
        if next.is_none() && matches!(old, Some(Phase::Linked { .. })) && open {
            self.close_chrome_menu(window, cx);
        }
        if open && unread(link.as_ref()) > 0 {
            self.request(ClientMessage::LinkSeen { session_id: session_id.clone() });
        }
    }

    fn link_revealed(&mut self, session_id: &str, item_id: &str, value: Option<String>, cx: &mut Context<Self>) {
        let intent = self.dock_motion.link.reveals.remove(item_id);
        let Some(intent) = intent.filter(|_| self.is_selected(session_id)) else { return };
        let Some(value) = value else {
            self.dock_motion.link.gone.insert(item_id.to_owned());
            self.dock_motion.link.values.remove(item_id);
            if intent == LinkReveal::Notice {
                self.store.notice = Some(tr("Secret expired").into());
            }
            cx.notify();
            return;
        };
        match intent {
            LinkReveal::Copy => self.copy_link_text(Some(item_id.to_owned()), value, cx),
            LinkReveal::Notice => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
                self.store.notice = Some(tr("Copied").into());
            }
            LinkReveal::Show => {
                self.dock_motion.link.values.insert(item_id.to_owned(), value);
            }
        }
        cx.notify();
    }

    // Copy, Show and the heads-up Copy all fetch the value from the server for this tab only.
    pub(crate) fn reveal_link_secret(&mut self, session: &str, item_id: &str, intent: LinkReveal, cx: &mut Context<Self>) {
        if self.request(ClientMessage::LinkReveal { session_id: session.to_owned(), item_id: item_id.to_owned() }) {
            self.dock_motion.link.reveals.insert(item_id.to_owned(), intent);
        } else if intent == LinkReveal::Notice {
            self.store.notice = Some(tr("Not connected").into());
        }
        cx.notify();
    }

    pub(crate) fn link_disconnected(&mut self) {
        let ui = &mut self.dock_motion.link;
        ui.values.clear();
        ui.reveals.clear();
        ui.env_pending = false;
        ui.secret_pending = false;
    }

    pub(super) fn dismiss_link_ui(&mut self) {
        let ui = &mut self.dock_motion.link;
        ui.ask_relay = false;
        ui.relay_save = None;
        ui.tick = None;
        ui.hold = None;
        ui.copied = None;
        ui.lock = false;
        ui.secret_name = None;
        ui.secret_value = None;
        ui.secret_error = None;
        ui.secret_pending = false;
        ui.values.clear();
        ui.reveals.clear();
        ui.env_path = None;
        ui.env_events = None;
        ui.env_item = None;
        ui.env_confirm = None;
        ui.env_note = None;
        ui.env_pending = false;
        ui.secret_inputs.clear();
        ui.agent_hover = None;
        ui.jump = false;
        ui.away = false;
        ui.theirs_open = false;
        ui.wash.clear();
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
            let ui = &mut self.dock_motion.link;
            // Reset here, not on close, so the closing fade keeps the expanded size and scroll.
            ui.expanded = false;
            ui.feed_scroll = ScrollHandle::new();
            ui.feed_max.set(px(0.));
            let targeted = ui.scroll_to.borrow().is_some();
            ui.away = targeted;
            ui.jump = false;
            if !targeted {
                ui.feed_scroll.scroll_to_bottom();
            }
        }
        if let Some(id) = self.store.current.clone()
            && let Some(Phase::Linked { feed, .. }) = self.store.links.get(&id).and_then(phase)
        {
            let fresh: Vec<String> = feed.iter().filter(|item| is_unread(item)).map(|item| item.id.clone()).collect();
            if !fresh.is_empty() {
                self.dock_motion.link.wash.extend(fresh);
                self.request(ClientMessage::LinkSeen { session_id: id });
            }
        }
        self.focus_link_first(window, cx);
        cx.notify();
    }

    // The secrets heads-up: the expanded chat, whose rail lists them first.
    pub(crate) fn open_link_secrets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_link_popover(window, cx);
        if self.link_chat_mode() == Some(false) {
            self.set_link_expanded(true, window, cx);
        }
    }

    // Heads-up Open: the chat at a given message (a draft or a secret).
    pub(crate) fn open_link_at(&mut self, item: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = item {
            self.dock_motion.link.scroll_to.replace(Some(item));
            self.dock_motion.link.away = true;
        }
        self.show_link_popover(window, cx);
    }

    fn set_link_expanded(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.dock_motion.link;
        ui.expanded = on;
        ui.agent_hover = None;
        if ui.scroll_to.borrow().is_none() {
            ui.feed_scroll.scroll_to_bottom();
            ui.away = false;
            ui.jump = false;
        }
        self.replay_chrome_menu_entry();
        self.focus_link_first(window, cx);
        cx.notify();
    }

    // TARCSWEB_GPUI_CAPTURE_LINK=<file.json> applies a local link state to the current session, as the web captures do.
    pub(crate) fn capture_link_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.link.capture_loaded { return; }
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_LINK") else { return };
        let Some(session_id) = self.store.current.clone() else { return };
        self.dock_motion.link.capture_loaded = true;
        let Some(fixture) = std::fs::read_to_string(path).ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else { return };
        // A fixture without "link" leaves the server's state alone and only drives the preview.
        let Some(state) = fixture.get("link") else { return };
        let link = (!state.is_null()).then(|| serde_json::from_value::<LinkState>(state.clone()).ok()).flatten();
        let message = ServerMessage::Link { session_id, link };
        self.observe_link(&message, window, cx);
        self.store.apply_message(message);
        cx.notify();
    }

    pub(crate) fn capture_link_popover(&mut self, _join: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.capture_link_fixture(window, cx);
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_LINK") else {
            self.show_link_popover(window, cx);
            return;
        };
        let Some(fixture) = std::fs::read_to_string(path).ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else { return };
        let preview = &fixture["preview"];
        let session = self.store.current.clone().unwrap_or_default();
        self.open_link_at(preview["at"].as_str().map(str::to_owned), window, cx);
        if preview["expanded"] == true { self.set_link_expanded(true, window, cx); }
        if preview["secrets"] == true { self.open_link_secrets(window, cx); }
        if let Some(invite) = preview["invite"].as_str() && let Some(input) = &self.dock_motion.link.code {
            input.update(cx, |input, cx| {
                input.set_value(invite.to_owned(), window, cx);
                input.focus(window, cx);
            });
        }
        if let Some(text) = preview["note"].as_str() && let Some(note) = self.dock_motion.link.note.clone() {
            note.update(cx, |note, cx| note.set_value(text.to_owned(), window, cx));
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
            if preview["send_secret"] == true { self.send_link_secret(window, cx); }
        }
        // These go through the fake server, so the PNG shows its real reply.
        if let Some(id) = preview["show"].as_str() { self.reveal_link_secret(&session, id, LinkReveal::Show, cx); }
        if let Some(id) = preview["copy"].as_str() { self.reveal_link_secret(&session, id, LinkReveal::Copy, cx); }
        if let Some(id) = preview["env"].as_str() {
            self.begin_link_env(id.into(), preview["rail"] == true, window, cx);
            if preview["env_save"] == true { self.save_link_env(false, cx); }
            if preview["env_replace"] == true { self.save_link_env(true, cx); }
        }
        if let Some(mode) = preview["hover"].as_u64() {
            self.dock_motion.link.agent_hover = Some((mode as usize, Instant::now() - TIP_DELAY));
        }
        if preview["theirs"] == true { self.dock_motion.link.theirs_open = true; }
        // The same calls the buttons make, so the fake server logs the real messages.
        let (request_id, held) = match self.store.links.get(&session).and_then(phase) {
            Some(Phase::Inviting { request: Some(request), .. }) => (Some(request.id.clone()), Vec::new()),
            Some(Phase::Linked { feed, .. }) => (None, feed.iter()
                .filter(|item| item.held.is_some() && item.kind != LinkFeedItemKind::Secret).map(|item| item.id.clone()).collect()),
            _ => (None, Vec::new()),
        };
        if preview["answer"] == true && let Some(request_id) = request_id {
            self.answer_link(&session, true, &request_id);
        }
        if preview["forward_all"] == true && !held.is_empty() {
            self.forward_link_notes(&session, held, cx);
        }
        if let Some(index) = preview["agent"].as_u64() && let Some((mode, ..)) = AGENT_MODES.get(index as usize) {
            self.set_link_agent(&session, mode.clone(), cx);
        }
        if preview["jump"] == true {
            let ui = &mut self.dock_motion.link;
            ui.away = true;
            ui.jump = true;
        }
        if let Some(ids) = preview["sent"].as_array() {
            self.dock_motion.link.sent_to.extend(ids.iter().filter_map(|id| id.as_str()).map(str::to_owned));
        }
        if preview["blur"] == true { window.blur(cx); }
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
                    input.focus_handle(cx).focus(window, cx);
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

    // Ticks once a second only while the popover is open, for countdowns and secret expiry.
    fn start_link_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        self.dock_motion.link.tick = Some(cx.spawn_in(window, async move |desktop, cx| loop {
            executor.timer(Duration::from_secs(1)).await;
            let on = desktop
                .update(cx, |app, cx| {
                    let on = app.dock_motion.menu_open(&ChromeMenu::Link);
                    if on {
                        app.prune_link_values();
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

    fn prune_link_values(&mut self) {
        if !self.store.connected() {
            self.link_disconnected();
            return;
        }
        let now = now_ms();
        let feed = match self.store.current.as_ref().and_then(|id| self.store.links.get(id)).and_then(phase) {
            Some(Phase::Linked { feed, .. }) => feed,
            _ => &[],
        };
        self.dock_motion.link.values.retain(|id, _| feed.iter().any(|item| item.id == *id && live_secret(item, now)));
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
            let placeholder = ui.note_for.as_ref().map_or_else(|| tr("Note").to_owned(), |name| trf("Note to {name}", &[("name", name)]));
            let note = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder).auto_grow(1, 6).submit_on_enter(true));
            let events = cx.subscribe_in(&note, window, |app, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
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
        if !text.is_empty() && text.encode_utf16().count() <= CONTENT_MAX && self.request(ClientMessage::LinkNote { session_id, text }) {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            let ui = &mut self.dock_motion.link;
            ui.feed_scroll.scroll_to_bottom();
            ui.away = false;
            ui.jump = false;
        }
    }

    fn link_send(&mut self, message: ClientMessage, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.request(message);
        if close {
            self.close_chrome_menu(window, cx);
        }
        cx.notify();
    }

    // The server ignores an answer for a request other than the one on screen.
    fn answer_link(&mut self, session: &str, accept: bool, request_id: &str) {
        self.request(ClientMessage::LinkAnswer { session_id: session.to_owned(), accept, request_id: Some(request_id.to_owned()) });
    }

    fn set_link_agent(&mut self, session: &str, mode: LinkAgentMode, cx: &mut Context<Self>) {
        self.dock_motion.link.agent_hover = None;
        if self.request(ClientMessage::LinkAgent { session_id: session.to_owned(), mode: mode.clone() }) {
            self.dock_motion.link.pending_agent = Some(mode);
        }
        cx.notify();
    }

    // Only the ids on screen; the server forwards those still held.
    fn forward_link_notes(&mut self, session: &str, item_ids: Vec<String>, cx: &mut Context<Self>) {
        if self.request(ClientMessage::LinkForwardAll { session_id: session.to_owned(), item_ids: Some(item_ids.clone()) }) {
            self.dock_motion.link.sent_to.extend(item_ids);
            cx.notify();
        }
    }

    pub(crate) fn link_draft(&mut self, session: &str, item_id: &str, send: bool, cx: &mut Context<Self>) {
        self.request(ClientMessage::LinkDraft { session_id: session.to_owned(), item_id: item_id.to_owned(), send });
        cx.notify();
    }

    // The note field outlives a language change, so its placeholder is set again.
    pub(crate) fn retranslate_link_note(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &self.dock_motion.link;
        if let Some(note) = &ui.note {
            let text = ui.note_for.as_ref().map_or_else(|| tr("Note").to_owned(), |name| trf("Note to {name}", &[("name", name)]));
            note.update(cx, |note, cx| note.set_placeholder(text, window, cx));
        }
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

    // Some(expanded) while the linked chat shows, for the popover's size and padding.
    pub(super) fn link_chat_mode(&self) -> Option<bool> {
        let link = self.store.current.as_ref().and_then(|id| self.store.links.get(id));
        (matches!(link.and_then(phase), Some(Phase::Linked { .. })) && self.dock_motion.link.hold.is_none())
            .then_some(self.dock_motion.link.expanded)
    }

    // The session list's mark for a live link, a small copy of the title chip (web `.lk-tab`).
    pub(super) fn render_row_link(&self, session: &str, scale: impl Fn(f32) -> Pixels) -> Option<AnyElement> {
        let link = self.store.links.get(session);
        if !matches!(link.and_then(phase), Some(Phase::Linked { .. })) {
            return None;
        }
        let p = self.palette;
        let t = tones(&p);
        let (kind, label) = chip_of(link);
        let notes = unread(link);
        let dot = div().flex_none().size(px(6.)).rounded_full();
        let dot = match kind {
            Chip::Off => dot.border(px(1.5)).border_color(p.faint),
            Chip::On => dot.bg(t.green),
            _ => dot.bg(p.amber),
        };
        Some(
            div().flex_none().max_w(px(104.)).h(px(16.)).px(px(6.)).flex().items_center().gap(px(4.))
                .rounded_full().border_1().border_color(if kind == Chip::Off { p.line2 } else { t.coral_soft })
                .text_size(scale(11.)).text_color(p.muted).whitespace_nowrap()
                .child(dot)
                .child(div().min_w_0().truncate().child(label))
                .when(notes > 0, |pill| pill.child(
                    div().flex_none().min_w(px(14.)).h(px(14.)).px(px(3.)).mr(px(-3.)).rounded_full()
                        .bg(p.amber).text_color(t.on_go).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD)
                        .flex().items_center().justify_center()
                        .child(notes.to_string()),
                ))
                .into_any_element(),
        )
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
        let mut a11y = trf("Session link: {name}", &[("name", &label)]);
        match kind {
            Chip::Off => a11y = format!("{a11y}, {}", tr("offline")),
            Chip::Work => a11y = format!("{a11y}, {}", tr("working")),
            _ => {}
        }
        if notes > 0 {
            a11y = format!("{a11y}, {}", trf(if notes == 1 { "{n} new note" } else { "{n} new notes" }, &[("n", &notes)]));
        }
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
        let chat = self.link_chat_mode().is_some();
        let view = match link.and_then(phase) {
            Some(Phase::Linked { peer, sas, feed, agent }) if self.dock_motion.link.hold.is_none() => {
                self.link_chat(&id, peer, sas, feed, agent, window, cx)
            }
            Some(Phase::Inviting { request: Some(request), .. }) => self.link_request(&id, request, window, cx),
            Some(Phase::Inviting { code, relay, expires_at, .. }) => self.link_invite(&id, code, relay, expires_at, window, cx),
            phase => self.link_start(&id, phase, window, cx),
        };
        // The web body line height; GPUI's default is taller.
        div().flex().flex_col().min_h_0().line_height(relative(1.5)).when(chat, |view| view.flex_1().size_full())
            .child(view).into_any_element()
    }

    fn link_button(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Button {
        self.link_button_sized(id, label, px(UI))
    }

    // The Button's own label size wins over the outer one, so the size rides on the label's div.
    fn link_button_sized(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, size: Pixels) -> Button {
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
            .text_color(p.ink)
            .child(div().text_size(size).child(label.into()))
    }

    // Web `.lk-btn.sm`: 26px, meta text.
    fn link_small(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Button {
        self.link_button_sized(id, label, self.fs(META)).h(px(26.)).px(px(10.))
    }

    fn link_small_go(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, ok: bool, disabled: bool, cx: &Context<Self>) -> Button {
        self.link_go_sized(id, label, false, ok, disabled, self.fs(META), cx).h(px(26.)).px(px(10.))
    }

    // Web `.lk-rs-a .lk-btn`: the rail's 24px caption buttons.
    fn link_tiny(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, ok: bool) -> Button {
        let t = tones(&self.palette);
        self.link_button_sized(id, label, self.fs(CAPTION)).h(px(24.)).px(px(8.)).when(ok, |button| button.text_color(t.green))
    }

    fn link_icon_button(&self, id: &'static str, glyph: &str, label: &'static str) -> Button {
        let p = self.palette;
        Button::new(id).ghost().cursor_pointer().flex_none().size(px(28.)).p(px(0.)).rounded(px(7.))
            .border_1().border_color(p.line).text_color(p.muted)
            .accessibility_label(tr(label))
            .child(path_icon(13, glyph).size(px(13.)))
    }

    fn link_emojis(&self, sas: &[String], size: f32, gap: f32) -> gpui::Stateful<gpui::Div> {
        div()
            .id("link-sas")
            .role(Role::Image)
            .aria_label(trf("Link emojis: {emojis}", &[("emojis", &sas.join(" "))]))
            .flex()
            .flex_none()
            .gap(px(gap))
            .text_size(px(size))
            .line_height(px(size))
            .children(sas.iter().map(|emoji| div().child(emoji.clone())))
    }

    fn link_avatar(&self, name: &str, size: f32) -> gpui::Div {
        let t = tones(&self.palette);
        div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.track)
            .text_color(self.palette.ink)
            .text_size(px(if size > 20. { 12. } else { 11. }))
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
            let request_id = request.id.clone();
            cx.listener(move |app, _: &gpui::ClickEvent, _, _| app.answer_link(&session_id, accept, &request_id))
        };
        div().flex().flex_col().gap(px(12.)).p(px(2.))
            .child(self.link_who(&request.name))
            .child(self.link_emojis(&request.sas, 22., 10.))
            .child(div().flex().gap(px(8.))
                .child(self.link_button("link-decline", tr("Decline"))
                    .flex_1().h(px(34.))
                    .when_some(self.dock_motion.link.invite_focus.as_ref(), |button, focus| self.link_first_button(button, focus, window))
                    .on_click(answer(false)))
                .child(self.link_go_button("link-accept", tr("Accept"), false, false, false, cx)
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
        let now = now_ms();
        let left = expires_at - now;
        let live = left > 0.;
        if !live && self.store.settings.as_ref().and_then(|s| s.link_relay.as_ref()).is_none() {
            return self.link_relay_prompt(cx);
        }
        let code = pretty(code);
        let line = relay.map(|relay| format!("{code} {relay}"));
        let full = line.clone().unwrap_or_else(|| code.clone());
        let copied = matches!(&ui.copied, Some((None, _)));
        let label = tr(if !live { "New code" } else if copied { "Copied" } else { "Copy invite" });
        let session_id = id.to_owned();
        let cancel_id = session_id.clone();
        let span = ui.invite_span.map_or(600_000., |(_, span)| span);
        let fraction = (left / span).clamp(0., 1.) as f32;
        div().flex().flex_col().gap(px(8.))
            .child(div().flex().items_center().gap(px(10.)).px(px(2.)).pt(px(2.))
                .child(self.link_code_text(if live { &code } else { "···-···" }, if live { p.ink } else { p.faint }, window)
                    .id("link-code").aria_label(if live { trf("Code {code}", &[("code", &code)]) } else { tr("No code").into() }))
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
                    .child(if live { mmss(expires_at, now) } else { tr("Expired").into() }))
                .child(self.link_button("link-cancel", tr("Cancel")).on_click(cx.listener(move |app, _, window, cx| {
                    app.link_send(ClientMessage::LinkClose { session_id: cancel_id.clone() }, true, window, cx);
                }))))
            .into_any_element()
    }

    // Web `.lk-btn.go`, and its busy, linked and disabled looks for the stateful Link button.
    fn link_go_button(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, busy: bool, ok: bool, disabled: bool, cx: &Context<Self>) -> Button {
        self.link_go_sized(id, label, busy, ok, disabled, px(UI), cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn link_go_sized(&self, id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, busy: bool, ok: bool, disabled: bool, size: Pixels, cx: &Context<Self>) -> Button {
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
            .text_color(fg)
            .font_weight(if busy { FontWeight::NORMAL } else { FontWeight::SEMIBOLD })
            .when(disabled && !busy && !ok, |button| button.opacity(0.45))
            .child(div().text_size(size).child(label.into()))
    }

    fn link_who(&self, name: &str) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(self.link_avatar(name, 20.))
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
                .child(self.link_go_button("link-invite", tr("Invite someone"), false, false, false, cx).w_full().h(px(34.))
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
                    // Room for the Link button over the field's end, whose pt-BR label is wider.
                    let action = if crate::i18n::pt_br() { 92. } else { 65. };
                    self.link_input(code, tr("Invite"), tr("Paste an invite"), UI, 38., !text.is_empty(),
                        locked, if has_action { action } else { 9. }, failed, window, cx)
                };
                field.left(px(shift)).when(has_action, |field| field.child(
                    div().absolute().right(px(3.)).top(px(3.))
                        .child(self.link_go_button("link-join", tr("Link"), false, false, parse_invite(&text).is_none(), cx)
                            .on_click(cx.listener(|app, _, _, cx| app.link_join(cx)))),
                ))
            }))
            .when(failed, |view| view.child(div().id("link-error").role(Role::Alert).mt(px(-4.)).ml(px(2.))
                .text_size(px(META)).text_color(p.red).child(error.unwrap_or(tr(FAIL)).to_owned())))
            .when_some(sas, |view, sas| view.child(div().my(px(2.)).flex().justify_center().child(self.link_emojis(sas, 18., 8.))))
            .when(locked, |view| view.child(self.link_go_button(
                "link-join-status", tr(if hold { "✓ Linked" } else { "Waiting for approval" }), busy, hold, true, cx,
            ).disabled(true).w_full().h(px(34.))))
            .when(busy, |view| view.child(div().flex().justify_end().child(
                self.link_button("link-join-cancel", tr("Cancel"))
                    .when_some(ui.cancel_focus.as_ref(), |button, focus| self.link_first_button(button, focus, window))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.link_send(ClientMessage::LinkClose { session_id: cancel.clone() }, false, window, cx);
                    })),
            )))
            .into_any_element()
    }

    // The linked view: a chat in the popover, or the same chat with a side rail when expanded.
    #[allow(clippy::too_many_arguments)]
    fn link_chat(
        &self,
        id: &str,
        peer: &LinkPeer,
        sas: &[String],
        feed: &[LinkFeedItem],
        agent: &LinkAgentMode,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let expanded = self.dock_motion.link.expanded;
        let pad = if expanded { 24. } else { 14. };
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.link_header(peer, sas, expanded, cx))
            .child(self.link_feed(id, peer, feed, expanded, pad, window, cx))
            .children(self.link_held_bar(id, feed, pad, cx))
            .child(self.link_composer(peer, pad, window, cx))
            .child(self.link_footer(id, agent, pad, cx));
        if !expanded {
            return main.into_any_element();
        }
        div()
            .size_full()
            .flex()
            .child(main.border_r_1().border_color(p.line))
            .child(self.link_rail(id, peer, feed, window, cx))
            .into_any_element()
    }

    // Web `.lk-held`: with two or more held notes, one bar above the composer forwards them all.
    fn link_held_bar(&self, id: &str, feed: &[LinkFeedItem], pad: f32, cx: &Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        // Newest first, as the server keeps the feed; the server forwards only ids still held.
        let held: Vec<String> = feed.iter()
            .filter(|item| item.kind != LinkFeedItemKind::Secret && item.held.is_some() && !ui.sent_to.contains(&item.id))
            .map(|item| item.id.clone()).collect();
        if held.len() < 2 {
            return None;
        }
        let session = id.to_owned();
        let count = held.len();
        let ids: Vec<String> = held.into_iter().take(FORWARD_MAX).collect();
        Some(div().id("link-held").role(Role::Status).flex_none().flex().items_center().justify_between().gap(px(10.))
            .px(px(pad)).py(px(6.)).border_t_1().border_color(p.line)
            .bg(p.appearance.color("--surface2").unwrap_or(p.surface))
            .text_size(self.fs(META)).text_color(p.muted)
            .child(div().font_features(tnum()).child(trf("{n} notes waiting", &[("n", &count)])))
            .child(self.link_small("link-forward-all", tr("Send all to my agent"))
                .on_click(cx.listener(move |app, _, _, cx| app.forward_link_notes(&session, ids.clone(), cx)))))
    }

    fn link_header(&self, peer: &LinkPeer, sas: &[String], expanded: bool, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let t = tones(&p);
        let dot = div().flex_none().size(px(7.)).rounded_full();
        let dot = match peer.state {
            LinkPeerState::Offline => dot.border(px(1.5)).border_color(p.faint),
            LinkPeerState::Working => dot.bg(p.amber),
            LinkPeerState::Waiting => dot.bg(p.red),
            _ => dot.bg(t.green),
        };
        let state = match peer.state {
            LinkPeerState::Offline => local_time::clock(peer.last_seen).map_or_else(|| tr("Offline").into(), |time| trf("Offline since {time}", &[("time", &time)])),
            _ => state_label(&peer.state).to_owned(),
        };
        // Web `.lk-hd-l`: state, then "· title" and "· branch", then the same-repo tag.
        let line = div().flex().items_center().gap(px(5.)).min_w_0().whitespace_nowrap().text_size(self.fs(META)).text_color(p.muted)
            .child(dot)
            .child(div().flex_none().child(state))
            .when(!peer.title.is_empty(), |line| line.child(div().min_w_0().truncate().child(format!("· {}", peer.title))))
            .when_some(peer.branch.clone().filter(|_| peer.same_repo), |line, branch| line.child(
                div().flex_shrink_1().min_w_0().max_w(relative(0.4)).truncate().flex().gap(px(4.))
                    .child("·").child(div().min_w_0().truncate().font_family(CODE_FONT).child(branch))))
            .when(peer.same_repo, |line| line.child(div().flex_none().px(px(6.)).rounded(px(5.)).bg(p.amber_bg)
                .text_color(p.amber).text_size(self.fs(CAPTION)).line_height(self.fs(CAPTION) * 1.6).child(tr("same repo"))));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(if expanded { 20. } else { 14. }))
            .pr(px(if expanded { 16. } else { 12. }))
            .py(px(if expanded { 12. } else { 10. }))
            .border_b_1()
            .border_color(p.line)
            .child(self.link_avatar(&peer.name, 28.))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_size(self.fs(BODY)).line_height(self.fs(BODY) * 1.3).child(peer.name.clone()))
                .child(line))
            .child(self.link_emojis(sas, 14., 3.))
            .child(if expanded {
                self.link_icon_button("link-collapse", COLLAPSE_GLYPH, "Back to the popover")
                    .on_click(cx.listener(|app, _, window, cx| app.set_link_expanded(false, window, cx)))
            } else {
                self.link_icon_button("link-expand", EXPAND_GLYPH, "Expand the chat")
                    .on_click(cx.listener(|app, _, window, cx| app.set_link_expanded(true, window, cx)))
            })
            .when(expanded, |row| row.child(self.link_icon_button("link-close", CLOSE_GLYPH, "Close")
                .on_click(cx.listener(|app, _, window, cx| app.close_chrome_menu(window, cx)))))
    }

    #[allow(clippy::too_many_arguments)]
    fn link_feed(&self, id: &str, peer: &LinkPeer, feed: &[LinkFeedItem], wide: bool, pad: f32, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let now = now_ms();
        // A scroll to a message waits one frame for the feed's first layout.
        let target = if ui.feed_scroll.bounds_for_item(0).is_some() {
            ui.scroll_to.borrow_mut().take()
        } else {
            if ui.scroll_to.borrow().is_some() { window.request_animation_frame(); }
            None
        };
        // Child 0 is the spacer that keeps a short chat at the bottom.
        let mut rows: Vec<AnyElement> = vec![div().flex_1().into_any_element()];
        let mut previous: Option<f64> = None;
        for item in feed.iter().rev() {
            if previous.is_none_or(|at| !local_time::same_day(at, item.at))
                && let Some(day) = local_time::day_label(item.at, now)
            {
                rows.push(div().flex_none().w_full().flex().justify_center().pt(px(4.))
                    .text_size(self.fs(CAPTION)).line_height(self.fs(CAPTION) * 1.4).text_color(p.faint).child(day).into_any_element());
            }
            previous = Some(item.at);
            if target.as_deref() == Some(item.id.as_str()) {
                ui.feed_scroll.scroll_to_top_of_item(rows.len());
            }
            rows.push(self.link_row(id, peer, item, wide, now, window, cx));
        }
        let scroll = ui.feed_scroll.clone();
        let (pin_scroll, last_max, pin) = (ui.feed_scroll.clone(), ui.feed_max.clone(), !ui.away && target.is_none());
        rows.push(gpui::canvas(move |_, window, _| {
            let max = pin_scroll.max_offset().y;
            if last_max.replace(max) != max && pin {
                pin_scroll.scroll_to_bottom();
                window.refresh();
            }
        }, |_, _, _, _| {}).absolute().size_0().into_any_element());
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("link-feed")
                    .role(Role::Log)
                    .aria_label(trf("Chat with {name}", &[("name", &peer.name)]))
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(pad))
                    .py(px(if wide { 16. } else { 12. }))
                    .overflow_y_scroll()
                    .track_scroll(&ui.feed_scroll)
                    .on_scroll(cx.listener(move |_, _, window, cx| {
                        let scroll = scroll.clone();
                        cx.defer_in(window, move |app, _, cx| {
                            let away = scroll.max_offset().y + scroll.offset().y > px(AWAY);
                            let ui = &mut app.dock_motion.link;
                            if ui.away != away || (!away && ui.jump) {
                                ui.away = away;
                                if !away { ui.jump = false; }
                                cx.notify();
                            }
                        });
                    }))
                    .children(rows),
            )
            .when(ui.jump, |area| area.child(
                div().absolute().bottom(px(10.)).left_0().right_0().flex().justify_center().child(
                    // Web `.lk-jump`: a surface pill with a line ring.
                    Button::new("link-jump").ghost().cursor_pointer().h(px(28.)).rounded_full().px(px(12.))
                        .bg(p.surface).border_1().border_color(p.line2).shadow_md().text_color(p.ink)
                        .child(div().text_size(self.fs(META)).child(tr("Jump to latest")))
                        .on_click(cx.listener(|app, _, _, cx| {
                            let ui = &mut app.dock_motion.link;
                            ui.feed_scroll.scroll_to_bottom();
                            ui.jump = false;
                            ui.away = false;
                            cx.notify();
                        })),
                ),
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn link_row(&self, session: &str, peer: &LinkPeer, item: &LinkFeedItem, wide: bool, now: f64, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let t = tones(&p);
        let ui = &self.dock_motion.link;
        let time = local_time::clock(item.at).unwrap_or_default();
        if is_event(item) {
            return div().flex_none().w_full().flex().justify_center()
                .child(div().max_w(relative(0.85)).text_center().text_size(self.fs(CAPTION)).line_height(self.fs(CAPTION) * 1.4)
                    .text_color(p.faint).child(format!("{} · {time}", item.text)))
                .into_any_element();
        }
        let mine = item.from == LinkFeedItemFrom::Me;
        let agent = item.author == LinkFeedItemAuthor::Agent;
        let secret = item.kind == LinkFeedItemKind::Secret;
        let width = relative(if wide { 0.68 } else { 0.82 });
        let side = |bubble: gpui::Div| div().flex_none().w_full().flex().when(mine, |row| row.justify_end()).child(bubble);
        let caption = self.fs(CAPTION);
        let ui_text = self.fs(UI);
        let fresh = ui.wash.contains(&item.id);
        // Web `.lk-b`: 7/11/6 padding, 12px corners with a 4px tail corner, an amber ring while new.
        let bubble = || div().min_w_0().max_w(width).pt(px(7.)).px(px(11.)).pb(px(6.)).rounded(px(12.))
            .text_size(ui_text).line_height(ui_text * 1.45).text_color(p.ink)
            .border_1().border_color(if fresh { p.amber_line } else { p.line.opacity(0.) })
            .when(mine, |bubble| bubble.rounded_br(px(4.)).bg(t.green_t))
            .when(!mine, |bubble| bubble.rounded_bl(px(4.)).bg(p.soft));
        let by = |label: String, color: Hsla| div().flex().items_center().gap(px(6.)).mb(px(1.)).text_size(caption)
            .font_weight(FontWeight::SEMIBOLD).text_color(color).child(label);
        let stamp = || div().mt(px(2.)).text_size(caption).text_color(p.faint).font_features(tnum()).child(time.clone());
        let secret_name = |color: Hsla| div().flex().items_center().gap(px(6.)).min_w_0()
            .child(self.link_lock_icon(color))
            .child(div().min_w_0().truncate().font_family(CODE_FONT).text_size(self.fs(META)).child(item.name.clone().unwrap_or_else(|| tr("Secret").into())));
        if item.draft.is_some() {
            let item_id = item.id.clone();
            let send_id = item.id.clone();
            let session_send = session.to_owned();
            let session_drop = session.to_owned();
            return side(bubble().bg(p.surface).border_color(t.coral_soft)
                .child(by(tr(if secret { "Draft secret from your agent" } else { "Draft from your agent" }).into(), p.amber))
                .child(if secret { secret_name(p.amber) } else { div().child(item.text.clone()) })
                .child(div().flex().justify_end().gap(px(6.)).mt(px(7.))
                    .child(self.link_small(SharedString::from(format!("link-draft-drop-{item_id}")), tr("Discard"))
                        .on_click(cx.listener(move |app, _, _, cx| app.link_draft(&session_drop, &item_id, false, cx))))
                    .child(self.link_small_go(SharedString::from(format!("link-draft-send-{send_id}")), tr("Send"), false, false, cx)
                        .on_click(cx.listener(move |app, _, _, cx| app.link_draft(&session_send, &send_id, true, cx))))))
                .into_any_element();
        }
        if secret && mine {
            return side(bubble().flex().flex_col().gap(px(1.))
                .child(secret_name(p.amber))
                .child(div().text_size(caption).text_color(p.faint).font_features(tnum()).child(format!("{} · {time}", tr("secret")))))
                .into_any_element();
        }
        if secret {
            let who = if agent { trf("{name}'s agent", &[("name", &peer.name)]) } else { peer.name.clone() };
            return side(self.link_secret_bubble(session, item, bubble().w(px(280.)).child(by(who, p.muted)), now, window, cx)
                .child(stamp())).into_any_element();
        }
        let who = match (mine, agent) {
            (true, true) => tr("Your agent").to_owned(),
            (true, false) => tr("You").to_owned(),
            (false, true) => trf("{name}'s agent", &[("name", &peer.name)]),
            (false, false) => peer.name.clone(),
        };
        let tag = match item.kind {
            LinkFeedItemKind::Waiting => Some(if mine { trf("Waiting on {name}", &[("name", &peer.name)]) } else { tr("Waiting on you").into() }),
            LinkFeedItemKind::Tests => Some(tr("Tests").into()),
            _ => None,
        };
        let sent = ui.sent_to.contains(&item.id);
        let is_held = !mine && item.held.is_some() && !sent;
        let offline = peer.state == LinkPeerState::Offline && !mine;
        let item_id = item.id.clone();
        let session_id = session.to_owned();
        let (tag_bg, tag_fg) = if item.kind == LinkFeedItemKind::Waiting {
            (p.appearance.color("--redT").unwrap_or(p.soft), p.red)
        } else {
            (p.amber_bg, p.amber)
        };
        let bubble = bubble()
            .child(by(who, if agent { t.green } else { p.muted })
                .children(tag.map(|tag| div().px(px(6.)).rounded(px(5.)).bg(tag_bg).text_color(tag_fg)
                    .font_weight(FontWeight::NORMAL).line_height(caption * 1.6).child(tag))))
            .child(div().whitespace_normal().text_color(if offline { p.muted } else { p.ink }).child(item.text.clone()))
            .child(stamp())
            .when(sent, |bubble| bubble.child(div().mt(px(6.)).text_size(self.fs(META)).text_color(t.green).child(tr("Sent to your agent"))))
            .when(is_held, |bubble| bubble.child(div().flex().flex_wrap().gap(px(6.)).mt(px(7.))
                .child(self.link_small(SharedString::from(format!("link-forward-{item_id}")), tr("Send to my agent"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.request(ClientMessage::LinkForward { session_id: session_id.clone(), item_id: item_id.clone() }) {
                            app.dock_motion.link.sent_to.insert(item_id.clone());
                            cx.notify();
                        }
                    })))));
        side(bubble).into_any_element()
    }

    // Web `SecretBubble`: name and time left, the value masked until Show, then Copy, Show and Add to .env.
    fn link_secret_bubble(&self, session: &str, item: &LinkFeedItem, bubble: gpui::Div, now: f64, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let live = live_secret(item, now) && !ui.gone.contains(&item.id);
        let meta = self.fs(META);
        let value = ui.values.get(&item.id).filter(|_| live && self.store.connected());
        bubble
            .child(div().flex().items_center().gap(px(7.)).min_w_0().text_size(meta)
                .child(self.link_lock_icon(if live { p.amber } else { p.faint }))
                .child(div().flex_1().min_w_0().truncate().font_family(CODE_FONT).text_color(if live { p.ink } else { p.faint })
                    .child(item.name.clone().unwrap_or_else(|| tr("Secret").into())))
                .child(div().flex_none().text_color(p.muted).font_features(tnum())
                    .child(if live { trf("{time} left", &[("time", &mmss(item.expires_at.unwrap_or_default(), now))]) } else { tr("Expired").into() })))
            .when(live, |bubble| bubble
                .child(div().mt(px(6.)).mb(px(9.)).font_family(CODE_FONT).text_size(meta).line_height(meta * 1.5)
                    .text_color(if value.is_some() { p.ink } else { p.muted }).whitespace_normal()
                    .child(value.cloned().unwrap_or_else(|| "•".repeat(16))))
                .child(self.link_secret_controls(session, item, false, window, cx)))
    }

    fn link_lock_tile(&self) -> gpui::Div {
        let p = self.palette;
        div().flex_none().size(px(24.)).rounded(px(6.)).bg(p.surface).border_1().border_color(p.line)
            .flex().items_center().justify_center()
            .child(self.link_lock_icon(p.amber))
    }

    // Copy, Show and Add to .env under a received secret's value, or the .env flow in their place.
    fn link_secret_controls(&self, session: &str, item: &LinkFeedItem, rail: bool, window: &Window, cx: &Context<Self>) -> gpui::Div {
        if let Some(flow) = self.link_env_flow(item, rail, window, cx) {
            return flow;
        }
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let copied = ui.copied.as_ref().is_some_and(|(id, _)| id.as_ref() == Some(&item.id));
        let shown = ui.values.contains_key(&item.id);
        let key = |what: &str| SharedString::from(format!("link-{what}-{}-{}", if rail { "rail" } else { "feed" }, item.id));
        let (copy_id, show_id, env_id) = (item.id.clone(), item.id.clone(), item.id.clone());
        let (copy_session, show_session) = (session.to_owned(), session.to_owned());
        let copy = cx.listener(move |app, _, _, cx| app.reveal_link_secret(&copy_session, &copy_id, LinkReveal::Copy, cx));
        let env = cx.listener(move |app, _, window, cx| app.begin_link_env(env_id.clone(), rail, window, cx));
        if rail {
            return div().flex_none().flex().gap(px(4.))
                .child(self.link_tiny(key("copy"), tr(if copied { "Copied" } else { "Copy" }), copied).on_click(copy))
                .child(self.link_tiny(key("env"), ".env", false)
                    .accessibility_label(trf("Add {name} to .env", &[("name", &item.name.as_deref().unwrap_or(tr("the secret")))])).on_click(env));
        }
        div().flex().flex_wrap().gap(px(6.))
            .child(self.link_small_go(key("copy"), tr(if copied { "Copied" } else { "Copy" }), copied, false, cx).min_w(px(68.)).on_click(copy))
            .child(self.link_small(key("show"), tr(if shown { "Hide" } else { "Show" }))
                .when(shown, |button| button.bg(p.hover))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.dock_motion.link.values.remove(&show_id).is_none() {
                        app.reveal_link_secret(&show_session, &show_id, LinkReveal::Show, cx);
                    }
                    cx.notify();
                })))
            .child(self.link_small(key("env"), tr("Add to .env")).on_click(env))
    }

    // Web `EnvFlow`: the path, then the server's answer in place (Replace confirm, refusal, done).
    fn link_env_flow(&self, item: &LinkFeedItem, rail: bool, window: &Window, cx: &Context<Self>) -> Option<gpui::Div> {
        let p = self.palette;
        let t = tones(&p);
        let ui = &self.dock_motion.link;
        let here = if ui.expanded { ui.env_rail == rail } else { !rail };
        if !here || ui.env_item.as_ref() != Some(&item.id) {
            return None;
        }
        let meta = self.fs(META);
        let key = |what: &str| SharedString::from(format!("link-{what}-{}-{}", if rail { "rail" } else { "feed" }, item.id));
        let note = ui.env_note.as_ref().filter(|(id, _, _)| *id == item.id);
        if let Some((_, true, message)) = note {
            return Some(div().child(div().id(key("env-done")).role(Role::Status).mt(px(2.)).text_size(meta).line_height(meta * 1.4)
                .text_color(t.green).child(message.clone())));
        }
        if let Some((_, path, message)) = ui.env_confirm.as_ref().filter(|(id, _, _)| *id == item.id) {
            let path = path.clone();
            return Some(div().child(div().id(key("env-confirm")).role(Role::Group).aria_label(tr("Replace"))
                .flex().flex_col().gap(px(7.)).mt(px(2.)).px(px(10.)).py(px(8.)).rounded(px(8.))
                .bg(p.amber_bg).border_1().border_color(p.amber_line)
                .child(div().text_size(meta).line_height(meta * 1.4).text_color(p.ink).whitespace_normal().child(message.clone()))
                .child(div().flex().justify_end().gap(px(6.))
                    .child(self.link_small(key("env-keep"), tr("Cancel")).on_click(cx.listener(|app, _, _, cx| {
                        app.dock_motion.link.env_confirm = None;
                        app.cancel_link_env(cx);
                    })))
                    .child(self.link_small_go(key("env-replace"), tr("Replace"), false, ui.env_pending, cx)
                        .on_click(cx.listener(move |app, _, _, cx| app.replace_link_env(path.clone(), cx)))))));
        }
        let input = ui.env_path.as_ref()?;
        let refused = note.map(|(_, _, message)| message.clone());
        Some(div().flex().flex_col().gap(px(6.)).mt(px(2.))
            .child(self.link_input(input, tr(".env file"), "", META, 30., true, false, 8., refused.is_some(), window, cx))
            .children(refused.map(|message| div().id(key("env-error")).role(Role::Alert).text_size(meta).line_height(meta * 1.4)
                .text_color(p.red).whitespace_normal().child(message)))
            .child(div().flex().justify_end().gap(px(6.))
                .child(self.link_small(key("env-cancel"), tr("Cancel")).on_click(cx.listener(|app, _, _, cx| { app.cancel_link_env(cx); })))
                .child(self.link_small_go(key("env-save"), tr("Save"), false, ui.env_pending || input.read(cx).value().trim().is_empty(), cx)
                    .on_click(cx.listener(|app, _, _, cx| app.save_link_env(false, cx))))))
    }

    fn link_footer(&self, id: &str, agent: &LinkAgentMode, pad: f32, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let current = ui.pending_agent.as_ref().unwrap_or(agent);
        let segments = AGENT_MODES.iter().enumerate().map(|(index, (mode, label, tip))| {
            let on = mode == current;
            let mode = mode.clone();
            let session_id = id.to_owned();
            // Web `.lk-tip`: above its option, left-aligned for the first, centred for the middle, right-aligned for the last.
            let tip = ui.agent_hover.filter(|(hovered, at)| *hovered == index && at.elapsed() >= TIP_DELAY).map(|_| {
                let card = div().id("link-agent-tip").role(Role::Tooltip).flex_none().w(px(240.)).px(px(10.)).py(px(7.))
                    .rounded(px(8.)).bg(p.surface).border_1().border_color(p.line).shadow_md()
                    .text_size(self.fs(META)).line_height(self.fs(META) * 1.4).text_color(p.ink)
                    .whitespace_normal().child(tr(tip));
                div().absolute().bottom(px(32.)).left_0().right_0().flex()
                    .map(|row| match index { 0 => row.justify_start(), 1 => row.justify_center(), _ => row.justify_end() })
                    .child(card)
            });
            div()
                .id(("link-agent", index))
                .relative()
                .role(Role::RadioButton)
                .aria_label(tr(label))
                .aria_toggled(if on { gpui::accesskit::Toggled::True } else { gpui::accesskit::Toggled::False })
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .h(px(24.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(self.fs(META))
                .whitespace_nowrap()
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |segment| segment.bg(p.surface).border_1().border_color(p.line2))
                .when(!on, |segment| segment.border_1().border_color(p.line.opacity(0.)).hover(|style| style.text_color(p.ink)))
                .focus_visible(|style| style.shadow(vec![super::coral_halo(p)]))
                .child(tr(label))
                .children(tip)
                .on_hover(cx.listener(move |app, hovered: &bool, window, cx| {
                    let ui = &mut app.dock_motion.link;
                    if *hovered {
                        ui.agent_hover = Some((index, Instant::now()));
                        cx.spawn_in(window, async move |desktop, cx| {
                            cx.background_executor().timer(TIP_DELAY).await;
                            let _ = desktop.update(cx, |_, cx| cx.notify());
                        }).detach();
                    } else if ui.agent_hover.is_some_and(|(hovered, _)| hovered == index) {
                        ui.agent_hover = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if on {
                        app.dock_motion.link.agent_hover = None;
                        cx.notify();
                    } else {
                        app.set_link_agent(&session_id, mode.clone(), cx);
                    }
                }))
        });
        let session = id.to_owned();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(pad))
            .py(px(8.))
            .border_t_1()
            .border_color(p.line)
            .text_size(self.fs(META))
            .text_color(p.muted)
            .child(div().flex().items_center().gap(px(8.)).whitespace_nowrap()
                .child(tr("Your agent"))
                .child(div().id("link-agent").role(Role::RadioGroup).aria_label(tr("Your agent")).flex().p(px(2.)).rounded(px(8.))
                    .bg(p.soft).border_1().border_color(p.line).children(segments)))
            .child(div().flex_1())
            .child(self.link_small("link-unlink", tr("Unlink")).on_click(cx.listener(move |app, _, window, cx| {
                app.link_send(ClientMessage::LinkClose { session_id: session.clone() }, true, window, cx)
            })))
    }

    fn link_rail(&self, id: &str, peer: &LinkPeer, feed: &[LinkFeedItem], window: &Window, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        let now = now_ms();
        let ui = &self.dock_motion.link;
        let caption = self.fs(CAPTION);
        let heading = |label: &'static str, count: Option<usize>| {
            div().flex().justify_between().mb(px(8.)).text_size(caption).font_weight(FontWeight::SEMIBOLD).text_color(p.faint)
                .child(tr(label).to_uppercase())
                .children(count.map(|count| div().font_features(tnum()).child(count.to_string())))
        };
        let file = |path: &str, dot: bool| div().flex().items_center().gap(px(7.)).py(px(2.)).min_w_0()
            .when(dot, |row| row.child(div().flex_none().size(px(6.)).rounded_full().bg(p.amber)))
            .child(div().min_w_0().truncate().font_family(CODE_FONT).text_size(caption)
                .text_color(if dot { p.muted } else { p.faint }).child(path.to_owned()));
        // Web `.lk-rs`: key tile, name and line, then its actions; the .env flow wraps under the row.
        let secret_row = |item: &LinkFeedItem, line: String, actions: Option<gpui::Div>| {
            div().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(8.)).rounded(px(10.)).bg(p.soft)
                .child(self.link_lock_tile())
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().truncate().font_family(CODE_FONT).font_weight(FontWeight::SEMIBOLD).text_size(self.fs(META)).text_color(p.ink)
                        .child(item.name.clone().unwrap_or_else(|| tr("Secret").into())))
                    .child(div().text_size(caption).text_color(p.faint).font_features(tnum()).whitespace_nowrap().child(line)))
                .children(actions)
        };
        let live: Vec<&LinkFeedItem> = feed.iter().filter(|item| live_secret(item, now) && item.draft.is_none() && !ui.gone.contains(&item.id)).collect();
        let sent: Vec<&LinkFeedItem> = feed.iter()
            .filter(|item| item.kind == LinkFeedItemKind::Secret && item.from == LinkFeedItemFrom::Me && item.draft.is_none())
            .take(SENT_SHOWN).collect();
        let overlap: HashSet<&str> = peer.overlap.iter().map(String::as_str).collect();
        let theirs: Vec<&str> = if peer.same_repo {
            peer.files.iter().map(String::as_str).filter(|file| !overlap.contains(file)).collect()
        } else {
            Vec::new()
        };
        let shown = if ui.theirs_open { theirs.len() } else { THEIRS_SHOWN };
        div()
            .id("link-rail")
            .w(px(RAIL_WIDTH))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(22.))
            .bg(p.appearance.color("--surface2").unwrap_or(p.surface))
            .text_size(self.fs(META))
            .text_color(p.muted)
            .when(live.len() + sent.len() > 0, |rail| rail.child(div().flex().flex_col().gap(px(6.))
                .child(heading("Live secrets", None).mb(px(2.)))
                .children(live.iter().map(|item| {
                    let flow = self.link_env_flow(item, true, window, cx);
                    let line = trf("from {name} · {time} left", &[("name", &peer.name), ("time", &mmss(item.expires_at.unwrap_or_default(), now))]);
                    let actions = flow.is_none().then(|| self.link_secret_controls(id, item, true, window, cx));
                    secret_row(item, line, actions).children(flow.map(|flow| div().w_full().child(flow)))
                }))
                .children(sent.iter().map(|item| secret_row(item, trf("sent · {time}", &[("time", &local_time::clock(item.at).unwrap_or_default())]), None)))))
            .when(peer.same_repo && !peer.overlap.is_empty(), |rail| rail.child(div().flex().flex_col()
                .child(heading("You both changed", Some(peer.overlap.len())))
                .children(peer.overlap.iter().map(|path| file(path, true)))))
            .when(!theirs.is_empty(), |rail| rail.child(div().flex().flex_col()
                .child(heading("Their changes", Some(theirs.len())))
                .children(theirs.iter().take(shown).map(|path| file(path, false)))
                .when(theirs.len() > THEIRS_SHOWN, |list| list.child(
                    div().id("link-theirs").role(Role::Button).aria_expanded(ui.theirs_open).cursor_pointer()
                        .self_start().h(px(24.)).mt(px(2.)).mx(px(-6.)).px(px(6.)).rounded(px(6.)).flex().items_center()
                        .text_size(caption).text_color(p.muted)
                        .hover(|style| style.bg(p.soft).text_color(p.ink))
                        .child(if ui.theirs_open { tr("Show less").to_owned() } else { trf("+{n} more", &[("n", &(theirs.len() - THEIRS_SHOWN))]) })
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.dock_motion.link.theirs_open = !app.dock_motion.link.theirs_open;
                            cx.notify();
                        })),
                ))))
    }

    fn link_lock_icon(&self, color: Hsla) -> gpui_component::Icon {
        path_icon(12, "M3.6 5.2h4.8a1.3 1.3 0 0 1 1.3 1.3v2.7a1.3 1.3 0 0 1-1.3 1.3H3.6a1.3 1.3 0 0 1-1.3-1.3V6.5a1.3 1.3 0 0 1 1.3-1.3zM3.9 5.2V3.9a2.1 2.1 0 0 1 4.2 0v1.3")
            .size(px(12.)).text_color(color)
    }

    fn flip_link_lock(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.dock_motion.link;
        ui.lock = on;
        ui.secret_error = None;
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
                        app.dock_motion.link.secret_error = None;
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
                match event {
                    InputEvent::PressEnter { .. } => app.send_link_secret(window, cx),
                    InputEvent::Change => app.dock_motion.link.secret_error = None,
                    _ => {}
                }
                cx.notify();
            }));
            ui.secret_name = Some(name);
            ui.secret_value = Some(value);
        }
        if on {
            if let Some(input) = &ui.secret_name {
                input.update(cx, |input, cx| input.focus(window, cx));
            }
        } else if let Some(note) = &ui.note {
            note.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    // The composer keeps what was typed until the server says the secret went out.
    fn send_link_secret(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone() else { return };
        let ui = &self.dock_motion.link;
        let (Some(name), Some(value)) = (&ui.secret_name, &ui.secret_value) else { return };
        let name = name.read(cx).value().to_string();
        let value = value.read(cx).value().to_string();
        if ui.lock && !ui.secret_pending && valid_secret(&name, &value)
            && self.request(ClientMessage::LinkSecret { session_id, name, value })
        {
            let ui = &mut self.dock_motion.link;
            ui.secret_pending = true;
            ui.secret_error = None;
            cx.notify();
        }
    }

    fn link_composer(&self, peer: &LinkPeer, pad: f32, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let p = self.palette;
        let t = tones(&p);
        let ui = &self.dock_motion.link;
        let lock = ui.lock;
        let toggle = Button::new("link-lock").ghost().size(px(34.)).p(px(0.)).flex_none().rounded(px(8.))
            .bg(if lock { p.amber_bg } else { p.bg }).border_1()
            .border_color(if lock { p.amber } else { p.line2 }).cursor_pointer()
            .accessibility_label(tr(if lock { "Back to a note" } else { "Send a secret" }))
            .child(self.link_lock_icon(if lock { p.amber } else { p.muted }).size(px(13.)))
            .on_click(cx.listener(move |app, _, window, cx| app.flip_link_lock(!lock, window, cx)));
        // Web `.lk-cmp`: the lock, then a growing note or the name / value / Send row of a secret.
        let frame = div().flex_none().flex().gap(px(8.)).px(px(pad)).py(px(10.)).border_t_1().border_color(p.line).child(toggle);
        if let (true, Some(name), Some(value)) = (lock, &ui.secret_name, &ui.secret_value) {
            let ready = valid_secret(&name.read(cx).value(), &value.read(cx).value()) && !ui.secret_pending;
            let failed = ui.secret_error.is_some();
            return frame.items_start().child(div().flex_1().min_w_0().flex().flex_col().gap(px(6.))
                .child(div().flex().gap(px(6.))
                    .child(self.link_input(name, tr("Secret name"), tr("NAME"), UI, 34., true, false, 9., failed, window, cx).flex_basis(px(0.)).flex_grow(4.).min_w_0())
                    .child(self.link_input(value, tr("Secret value"), tr("Value"), UI, 34., true, false, 9., failed, window, cx).flex_basis(px(0.)).flex_grow(5.).min_w_0())
                    .child(self.link_go_button("link-send-secret", tr("Send"), ui.secret_pending, false, !ready, cx).h(px(34.)).flex_none()
                        .on_click(cx.listener(|app, _, window, cx| app.send_link_secret(window, cx)))))
                .children(ui.secret_error.clone().map(|error| div().id("link-secret-error").role(Role::Alert)
                    .text_size(self.fs(META)).line_height(self.fs(META) * 1.4).text_color(p.red).whitespace_normal().child(error))));
        }
        let Some(note) = ui.note.as_ref() else { return frame };
        let focused = note.focus_handle(cx).contains_focused(window, cx);
        let empty = note.read(cx).value().trim().is_empty();
        let size = self.fs(UI);
        let (send_bg, send_fg) = if empty { (p.soft, p.faint) } else { (t.go, t.on_go) };
        frame.items_end().child(
            // The editor insets its own text 10/8 px, the web textarea's 10/7 padding.
            div().relative().flex_1().min_w_0().min_h(px(34.)).max_h(px(160.)).pr(px(30.))
                .rounded(px(8.)).bg(p.bg).border(px(if focused { 1.5 } else { 1. }))
                .border_color(if focused { t.coral_soft } else { p.line2 })
                .child(Textarea::new(note).appearance(false).p_0().w_full()
                    .text_size(size).line_height(size * 1.45).aria_label(trf("Note to {name}", &[("name", &peer.name)])))
                .child(Button::new("link-send-note").ghost().cursor_pointer().absolute().right(px(3.)).bottom(px(3.))
                    .size(px(26.)).p(px(0.)).rounded(px(6.))
                    .custom(ButtonCustomVariant::new(cx).color(send_bg).foreground(send_fg).hover(if empty { send_bg } else { p.accent }).active(send_bg))
                    .bg(send_bg).text_color(send_fg)
                    .accessibility_label(tr("Send note"))
                    .child(path_icon(12, "M6 10V2M2.5 5.5 6 2l3.5 3.5").size(px(12.)))
                    .on_click(cx.listener(|app, _, window, cx| app.send_link_note(window, cx)))),
        )
    }

    pub(crate) fn current_link_secret(&self, session: &str, item_id: &str) -> Option<&LinkFeedItem> {
        let now = now_ms();
        match self.store.links.get(session).and_then(phase) {
            Some(Phase::Linked { feed, .. }) => feed.iter().find(|item| item.id == item_id && live_secret(item, now)),
            _ => None,
        }
    }

    fn begin_link_env(&mut self, id: String, rail: bool, window: &mut Window, cx: &mut Context<Self>) {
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
            match event {
                InputEvent::PressEnter { .. } => app.save_link_env(false, cx),
                InputEvent::Change => app.dock_motion.link.env_note = None,
                _ => {}
            }
            cx.notify();
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let ui = &mut self.dock_motion.link;
        ui.env_path = Some(input);
        ui.env_item = Some(id);
        ui.env_rail = rail;
        ui.env_events = Some(events);
        ui.env_confirm = None;
        ui.env_note = None;
        cx.notify();
    }

    pub(super) fn cancel_link_env(&mut self, cx: &mut Context<Self>) -> bool {
        let ui = &mut self.dock_motion.link;
        if ui.env_confirm.take().is_some() {
            cx.notify();
            return true;
        }
        if ui.env_item.take().is_none() { return false; }
        ui.env_path = None;
        ui.env_events = None;
        ui.env_note = None;
        cx.notify();
        true
    }

    // The editor stays open until `link-env-result` says the line was written.
    fn save_link_env(&mut self, replace: bool, cx: &mut Context<Self>) {
        let ui = &self.dock_motion.link;
        let (Some(session_id), Some(item_id), Some(input)) = (
            self.store.current.clone(), ui.env_item.clone(), ui.env_path.as_ref(),
        ) else { return };
        let path = input.read(cx).value().trim().to_owned();
        if !ui.env_pending && !path.is_empty() && self.current_link_secret(&session_id, &item_id).is_some() {
            self.send_link_env(session_id, item_id, path, replace, cx);
        }
    }

    fn replace_link_env(&mut self, path: String, cx: &mut Context<Self>) {
        let ui = &self.dock_motion.link;
        let (Some(session_id), Some(item_id)) = (self.store.current.clone(), ui.env_item.clone()) else { return };
        if !ui.env_pending {
            self.send_link_env(session_id, item_id, path, true, cx);
        }
    }

    fn send_link_env(&mut self, session_id: String, item_id: String, path: String, replace: bool, cx: &mut Context<Self>) {
        if self.request(ClientMessage::LinkEnv { session_id, item_id, path, replace: replace.then_some(LiteralBool) }) {
            let ui = &mut self.dock_motion.link;
            ui.env_pending = true;
            ui.env_note = None;
            ui.env_confirm = None;
        }
        cx.notify();
    }
}

pub(super) fn link_menu_icon() -> gpui_component::Icon {
    path_icon(12, LINK_GLYPH)
}
