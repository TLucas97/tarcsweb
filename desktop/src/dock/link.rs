// Session link (web/src/Link.tsx): the title-bar chip, its popover with Invite, Join and the linked view,
// and the session-menu entry. Sizes and colors follow the web `/* Session link */` styles.
use std::{cell::Cell, collections::HashSet, rc::Rc, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _, FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    LineFragment, ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    TextRun, Window, div, point, prelude::FluentBuilder, px,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};
use gpui_kit_assets::IconName;

use super::{ChromeMenu, chrome_icon, path_icon};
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
const FILES_SHOWN: usize = 4;
const HOLD: Duration = Duration::from_millis(1200);
const COPIED: Duration = Duration::from_millis(1400);
const SHAKE_MS: f32 = 280.;
// The web's chrome type roles (--fs-caption, --fs-meta, --fs-ui, --fs-body); --ts only scales the conversation.
const CAPTION: f32 = 12.;
const META: f32 = 13.;
const UI: f32 = 14.;
const BODY: f32 = 15.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Invite,
    Join,
}

#[derive(Default)]
pub(crate) struct LinkUi {
    tab: Tab,
    // The session menu asked for the popover; the chip shows before any link state arrives.
    asked: bool,
    // "✓ Linked" stays on the Join button briefly before the linked view takes over.
    hold: Option<Instant>,
    // Editing the code hides the failure, which lives in server state until the next try.
    cleared: bool,
    shake: Option<Instant>,
    copied: Option<Instant>,
    sent_to: HashSet<String>,
    code: Option<Entity<InputState>>,
    relay: Option<String>,
    relay_save: Option<String>,
    note: Option<Entity<InputState>>,
    first: Option<FocusHandle>,
    tabs: Option<[FocusHandle; 2]>,
    // Where the popover hangs, taken from the chip once per opening as the web's place() does.
    pub(super) anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    tick: Option<Task<()>>,
    _inputs: Vec<Subscription>,
}

enum Phase<'a> {
    Inviting { code: &'a str, relay: Option<&'a str>, expires_at: f64, request: Option<&'a LinkStateCase1Request> },
    Joining { code: &'a str, status: &'a LinkStateErrorStatus, sas: Option<&'a [String]>, error: Option<&'a str> },
    Linked { peer: &'a LinkPeer, sas: &'a [String], feed: &'a [LinkFeedItem] },
}

fn phase(link: &LinkState) -> Option<Phase<'_>> {
    match link {
        LinkState::Case1 { code, relay, expires_at, request, .. } => {
            Some(Phase::Inviting { code, relay: relay.as_deref(), expires_at: *expires_at, request: request.as_ref() })
        }
        LinkState::Error { code, status, sas, error, .. } => {
            Some(Phase::Joining { code, status, sas: sas.as_deref(), error: error.as_deref() })
        }
        LinkState::Case3 { peer, sas, feed, .. } => Some(Phase::Linked { peer, sas, feed }),
        LinkState::Unknown(_) => None,
    }
}

// 0 none, 1 inviting, 2 joining, 3 linked; plus whether a request waits and whether the join failed.
fn shape(link: Option<&LinkState>) -> (u8, bool, bool) {
    match link.and_then(phase) {
        Some(Phase::Inviting { request, .. }) => (1, request.is_some(), false),
        Some(Phase::Joining { status, .. }) => (2, false, *status == LinkStateErrorStatus::Failed),
        Some(Phase::Linked { .. }) => (3, false, false),
        None => (0, false, false),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Chip {
    Idle,
    Wait,
    Req,
    On,
    Off,
}

fn chip_of(link: Option<&LinkState>) -> (Chip, String) {
    match link.and_then(phase) {
        None => (Chip::Idle, "Link".into()),
        Some(Phase::Inviting { request: Some(_), .. }) => (Chip::Req, "1 request".into()),
        Some(Phase::Inviting { .. }) => (Chip::Wait, "Waiting for link".into()),
        Some(Phase::Joining { status, .. }) => {
            (if *status == LinkStateErrorStatus::Failed { Chip::Idle } else { Chip::Wait }, "Link".into())
        }
        Some(Phase::Linked { peer, .. }) => {
            (if peer.state == LinkPeerState::Offline { Chip::Off } else { Chip::On }, peer.name.clone())
        }
    }
}

// The server may send the code with or without its dash.
fn clean(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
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
                if self.dock_motion.menu_open(&ChromeMenu::Link)
                    && self.dock_motion.link.tab == Tab::Invite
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
        let (was, was_request, was_failed) = shape(self.store.links.get(session_id));
        let (now, request, failed) = shape(link.as_ref());
        let open = self.dock_motion.menu_open(&ChromeMenu::Link);
        let reduced = cx.reduce_motion();
        let ui = &mut self.dock_motion.link;
        if now == 3 && was == 2 && open {
            let start = Instant::now();
            ui.hold = Some(start);
            cx.spawn(async move |desktop, cx| {
                cx.background_executor().timer(HOLD).await;
                let _ = desktop.update(cx, |app, cx| {
                    if app.dock_motion.link.hold == Some(start) {
                        app.dock_motion.link.hold = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if now == 2 {
            ui.tab = Tab::Join;
        }
        if request && !was_request {
            ui.tab = Tab::Invite;
        }
        if failed && !was_failed {
            ui.cleared = false;
            ui.shake = (!reduced).then(Instant::now);
        }
        // The link ended while its view was open: nothing is left to show.
        if now == 0 && was == 3 && open {
            self.close_chrome_menu(window, cx);
        }
    }

    // Web keys LinkChip by session, so a typed code, note draft or tab never carries over.
    pub(crate) fn reset_link_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.menu_open(&ChromeMenu::Link) {
            self.close_chrome_menu(window, cx);
        }
        let ui = &mut self.dock_motion.link;
        ui.tab = Tab::Invite;
        ui.asked = false;
        ui.hold = None;
        ui.cleared = false;
        ui.shake = None;
        ui.copied = None;
        ui.relay = None;
        ui.relay_save = None;
        ui.sent_to.clear();
        for input in [ui.code.clone(), ui.note.clone()].into_iter().flatten() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    // The session menu item: opens the popover on that session, starting an invite only when it has no link yet.
    pub(super) fn open_link(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store.links.contains_key(&id) && self.store.settings.as_ref().is_some_and(|s| s.link_relay.is_some()) {
            self.request(ClientMessage::LinkInvite { session_id: id.clone() });
        }
        if !self.is_selected(&id) {
            self.select(id, window, cx);
        }
        self.dock_motion.link.tab = Tab::Invite;
        self.dock_motion.link.asked = true;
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
            self.dock_motion.link.asked = false;
            self.start_link_tick(window, cx);
        }
        self.focus_link_first(window, cx);
        cx.notify();
    }

    // TARCSWEB_GPUI_CAPTURE_LINK=<file.json> applies a local link state to the current session, as the web captures do.
    pub(crate) fn capture_link_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CAPTURE_LINK") else { return };
        let Some(session_id) = self.store.current.clone() else { return };
        let link = std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str::<LinkState>(&text).ok());
        let message = ServerMessage::Link { session_id, link };
        self.observe_link(&message, window, cx);
        self.store.apply_message(message);
        cx.notify();
    }

    pub(crate) fn capture_link_popover(&mut self, join: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_motion.link.tab = if join { Tab::Join } else { Tab::Invite };
        self.dock_motion.link.asked = true;
        self.show_link_popover(window, cx);
    }

    fn toggle_link_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_motion.menu_open(&ChromeMenu::Link) {
            self.close_chrome_menu(window, cx);
        } else {
            self.show_link_popover(window, cx);
        }
    }

    // Web `[data-first]`: Copy or New code on Invite, the code on Join, the note in the linked view.
    fn focus_link_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let linked = self.linked_view();
        let ui = &self.dock_motion.link;
        let first = ui.first.clone();
        let input = if linked {
            ui.note.clone()
        } else if ui.tab == Tab::Join {
            ui.code.clone()
        } else if self.store.settings.as_ref().and_then(|s| s.link_relay.as_ref()).is_none()
            && !matches!(
                self.store.current.as_ref().and_then(|id| self.store.links.get(id)).and_then(phase),
                Some(Phase::Inviting { expires_at, .. }) if expires_at > now_ms()
            )
        {
            Some(self.ensure_link_relay_input(window, cx))
        } else {
            None
        };
        match input {
            Some(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            None => {
                if let Some(first) = first {
                    first.focus(window, cx);
                }
            }
        }
    }

    fn linked_view(&self) -> bool {
        let link = self.store.current.as_ref().and_then(|id| self.store.links.get(id));
        matches!(link.and_then(phase), Some(Phase::Linked { .. })) && self.dock_motion.link.hold.is_none()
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
        if ui.first.is_none() {
            ui.first = Some(cx.focus_handle());
            ui.tabs = Some([cx.focus_handle(), cx.focus_handle()]);
        }
        if ui.code.is_none() {
            let code = cx.new(|cx| InputState::new(window, cx));
            let events = cx.subscribe_in(&code, window, |app, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let raw = input.read(cx).value();
                    let value: String = clean(&raw).chars().take(6).collect();
                    if value != raw.as_ref() {
                        let end = value.len();
                        input.update(cx, |input, cx| {
                            input.set_value(value, window, cx);
                            input.set_selected_range(end..end, cx);
                        });
                    }
                    app.dock_motion.link.cleared = true;
                    app.dock_motion.link.relay = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => app.link_join(cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            });
            ui.code = Some(code);
            ui._inputs.push(events);
        }
        if ui.note.is_none() {
            let note = cx.new(|cx| InputState::new(window, cx).validate(|text, _| text.chars().count() <= 2000));
            let events = cx.subscribe_in(&note, window, |app, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = input.read(cx).value().trim().to_owned();
                    let Some(session_id) = app.store.current.clone() else { return };
                    if text.is_empty() {
                        return;
                    }
                    app.request(ClientMessage::LinkNote { session_id, text });
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
                _ => cx.notify(),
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
        let code = self.link_code(cx);
        let locked = matches!(
            self.store.links.get(&session_id).and_then(phase),
            Some(Phase::Joining { status: LinkStateErrorStatus::Connecting | LinkStateErrorStatus::WaitingApproval, .. })
        ) || self.dock_motion.link.hold.is_some();
        if code.len() != 6 || locked {
            return;
        }
        self.dock_motion.link.cleared = false;
        let relay = self.dock_motion.link.relay.clone();
        self.request(ClientMessage::LinkJoin { session_id, code, relay });
        cx.notify();
    }

    pub(super) fn paste_link_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &self.dock_motion.link;
        let Some(input) = ui.code.clone() else { return };
        if ui.tab != Tab::Join || !input.focus_handle(cx).is_focused(window) {
            return;
        }
        let current = self.store.current.as_ref().and_then(|id| self.store.links.get(id)).and_then(phase);
        if ui.hold.is_some() || matches!(
            current,
            Some(Phase::Joining { status: LinkStateErrorStatus::Connecting | LinkStateErrorStatus::WaitingApproval, .. })
        ) {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        let text = text.trim();
        let invite = text.split_once(char::is_whitespace).filter(|(code, _)| {
            let code = code.as_bytes();
            match code {
                [a, b, c, b'-', d, e, f] => [a, b, c, d, e, f].into_iter().all(u8::is_ascii_alphanumeric),
                [_, _, _, _, _, _] => code.iter().all(u8::is_ascii_alphanumeric),
                _ => false,
            }
        });
        let mut code = clean(invite.map_or(text, |(code, _)| code));
        code.truncate(6);
        let end = code.len();
        input.update(cx, |input, cx| {
            input.set_value(code, window, cx);
            input.set_selected_range(end..end, cx);
        });
        self.dock_motion.link.relay = invite.map(|(_, relay)| relay.trim().to_owned());
        self.dock_motion.link.cleared = true;
        cx.stop_propagation();
        cx.notify();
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
        if link.is_none() && !self.dock_motion.link.asked && !self.dock_motion.menu_open(&ChromeMenu::Link) {
            return 0.;
        }
        let (_, label) = chip_of(link);
        37. + label.chars().count().min(20) as f32 * 7.
    }

    pub(super) fn render_link_chip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let id = self.store.current.as_ref()?;
        let link = self.store.links.get(id);
        let open = self.dock_motion.menu_open(&ChromeMenu::Link);
        if link.is_none() && !self.dock_motion.link.asked && !open {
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
        let a11y = format!("Session link: {label}{}", if kind == Chip::Off { ", offline" } else { "" });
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
            Some(Phase::Linked { peer, sas, feed }) if self.dock_motion.link.hold.is_none() => {
                self.link_linked(&id, peer, sas, feed, window, cx)
            }
            phase => self.link_tabs(&id, phase, window, cx),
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

    fn link_acts(&self, children: Vec<AnyElement>) -> gpui::Div {
        div().flex().justify_end().gap(px(8.)).mt(px(10.)).children(children)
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

    fn link_tabs(&self, id: &str, phase: Option<Phase<'_>>, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let tab_button = |tab: Tab, label: &'static str, focus: Option<&FocusHandle>| {
            let selected = ui.tab == tab;
            div()
                .id(label)
                .role(Role::Tab)
                .aria_label(label)
                .when_some(focus, |button, focus| button.track_focus(focus))
                .cursor_pointer()
                .flex_1()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .text_size(px(UI))
                .text_color(if selected { p.ink } else { p.muted })
                .when(selected, |button| button.bg(p.soft).border_1().border_color(p.line2))
                .when(!selected, |button| button.hover(|style| style.text_color(p.ink)))
                .child(label)
                .on_click(cx.listener(move |app, _: &gpui::ClickEvent, window, cx| {
                    app.dock_motion.link.tab = tab;
                    app.focus_link_first(window, cx);
                    cx.notify();
                }))
        };
        let focus = ui.tabs.as_ref();
        let tabs = div()
            .id("link-tabs")
            .role(Role::TabList)
            .aria_label("Link")
            .flex_none()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(9.))
            .bg(p.bg)
            .on_key_down(cx.listener(|app, key: &KeyDownEvent, window, cx| {
                if !matches!(key.keystroke.key.as_str(), "left" | "right") {
                    return;
                }
                cx.stop_propagation();
                let ui = &mut app.dock_motion.link;
                ui.tab = if ui.tab == Tab::Invite { Tab::Join } else { Tab::Invite };
                if let Some(tabs) = &ui.tabs {
                    tabs[usize::from(ui.tab == Tab::Join)].focus(window, cx);
                }
                cx.notify();
            }))
            .child(tab_button(Tab::Invite, "Invite", focus.map(|tabs| &tabs[0])))
            .child(tab_button(Tab::Join, "Join", focus.map(|tabs| &tabs[1])));
        let body = match ui.tab {
            Tab::Invite => self.link_invite(id, phase, window, cx),
            Tab::Join => self.link_join_view(id, phase, window, cx),
        };
        div().flex().flex_col().gap(px(10.)).child(tabs).child(body).into_any_element()
    }

    // The code in mono at 22px with the web's .16em letter spacing, one fixed cell per character.
    fn link_code_text(&self, text: &str, color: Hsla, window: &Window) -> gpui::Div {
        let size = px(22.);
        let cell = text_width(window, "0", CODE_FONT, size, FontWeight::NORMAL) + size * 0.16;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .font_family(CODE_FONT)
            .text_size(size)
            .text_color(color)
            .children(text.chars().map(|c| div().flex_none().w(cell).child(c.to_string())))
    }

    fn link_invite(&self, id: &str, phase: Option<Phase<'_>>, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let t = tones(&p);
        let ui = &self.dock_motion.link;
        let invite = match phase {
            Some(Phase::Inviting { code, relay, expires_at, request }) => Some((code, relay, expires_at, request)),
            _ => None,
        };
        let left = invite.map_or(0., |(_, _, expires_at, _)| (expires_at - now_ms()).max(0.));
        let expired = invite.is_some() && left <= 0.;
        let live = invite.is_some() && !expired;
        if !live && self.store.settings.as_ref().and_then(|s| s.link_relay.as_ref()).is_none() {
            let error = ui.relay_save.as_ref().filter(|_| self.panel_ui.settings_request.is_none())
                .and(self.panel_ui.settings_result.as_ref());
            return div().flex().flex_col().gap(px(8.))
                .children(self.link_relay_field(cx.listener(|app, _, _, cx| {
                    if app.panel_ui.settings_request.is_none() {
                        app.save_link_relay(cx);
                        app.dock_motion.link.relay_save = app.panel_ui.settings_request.clone();
                    }
                }), cx))
                .children(error.map(|error| div().id("link-relay-error").role(Role::Alert).text_color(p.red).text_size(px(META)).child(error.clone())))
                .into_any_element();
        }
        let code = invite.map(|(code, ..)| pretty(code)).unwrap_or_default();
        let session = id.to_owned();
        let copied = ui.copied.is_some_and(|at| at.elapsed() < COPIED);
        let action: AnyElement = if live {
            let text = invite.and_then(|(_, relay, ..)| relay)
                .map_or_else(|| code.clone(), |relay| format!("{code} {relay}"));
            Button::new("link-copy")
                .cursor_pointer()
                .ghost()
                .when_some(ui.first.as_ref(), |button, focus| button.track_focus(focus))
                .w(px(86.))
                .h(px(30.))
                .rounded(px(6.))
                .bg(p.soft)
                .border_1()
                .border_color(p.line2)
                .gap(px(6.))
                .text_size(px(UI))
                .text_color(if copied { t.green } else { p.ink })
                // Web `.lk-code .cpb.done` outranks :hover, so "Copied" stays green under the pointer.
                .when(copied, |button| button.hover(move |style| style.text_color(t.green)))
                .accessibility_label(if copied { "Copied" } else { "Copy invite" })
                .child(chrome_icon(if copied { IconName::Check } else { IconName::Copy }).size(px(12.)))
                .child(if copied { "Copied" } else { "Copy" })
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                    let start = Instant::now();
                    app.dock_motion.link.copied = Some(start);
                    cx.spawn(async move |desktop, cx| {
                        cx.background_executor().timer(COPIED).await;
                        let _ = desktop.update(cx, |app, cx| {
                            if app.dock_motion.link.copied == Some(start) {
                                app.dock_motion.link.copied = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                }))
                .into_any_element()
        } else {
            let session = session.clone();
            self.link_button("link-new-code", "New code")
                .when_some(ui.first.as_ref(), |button, focus| button.track_focus(focus))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.link_send(ClientMessage::LinkInvite { session_id: session.clone() }, false, window, cx)
                }))
                .into_any_element()
        };
        let secs = (left / 1000.).ceil() as u64;
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(50.))
                    .pl(px(13.))
                    .pr(px(7.))
                    .rounded(px(10.))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.line)
                    .child(
                        self.link_code_text(if live { &code } else { "···-···" }, if live { p.ink } else { p.faint }, window)
                            .id("link-code")
                            .aria_label(if live {
                                format!("Code {}", code.chars().map(String::from).collect::<Vec<_>>().join(" "))
                            } else {
                                "No code".into()
                            }),
                    )
                    .child(action),
            )
            .when(invite.is_some(), |view| {
                view.child(
                    div()
                        .mt(px(6.))
                        .ml(px(4.))
                        .text_size(px(META))
                        .text_color(p.muted)
                        .map(|line| {
                            if expired {
                                line.child("Expired")
                            } else {
                                line.flex()
                                    .child("Expires in ")
                                    .child(div().font_features(tnum()).child(format!("{}:{:02}", secs / 60, secs % 60)))
                            }
                        }),
                )
            })
            .map(|view| match invite {
                Some((_, _, _, Some(request))) => {
                    let (decline, accept) = (session.clone(), session.clone());
                    view.child(
                        div()
                            .mt(px(10.))
                            .px(px(11.))
                            .py(px(9.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.amber)
                            .child(self.link_who(&request.name, Some("wants to link"), None))
                            .child(self.link_emojis(&request.sas, 18., 8.).mt(px(10.))),
                    )
                    .child(self.link_acts(vec![
                        self.link_button("link-decline", "Decline")
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.link_send(
                                    ClientMessage::LinkAnswer { session_id: decline.clone(), accept: false },
                                    false,
                                    window,
                                    cx,
                                )
                            }))
                            .into_any_element(),
                        self.link_go_button("link-accept", "Accept", false, false, false)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.link_send(
                                    ClientMessage::LinkAnswer { session_id: accept.clone(), accept: true },
                                    false,
                                    window,
                                    cx,
                                )
                            }))
                            .into_any_element(),
                    ]))
                }
                Some(_) => view.child(self.link_acts(vec![
                    self.link_button("link-cancel", "Cancel")
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.link_send(ClientMessage::LinkClose { session_id: session.clone() }, true, window, cx)
                        }))
                        .into_any_element(),
                ])),
                None => view,
            })
            .into_any_element()
    }

    // Web `.lk-btn.go`, and its busy, linked and disabled looks for the stateful Link button.
    fn link_go_button(&self, id: &'static str, label: &'static str, busy: bool, ok: bool, disabled: bool) -> Button {
        let p = self.palette;
        let t = tones(&p);
        let (bg, fg, ring) = if ok {
            (t.green_t, t.green, Some(t.green_l))
        } else if busy {
            (p.soft, p.muted, Some(p.line2))
        } else {
            (t.go, t.on_go, None)
        };
        Button::new(id)
            .cursor_pointer()
            .ghost()
            .h(px(30.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(bg)
            .when_some(ring, |button, ring| button.border_1().border_color(ring))
            .text_size(px(UI))
            .text_color(fg)
            .font_weight(if busy { FontWeight::NORMAL } else { FontWeight::SEMIBOLD })
            .when(disabled && !busy && !ok, |button| button.opacity(0.45))
            .when(!disabled, |button| button.hover(|style| style.bg(p.accent)))
            .child(label)
    }

    fn link_who(&self, name: &str, note: Option<&'static str>, state: Option<&LinkPeerState>) -> gpui::Div {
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
            .children(note.map(|note| div().flex_none().text_color(p.muted).child(note)))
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

    fn link_join_view(&self, id: &str, phase: Option<Phase<'_>>, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let ui = &self.dock_motion.link;
        let hold = ui.hold.is_some();
        let linked_sas = match (&phase, hold) {
            (Some(Phase::Linked { sas, .. }), true) => Some(*sas),
            _ => None,
        };
        let (status, sas, error, join_code) = match phase {
            Some(Phase::Joining { code, status, sas, error }) => (Some(status), sas, error, code),
            _ => (None, linked_sas, None, ""),
        };
        let failed = status == Some(&LinkStateErrorStatus::Failed) && !ui.cleared;
        let busy = matches!(status, Some(LinkStateErrorStatus::Connecting | LinkStateErrorStatus::WaitingApproval));
        let locked = busy || hold;
        let code = self.link_code(cx);
        // After a reload or a session switch the typed code is gone; the join in progress still shows its code.
        let shown = if busy && code.is_empty() { clean(join_code) } else { code.clone() };
        let focused = ui.code.as_ref().is_some_and(|input| input.focus_handle(cx).is_focused(window));
        let shift = ui.shake.map_or(0., |at| {
            let elapsed = at.elapsed().as_secs_f32() * 1000.;
            if elapsed < SHAKE_MS {
                window.request_animation_frame();
            }
            shake_offset(elapsed)
        });
        let slots = (0..6).map(|index| {
            let current = index == code.len() && !locked && focused;
            div()
                .relative()
                .flex_none()
                .w(px(36.))
                .h(px(44.))
                .when(index == 3, |slot| {
                    slot.ml(px(18.)).child(
                        div().absolute().left(px(-15.)).top(px(21.25)).w(px(9.)).h(px(1.5)).bg(p.faint),
                    )
                })
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(p.bg)
                .map(|slot| {
                    if failed {
                        slot.border_1().border_color(p.red)
                    } else if current {
                        slot.border(px(1.5)).border_color(p.amber)
                    } else {
                        slot.border_1().border_color(p.line2)
                    }
                })
                .font_family(CODE_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(20.))
                .text_color(p.ink)
                .children(shown.chars().nth(index).map(|c| c.to_string()))
        });
        let session = id.to_owned();
        let label = if hold {
            "✓ Linked"
        } else if busy {
            "Waiting for approval"
        } else {
            "Link"
        };
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("link-slots")
                    .relative()
                    .left(px(shift))
                    .flex()
                    .justify_center()
                    .gap(px(6.))
                    .py(px(6.))
                    .children(slots)
                    .children(ui.code.as_ref().map(|input| {
                        div().absolute().inset_0().opacity(0.).child(
                            Input::new(input)
                                .appearance(false)
                                .h_full()
                                .readonly(locked)
                                .aria_label(if failed { format!("Code, {FAIL}") } else { "Code".into() }),
                        )
                    })),
            )
            .when(failed, |view| {
                view.child(
                    div()
                        .id("link-error")
                        .role(Role::Alert)
                        .mt(px(6.))
                        .text_center()
                        .text_size(px(META))
                        .text_color(p.red)
                        .child(error.unwrap_or(FAIL).to_owned()),
                )
            })
            .when_some(sas, |view, sas| {
                view.child(div().mt(px(12.)).flex().justify_center().child(self.link_emojis(sas, 18., 8.)))
            })
            .child(
                self.link_go_button("link-join", label, busy, hold, locked || code.len() != 6)
                    .w_full()
                    .h(px(34.))
                    .mt(px(12.))
                    .on_click(cx.listener(|app, _, _, cx| app.link_join(cx))),
            )
            .when(busy, |view| {
                view.child(self.link_acts(vec![
                    self.link_button("link-join-cancel", "Cancel")
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.link_send(ClientMessage::LinkClose { session_id: session.clone() }, false, window, cx)
                        }))
                        .into_any_element(),
                ]))
            })
            .into_any_element()
    }

    fn link_linked(
        &self,
        id: &str,
        peer: &LinkPeer,
        sas: &[String],
        feed: &[LinkFeedItem],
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
            .child(self.link_who(&peer.name, None, Some(&peer.state)))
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
        // Web grid: 340 - 20 padding - 4 list padding - 4 row padding, then the time and a 12px gap.
        let time_width = text_width(window, "00:00", UI_FONT, meta, FontWeight::NORMAL);
        let column = px(POPOVER_WIDTH - 2. - 28.) - time_width - px(12.);
        let items = feed.iter().enumerate().map(|(index, item)| {
            let tags = self.link_tags(item, &peer.name);
            let tag_width: Pixels = tags.iter().map(|(label, _)| {
                text_width(window, label, UI_FONT, caption, FontWeight::NORMAL) + px(18.)
            }).fold(px(0.), |sum, width| sum + width);
            // The tags sit inline before the text, so its first line is shorter, as in the web's inline flow.
            let (first, rest) = if tags.is_empty() {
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
            let held = item.held.is_some();
            let sent = self.dock_motion.link.sent_to.contains(&item.id);
            let item_id = item.id.clone();
            let session = id.to_owned();
            div()
                .flex()
                .gap(px(12.))
                .px(px(2.))
                .map(|row| if index == 0 { row.pt(px(2.)).pb(px(8.)) } else { row.py(px(8.)).border_t_1().border_color(p.line) })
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
                        .child(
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
                                .child(div().min_w_0().child(first)),
                        )
                        .when(!rest.is_empty(), |message| message.child(div().child(rest)))
                        .when(held, |message| {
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
                                // Web `width: max-content`: a flex row keeps the button at its own width.
                                div().flex().child(self.link_button(SharedString::from(format!("link-forward-{item_id}")), "Send to my agent")
                                    .h(px(26.))
                                    .mt(px(6.))
                                    .text_size(meta)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.request(ClientMessage::LinkForward {
                                            session_id: session.clone(),
                                            item_id: item_id.clone(),
                                        });
                                        // Keeps only ids still held in the feed, so the set never outgrows it.
                                        let held: HashSet<String> = app.store.links.get(&session)
                                            .and_then(phase)
                                            .map(|phase| match phase {
                                                Phase::Linked { feed, .. } => feed.iter()
                                                    .filter(|item| item.held.is_some())
                                                    .map(|item| item.id.clone())
                                                    .collect(),
                                                _ => HashSet::new(),
                                            })
                                            .unwrap_or_default();
                                        let sent = &mut app.dock_motion.link.sent_to;
                                        sent.insert(item_id.clone());
                                        sent.retain(|id| held.contains(id));
                                        cx.notify();
                                    })))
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

        let note = self.dock_motion.link.note.as_ref().map(|input| {
            let focused = input.focus_handle(cx).is_focused(window);
            let empty = input.read(cx).value().is_empty();
            div()
                .relative()
                .flex_none()
                .h(px(34.))
                .rounded(px(8.))
                .bg(p.bg)
                .map(|field| {
                    if focused {
                        field.border(px(1.5)).border_color(t.coral_soft)
                    } else {
                        field.border_1().border_color(p.line2)
                    }
                })
                .child(
                    Input::new(input)
                        .appearance(false)
                        .h_full()
                        .pl(px(if focused { 8.5 } else { 9. }))
                        .pr(px(64.))
                        .text_size(ui_size)
                        .aria_label(format!("Note to {}", peer.name)),
                )
                .when(empty, |field| {
                    field.child(
                        div()
                            .absolute()
                            .left(px(9.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .text_size(ui_size)
                            .text_color(p.faint)
                            .child(format!("Note to {}", peer.name)),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .right(px(7.))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .px(px(5.))
                                .rounded(px(5.))
                                .border_1()
                                .border_b_2()
                                .border_color(p.line)
                                .bg(p.surface)
                                .font_family(CODE_FONT)
                                .text_size(caption)
                                .text_color(p.faint)
                                .child("Enter"),
                        ),
                )
        });
        let session = id.to_owned();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .min_h_0()
            .child(card)
            .children(feed_view)
            .children(note)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(self.link_emojis(sas, 15., 6.))
                    .child(self.link_button("link-unlink", "Unlink").on_click(cx.listener(move |app, _, window, cx| {
                        app.link_send(ClientMessage::LinkClose { session_id: session.clone() }, true, window, cx)
                    }))),
            )
            .into_any_element()
    }

    // Web tagsOf: their agent's waiting and test lines speak for themselves.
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
