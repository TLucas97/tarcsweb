use crate::i18n::{tr, trf};
// ask_prototype: live pages the user tunes, comments on and picks from, then sends (web Prototype.tsx).
use super::*;
use crate::live_frame::{self, Fit, LivePage, Mode as SurfaceMode, PageEvent, PageSpec, Staged};
use crate::protocol::{ProtoAnswer, ProtoComment};
use crate::theme::Appearance;
use crate::theme::focus_overlay::{FocusMode, FocusOverlay, open_focus};
use gpui::{AppContext as _, Context, Entity, Render, RenderOnce, Subscription, Task, Window};
use gpui_component::{
    Disableable as _, InteractiveElementExt as _, Selectable as _,
    input::{Input, InputState},
    scroll::{Scrollbar, ScrollbarMode},
};
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

// Web PROTO_COMMENTS_MAX and the draft cap (Prototype.tsx DRAFTS_MAX).
const COMMENTS_MAX: usize = 20;
const DRAFTS_MAX: usize = 40;
const MIN_INLINE_SCALE: f32 = 0.75;
const FOCUS_WIDTHS: [(Option<f32>, &str, &str); 3] = [
    (Some(390.), "Phone", "Phone width, 390px"),
    (Some(768.), "Tablet", "Tablet width, 768px"),
    (None, "Fit", "Full width"),
];

#[derive(Clone)]
pub(super) struct ProtoArgs {
    pub id: String,
    pub title: String,
    pub question: String,
    // (label, html) per page; one page with an empty label when there are no variants.
    pub pages: Vec<(String, String)>,
    pub many: bool,
    pub width: f32,
    pub height: f32,
    pub placeholders: Option<String>,
    pub theme: Option<Appearance>,
    pub pictures: Vec<Option<PathBuf>>,
    pub answered: Option<Option<ProtoAnswer>>,
    pub error: Option<String>,
    pub target: Target,
    pub p: Palette,
    pub scale: TextScale,
    // Filled at render, where the app is reachable; see live_frame::origin.
    pub origin: Option<String>,
}

#[derive(Clone)]
struct Pin {
    page: usize,
    on: String,
    selector: String,
    text: String,
}

// Unsent values, note, comments and pick survive a remount (web: the drafts map), oldest dropped past the cap.
#[derive(Clone, Default)]
struct Draft {
    note: String,
    pins: Vec<Pin>,
    variant: Option<String>,
    values: HashMap<usize, Map<String, Value>>,
}

#[derive(Default)]
struct Drafts(Vec<(String, Draft)>);

impl gpui::Global for Drafts {}

fn draft(id: &str, cx: &App) -> Draft {
    cx.try_global::<Drafts>()
        .and_then(|drafts| drafts.0.iter().find(|(key, _)| key == id))
        .map(|(_, draft)| draft.clone())
        .unwrap_or_default()
}

fn remember(id: &str, cx: &mut App, change: impl FnOnce(&mut Draft)) {
    let drafts = &mut cx.default_global::<Drafts>().0;
    let mut current = drafts
        .iter()
        .position(|(key, _)| key == id)
        .map(|at| drafts.remove(at).1)
        .unwrap_or_default();
    change(&mut current);
    drafts.push((id.to_owned(), current));
    if drafts.len() > DRAFTS_MAX {
        drafts.remove(0);
    }
}

fn forget(id: &str, cx: &mut App) {
    if let Some(drafts) = cx.try_global::<Drafts>()
        && drafts.0.iter().any(|(key, _)| key == id)
    {
        cx.global_mut::<Drafts>().0.retain(|(key, _)| key != id);
    }
}

#[derive(IntoElement)]
pub(super) struct ProtoCardElement(pub ProtoArgs);

impl RenderOnce for ProtoCardElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut args = self.0;
        args.origin = live_frame::origin(&args.target.desktop, cx);
        let id = ElementId::Name(format!("proto-card-{}", args.id).into());
        let init = args.clone();
        let card = window.use_keyed_state(id, cx, |window, cx| ProtoCard::new(init, window, cx));
        card.update(cx, |card, cx| card.sync(args, cx));
        gpui::AnyView::from(card)
    }
}

pub(super) struct ProtoCard {
    args: ProtoArgs,
    tab: usize,
    pages: Vec<Option<Entity<LivePage>>>,
    note: Entity<InputState>,
    comment: Entity<InputState>,
    pins: Vec<Pin>,
    pending: Option<(usize, String, String)>,
    variant: Option<String>,
    picking: bool,
    busy: bool,
    // The answer sent from this card, shown until the server's result replaces it (web pickChoiceLocal).
    sent: Option<ProtoAnswer>,
    full_open: bool,
    preset_width: Option<f32>,
    inline_width: Option<gpui::Pixels>,
    inline_height: Rc<Cell<gpui::Pixels>>,
    inline_scroll: gpui::ScrollHandle,
    // The note form's focus, where Ctrl/Cmd+Enter sends (see key_zone).
    zone: gpui::FocusHandle,
    tabs_focus: gpui::FocusHandle,
    _subs: Vec<Subscription>,
    _send: Option<Task<()>>,
}

impl ProtoCard {
    fn new(args: ProtoArgs, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = draft(&args.id, cx);
        let note = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Note (optional)")));
        note.update(cx, |input, cx| input.set_value(saved.note.clone(), window, cx));
        let comment = cx.new(|cx| InputState::new(window, cx).placeholder(tr("What should change here?")));
        let id = args.id.clone();
        let subs = vec![cx.subscribe(&note, move |_, input, event: &gpui_component::input::InputEvent, cx| {
            if matches!(event, gpui_component::input::InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                remember(&id, cx, |draft| draft.note = value);
            }
            cx.notify();
        })];
        let picked = args
            .answered
            .as_ref()
            .and_then(|answer| answer.as_ref()?.variant.clone())
            .or(saved.variant.clone());
        let tab = args
            .pages
            .iter()
            .position(|(label, _)| Some(label) == picked.as_ref())
            .unwrap_or(0);
        let pages = vec![None; args.pages.len()];
        Self {
            tab,
            pages,
            note,
            comment,
            pins: saved.pins,
            pending: None,
            variant: saved.variant,
            picking: false,
            busy: false,
            sent: None,
            full_open: false,
            preset_width: None,
            inline_width: None,
            inline_height: Rc::default(),
            inline_scroll: gpui::ScrollHandle::new(),
            zone: cx.focus_handle(),
            tabs_focus: cx.focus_handle().tab_stop(true),
            _subs: subs,
            _send: None,
            args,
        }
    }

    fn sync(&mut self, args: ProtoArgs, cx: &mut Context<Self>) {
        let theme_changed = args.theme != self.args.theme;
        let scale_changed = args.scale.multiplier() != self.args.scale.multiplier();
        self.args = args;
        if scale_changed {
            cx.notify();
        }
        if theme_changed {
            // The pages follow a theme toggle by message, like the web, instead of reloading.
            let specs: Vec<_> = (0..self.pages.len()).map(|i| self.spec(i)).collect();
            for (page, spec) in self.pages.iter().zip(specs) {
                if page.is_some() {
                    live_frame::page_for(spec, cx);
                }
            }
        }
    }

    fn frozen(&self) -> bool {
        self.args.answered.is_some() || self.args.error.is_some() || self.sent.is_some()
    }

    fn answer(&self) -> Option<&ProtoAnswer> {
        match &self.args.answered {
            Some(answer) => answer.as_ref(),
            None => self.sent.as_ref(),
        }
    }

    fn inline_page_width(&self) -> f32 {
        self.preset_width.filter(|width| *width < self.args.width).unwrap_or(self.args.width)
    }

    fn spec(&self, i: usize) -> PageSpec {
        let (label, html) = &self.args.pages[i];
        PageSpec {
            key: if self.args.many {
                format!("{}#{i}", self.args.id)
            } else {
                self.args.id.clone()
            }
            .into(),
            html: html.as_str().into(),
            title: if label.is_empty() { self.args.title.clone() } else { label.clone() },
            width: self.inline_page_width(),
            height: self.args.height,
            interactive: true,
            theme: self.args.theme,
            still: None,
            bridge: true,
            composed: false,
            origin: self.args.origin.clone(),
        }
    }

    // The page for a tab, started on first show; visited pages stay live so their state survives (web: ticks).
    fn page(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<LivePage>> {
        if self.args.pages[i].1.trim().is_empty() {
            return None;
        }
        if let Some(page) = &self.pages[i] {
            return Some(page.clone());
        }
        let page = live_frame::page_for(self.spec(i), cx);
        self._subs.push(cx.subscribe_in(&page, window, move |card, _, event: &PageEvent, window, cx| {
            if let PageEvent::Bridge(message) = event {
                card.bridge(i, message, window, cx);
            }
        }));
        self.pages[i] = Some(page.clone());
        Some(page)
    }

    fn bridge(&mut self, i: usize, message: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let values = message.get("values").and_then(Value::as_object).cloned().unwrap_or_default();
        match message.get("op").and_then(Value::as_str) {
            // A started or reloaded page comes up on its defaults; put back what was set or sent, and the badges.
            Some("hello") => {
                let restore = if self.frozen() { self.sent_values(i) } else { draft(&self.args.id, cx).values.get(&i).cloned() };
                if let Some(page) = &self.pages[i] {
                    let page = page.read(cx);
                    if let Some(values) = restore.filter(|values| !values.is_empty()) {
                        page.post(json!({ "proto": 1, "op": "restore", "values": values }));
                    }
                    page.post(json!({ "proto": 1, "op": "pins", "pins": self.pins_of(i) }));
                    if self.picking {
                        page.post(json!({ "proto": 1, "op": "pick", "on": true }));
                    }
                }
            }
            Some("draft") if !self.frozen() => {
                remember(&self.args.id, cx, |draft| {
                    draft.values.insert(i, values);
                });
            }
            Some("pin") => {
                let on = values.get("on").and_then(Value::as_str).unwrap_or_default().to_owned();
                let selector = values.get("selector").and_then(Value::as_str).unwrap_or_default().to_owned();
                self.picking = false;
                self.pending = Some((i, on, selector));
                self.comment.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
                cx.notify();
            }
            Some("unpick") => {
                self.picking = false;
                cx.notify();
            }
            _ => {}
        }
    }

    // A variant's values come back as "label.key"; a page restores only its own (longest label wins).
    fn sent_values(&self, i: usize) -> Option<Map<String, Value>> {
        let all = &self.answer()?.values;
        if !self.args.many {
            return Some(all.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        }
        let labels: Vec<&String> = self.args.pages.iter().map(|(label, _)| label).collect();
        let owner = |key: &str| {
            labels
                .iter()
                .enumerate()
                .filter(|(_, label)| key.starts_with(&format!("{label}.")))
                .max_by_key(|(_, label)| label.len())
                .map(|(at, _)| at)
        };
        let prefix = labels[i].len() + 1;
        Some(
            all.iter()
                .filter(|(key, _)| owner(key) == Some(i))
                .map(|(key, value)| (key[prefix..].to_owned(), value.clone()))
                .collect(),
        )
    }

    fn shown_pins(&self) -> Vec<Pin> {
        if !self.frozen() {
            return self.pins.clone();
        }
        let labels: Vec<&String> = self.args.pages.iter().map(|(label, _)| label).collect();
        self.answer()
            .and_then(|answer| answer.comments.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|c| Pin {
                page: labels.iter().position(|label| Some(*label) == c.variant.as_ref()).unwrap_or(0),
                on: c.on,
                selector: c.selector,
                text: c.text,
            })
            .collect()
    }

    fn pins_of(&self, i: usize) -> Value {
        Value::Array(
            self.shown_pins()
                .iter()
                .enumerate()
                .filter(|(_, pin)| pin.page == i)
                .map(|(n, pin)| json!({ "n": n + 1, "selector": pin.selector }))
                .collect(),
        )
    }

    fn post_all(&self, cx: &App, message: impl Fn(usize) -> Value) {
        for (i, page) in self.pages.iter().enumerate() {
            if let Some(page) = page {
                page.read(cx).post(message(i));
            }
        }
    }

    fn set_pins(&mut self, pins: Vec<Pin>, cx: &mut Context<Self>) {
        self.pins = pins.clone();
        remember(&self.args.id, cx, |draft| draft.pins = pins);
        self.post_all(cx, |i| json!({ "proto": 1, "op": "pins", "pins": self.pins_of(i) }));
        cx.notify();
    }

    fn set_picking(&mut self, on: bool, cx: &mut Context<Self>) {
        self.picking = on;
        self.pending = None;
        self.post_all(cx, |_| json!({ "proto": 1, "op": "pick", "on": on }));
        cx.notify();
    }

    // The pins plus the comment still being typed, so Send never drops it.
    fn with_pending(&self, cx: &App) -> Vec<Pin> {
        let text = self.comment.read(cx).value().trim().to_owned();
        let mut pins = self.pins.clone();
        if let Some((page, on, selector)) = self.pending.clone().filter(|_| !text.is_empty()) {
            pins.push(Pin { page, on, selector, text });
        }
        pins.truncate(COMMENTS_MAX);
        pins
    }

    fn add_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pins = self.with_pending(cx);
        if pins.len() == self.pins.len() {
            return;
        }
        self.pending = None;
        self.comment.update(cx, |input, cx| input.set_value("", window, cx));
        self.set_pins(pins, cx);
    }

    fn pick_variant(&mut self, label: String, cx: &mut Context<Self>) {
        let next = (self.variant.as_ref() != Some(&label)).then_some(label);
        self.variant = next.clone();
        remember(&self.args.id, cx, |draft| draft.variant = next);
        cx.notify();
    }

    // Empty values, note, pick and comments tell the model to stop and wait for a chat message.
    fn submit(&mut self, skip: bool, cx: &mut Context<Self>) {
        if self.frozen() || self.busy {
            return;
        }
        if skip {
            self.send(BTreeMap::new(), String::new(), None, Vec::new(), cx);
            return;
        }
        self.busy = true;
        let collects: Vec<_> = self
            .pages
            .iter()
            .map(|page| page.as_ref().map(|page| page.update(cx, |page, cx| page.collect(cx))))
            .collect();
        let note = self.note.read(cx).value().trim().to_owned();
        let variant = self.variant.clone();
        let labels: Vec<String> = self.args.pages.iter().map(|(label, _)| label.clone()).collect();
        let many = self.args.many;
        let comments: Vec<ProtoComment> = self
            .with_pending(cx)
            .into_iter()
            .map(|pin| ProtoComment {
                variant: many.then(|| labels[pin.page].clone()),
                on: pin.on,
                selector: pin.selector,
                text: pin.text,
            })
            .collect();
        self._send = Some(cx.spawn(async move |card, cx| {
            let mut got = Vec::new();
            for collect in collects {
                got.push(match collect {
                    Some(task) => task.await,
                    None => None,
                });
            }
            let _ = card.update(cx, |card, cx| {
                card.busy = false;
                cx.notify();
                let saved = draft(&card.args.id, cx);
                let mut values = BTreeMap::new();
                for (i, page) in got.into_iter().enumerate() {
                    let page = page.or_else(|| saved.values.get(&i).cloned()).unwrap_or_default();
                    for (key, value) in page {
                        values.insert(if many { format!("{}.{key}", labels[i]) } else { key }, value);
                    }
                }
                card.send(values, note, variant, comments, cx);
            });
        }));
        cx.notify();
    }

    fn send(
        &mut self,
        values: BTreeMap<String, Value>,
        note: String,
        variant: Option<String>,
        comments: Vec<ProtoComment>,
        cx: &mut Context<Self>,
    ) {
        let answer = ProtoAnswer {
            values,
            note,
            dropped: None,
            variant,
            comments: (!comments.is_empty()).then_some(comments),
        };
        let captured = self.args.target.desktop.upgrade().is_some_and(|desktop| {
            desktop.read(cx).capture_proto_answer(&self.args.target.session, &answer)
        });
        let sent = captured || self.args.target.send(cx, |session_id, id| {
            ClientMessage::ProtoAnswer {
                session_id,
                id,
                values: answer.values.clone(),
                note: answer.note.clone(),
                variant: Some(answer.variant.clone()),
                comments: Some(answer.comments.clone().unwrap_or_default()),
            }
        });
        if !sent {
            return;
        }
        forget(&self.args.id, cx);
        self.post_all(cx, |_| json!({ "proto": 1, "op": "pick", "on": false }));
        self.picking = false;
        self.pending = None;
        self.sent = Some(answer);
        cx.notify();
    }

    fn open_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.full_open || self.pages.iter().all(Option::is_none) {
            return;
        }
        self.full_open = true;
        let card = cx.entity();
        let chrome = card.clone();
        let footer = card.clone();
        let reveal = card.clone();
        let closed = card.downgrade();
        let redraw = window.observe(&card, cx, |_, window, _| window.refresh());
        let overlay = FocusOverlay::new(self.args.title.clone(), self.args.p, FocusMode::Fill, move |stage, window, cx| {
            card.update(cx, |card, cx| {
                let Some(page) = card.page(card.tab, window, cx) else {
                    return message(card.args.p, tr("The page's file is missing."), true);
                };
                let available = f32::from(stage.size.width);
                // The Focus frame already supplies 13 px of the web's 24 px inset.
                let width = card.preset_width.map_or_else(
                    || (available - 22.).max(1.),
                    |width| width.min(available),
                );
                div().size_full().flex().justify_center().child(
                    live_frame::surface(page, SurfaceMode::Full, Fit::Reflow)
                        .staged(Staged { width, height: f32::from(stage.size.height), radius: 0. })
                        .page_wheel()
                        .inert(card.frozen()),
                )
            })
        })
        .reveal_when(move |cx| {
            let card = reveal.read(cx);
            card.args.pages[card.tab].1.trim().is_empty()
                || card.pages[card.tab].as_ref().is_some_and(|page| page.read(cx).full_frame_ready())
        })
        .actions(move |window, cx| {
            chrome.update(cx, |card, cx| {
                div().flex().flex_wrap().items_center().gap(px(6.))
                    .children(card.tabs(true, window, cx))
                    .child(card.width_controls(true, cx))
            })
        })
        .footer(move |_, cx| {
            footer.update(cx, |card, cx| {
                if card.frozen() {
                    card.question(card.args.p).into_any_element()
                } else {
                    card.form(true, cx).into_any_element()
                }
            })
        })
        .on_close(move |_, cx| {
            drop(redraw);
            let _ = closed.update(cx, |card, cx| {
                card.full_open = false;
                cx.notify();
            });
        });
        open_focus(overlay, window, cx);
        cx.notify();
    }

    fn width_controls(&self, full: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let p = self.args.p;
        let preset = self.preset_width.filter(|width| full || *width < self.args.width);
        div()
            .id("proto-widths")
            .role(Role::Group)
            .aria_label(tr("Page width"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(10.))
            .bg(p.soft)
            .children(FOCUS_WIDTHS.into_iter().enumerate().filter(|(_, (width, _, _))| {
                full || width.is_none_or(|width| width < self.args.width)
            }).map(|(i, (width, label, title))| {
                let selected = preset == width;
                Button::new(("proto-width", i))
                    .ghost()
                    .small()
                    .flex_none()
                    .h(px(26.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if selected { p.line } else { gpui::transparent_black() })
                    .text_size(self.args.scale.reading_size(TypeRole::Meta))
                    .text_color(if selected { p.ink } else { p.muted })
                    .when(selected, |button| button.bg(p.surface))
                    .cursor_pointer()
                    .toggled(selected)
                    .label(tr(label))
                    .tooltip(if !full && width.is_none() { tr("Canvas width") } else { tr(title) })
                    .on_click(cx.listener(move |card, _, _, cx| {
                        card.preset_width = width;
                        card.inline_scroll.set_offset(gpui::Point::default());
                        for (i, page) in card.pages.iter().enumerate() {
                            if let Some(page) = page {
                                page.update(cx, |page, cx| page.sync(card.spec(i), cx));
                            }
                        }
                        cx.notify();
                    }))
            }))
    }

    fn question(&self, p: Palette) -> Div {
        div().when(!self.args.question.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(18. * self.args.scale.multiplier()))
                    .line_height(px(24. * self.args.scale.multiplier()))
                    .text_color(p.muted)
                    .child(self.args.question.clone()),
            )
        })
    }

    // Web .pro-tg (Prototype.tsx:460-481, styles.css:2486-2497): tabs with the shown one underlined, the picked one checked, then Pick.
    fn tabs(&mut self, full: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.args.many {
            return None;
        }
        let p = self.args.p;
        let cur = self.tab.min(self.args.pages.len() - 1);
        let shown_variant = if self.frozen() {
            self.answer().and_then(|answer| answer.variant.clone())
        } else {
            self.variant.clone()
        };
        let shown_label = self.args.pages[cur].0.clone();
        let picked_shown = shown_variant.as_ref() == Some(&shown_label);
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(
                    div()
                        .id("proto-tabs")
                        .flex()
                        .flex_wrap()
                        .gap(px(2.))
                        .role(Role::TabList)
                        .aria_label(tr("Variants"))
                        .track_focus(&self.tabs_focus)
                        .on_key_down(cx.listener(move |card, event: &gpui::KeyDownEvent, window, cx| {
                            let key = &event.keystroke;
                            if key.modifiers.control || key.modifiers.platform || key.modifiers.alt {
                                return;
                            }
                            let count = card.args.pages.len();
                            let next = match key.key.as_str() {
                                "left" => (card.tab + count - 1) % count,
                                "right" => (card.tab + 1) % count,
                                "home" => 0,
                                "end" => count - 1,
                                key => match key.parse::<usize>() {
                                    Ok(n) if (1..=count).contains(&n) => n - 1,
                                    _ => return,
                                },
                            };
                            cx.stop_propagation();
                            card.show_tab(next, full, window, cx);
                        }))
                        .children(self.args.pages.iter().enumerate().map(|(i, (label, _))| {
                            let picked = shown_variant.as_ref() == Some(label);
                            div()
                                .id(("proto-tab", i))
                                .role(Role::Tab)
                                .aria_label(if picked { trf("{label}, picked", &[("label", &label)]) } else { label.clone() })
                                .relative()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .h(px(if full { 32. } else { 26. }))
                                .px(px(if full { 12. } else { 9. }))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(self.args.scale.reading_size(if full { TypeRole::Ui } else { TypeRole::Meta }))
                                .text_color(if i == cur { p.ink } else { p.muted })
                                .hover(|el| el.bg(p.soft).text_color(p.ink))
                                .when(picked, |el| {
                                    el.child(
                                        gpui_component::Icon::new(gpui_kit_assets::IconName::Check)
                                            .size(px(12.))
                                            .text_color(p.accent_text),
                                    )
                                })
                                .child(div().max_w(px(220.)).truncate().child(label.clone()))
                                .when(i == cur, |el| {
                                    el.when(self.tabs_focus.is_focused(window), |el| el.bg(p.soft)).child(
                                        div()
                                            .absolute()
                                            .left(px(9.))
                                            .right(px(9.))
                                            .bottom(px(1.))
                                            .h(px(2.))
                                            .rounded(px(1.))
                                            .bg(p.ink),
                                    )
                                })
                                .on_click(cx.listener(move |card, _, window, cx| {
                                    card.tabs_focus.focus(window, cx);
                                    card.show_tab(i, full, window, cx);
                                }))
                        })),
                )
                .when(!self.frozen() && !self.args.pages[cur].1.trim().is_empty(), |el| {
                    let label = shown_label.clone();
                    el.child(
                        Button::new("proto-pick")
                            .cursor_pointer()
                            .when(!picked_shown, |button| button.outline())
                            .when(picked_shown, |button| button.ghost().bg(color(p, "--coralT", p.soft)).text_color(p.accent_text))
                            .when(picked_shown, |button| button.icon(gpui_kit_assets::IconName::Check))
                            .label(if picked_shown { tr("Picked") } else { "Pick" })
                            .accessibility_label(trf("Pick {label}", &[("label", &label)]))
                            .on_click(cx.listener(move |card, _, _, cx| card.pick_variant(label.clone(), cx))),
                    )
                })
                .into_any_element(),
        )
    }

    fn show_tab(&mut self, index: usize, full: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != index {
            self.inline_scroll.set_offset(gpui::Point::default());
        }
        self.tab = index;
        if full {
            self.page(index, window, cx);
        }
        cx.notify();
    }

    // Web form('cf pro-cf') (Prototype.tsx:508-520, styles.css:1274,2513-2524): question, note, Reply in chat, Send.
    fn form(&mut self, full: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let p = self.args.p;
        let busy = self.busy;
        let live = self.pages.iter().any(Option::is_some);
        hook_key_zones(cx);
        let card = cx.entity().downgrade();
        key_zone(format!("proto:{}", self.args.id), &self.zone, ctrl_enter, move |_, cx| {
            let _ = card.update(cx, |card, cx| card.submit(false, cx));
        });
        div()
            .id("proto-form")
            .track_focus(&self.zone)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(6.))
            .when(!full, |el| {
                el.px(px(14.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .bg(color(p, "--surface2", p.soft))
            })
            .text_size(self.args.scale.reading_size(TypeRole::Ui))
            .capture_key_down(cx.listener(|card, event: &gpui::KeyDownEvent, _, cx| {
                let m = event.keystroke.modifiers;
                if event.keystroke.key == "enter" && (m.control || m.platform) {
                    card.submit(false, cx);
                    cx.stop_propagation();
                }
            }))
            .when(!self.args.question.is_empty(), |el| {
                el.child(div().w_full().child(self.question(p)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(140.))
                    .child(Input::new(&self.note)
                        .with_size(gpui_component::Size::Size(px(18. * self.args.scale.multiplier() / 0.875)))
                        .appearance(false).aria_label(tr("Note")).w_full()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .ml_auto()
                    .justify_end()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new("proto-skip")
                            .ghost()
                            .cursor_pointer()
                            .label(tr("Reply in chat"))
                            .disabled(busy)
                            .on_click(cx.listener(|card, _, _, cx| card.submit(true, cx))),
                    )
                    .child(
                        Button::new("proto-send")
                            .cursor_pointer()
                            .label(tr("Send"))
                            .disabled(busy || !live)
                            .custom(
                                gpui_component::button::ButtonCustomVariant::new(cx)
                                    .color(p.fill)
                                    .foreground(p.on_fill)
                                    .hover(color(p, "--fill-hover", p.fill))
                                    .active(color(p, "--fill-hover", p.fill)),
                            )
                            .bg(p.fill)
                            .text_color(p.on_fill)
                            .when(busy || !live, |button| button.opacity(0.5))
                            .child(
                                div()
                                    .px(px(5.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(p.on_fill.opacity(0.3))
                                    .font_family(CODE_FONT)
                                    .text_size(self.args.scale.reading_size(TypeRole::Caption))
                                    .child("Ctrl ↵"),
                            )
                            .on_click(cx.listener(|card, _, _, cx| card.submit(false, cx))),
                    ),
            )
    }

    // Web CommentList (Prototype.tsx:132-148): numbered rows; the unsent ones can be removed.
    fn comment_list(&self, pins: &[Pin], removable: bool, cx: &mut Context<Self>) -> Div {
        let p = self.args.p;
        let labels: Vec<String> = self.args.pages.iter().map(|(label, _)| label.clone()).collect();
        let many = self.args.many;
        div().flex().flex_col().gap(px(4.)).children(pins.iter().enumerate().map(|(i, pin)| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .text_size(self.args.scale.reading_size(TypeRole::Meta))
                .child(
                    div()
                        .flex_none()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(5.))
                        .rounded(px(9.))
                        .bg(color(p, "--coral-deep", p.accent))
                        .text_color(p.on_fill)
                        .text_size(self.args.scale.reading_size(TypeRole::Caption))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(6.))
                        .text_color(p.ink)
                        .when(many, |el| el.child(tag(p, labels[pin.page].clone(), "neutral")))
                        .child(div().font_family(CODE_FONT).text_color(p.muted).child(pin.on.clone()))
                        .child(pin.text.clone()),
                )
                .when(removable, |el| {
                    el.child(
                        Button::new(("proto-remove-comment", i))
                            .xsmall()
                            .ghost()
                            .cursor_pointer()
                            .label("×")
                            .accessibility_label(trf("Remove comment {n}", &[("n", &(i + 1))]))
                            .on_click(cx.listener(move |card, _, _, cx| {
                                let mut pins = card.pins.clone();
                                if i < pins.len() {
                                    pins.remove(i);
                                }
                                card.set_pins(pins, cx);
                            })),
                    )
                })
        }))
    }

    // Web Sent (Prototype.tsx:178-196): the pick, each value sent, the comments and the note, or why nothing was.
    fn sent_list(&self, cx: &mut Context<Self>) -> Div {
        let p = self.args.p;
        let body = div().px(px(14.)).pt(px(8.)).pb(px(10.)).border_t_1().border_color(p.line)
            .text_size(px(18. * self.args.scale.multiplier()));
        if let Some(error) = &self.args.error {
            let cancelled = error.to_ascii_lowercase().contains("interrupt") || error.contains("cancel");
            return body.child(
                div()
                    .text_color(if cancelled { p.muted } else { p.red })
                    .child(if cancelled { tr("Prototype cancelled").to_owned() } else { error.clone() }),
            );
        }
        let answer = self.answer().cloned();
        let pins = self.shown_pins();
        let empty = answer.as_ref().is_none_or(|a| {
            a.values.is_empty() && a.note.is_empty() && a.variant.is_none() && pins.is_empty()
        });
        if empty {
            return body.child(div().text_color(p.muted).child(tr("Closed to reply in chat")));
        }
        let answer = answer.unwrap_or_else(|| ProtoAnswer {
            values: BTreeMap::new(),
            note: String::new(),
            dropped: None,
            variant: None,
            comments: None,
        });
        body.flex()
            .flex_col()
            .gap(px(2.))
            .children(answer.variant.clone().map(|variant| {
                div()
                    .flex()
                    .gap(px(4.))
                    .text_color(p.muted)
                    .child(tr("Picked"))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(variant))
            }))
            .children(answer.values.iter().map(|(key, value)| {
                let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                let value = if value.chars().count() > 200 {
                    format!("{}…", value.chars().take(200).collect::<String>())
                } else {
                    value
                };
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().font_family(CODE_FONT).text_color(p.muted).child(key.clone()))
                    .child(div().text_color(p.faint).child("→"))
                    .child(div().min_w_0().font_family(CODE_FONT).font_weight(FontWeight::SEMIBOLD).child(value))
            }))
            .children(answer.dropped.clone().filter(|d| !d.is_empty()).map(|dropped| {
                div().text_color(p.muted).child(trf("Too large to send: {files}", &[("files", &dropped.join(", "))]))
            }))
            .when(!pins.is_empty(), |el| el.child(self.comment_list(&pins, false, cx)))
            .when(!answer.note.is_empty(), |el| el.child(div().pt(px(4.)).child(answer.note.clone())))
    }
}

impl Render for ProtoCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::conversation::refresh_placeholder(&self.note, tr("Note (optional)"), window, cx);
        crate::conversation::refresh_placeholder(&self.comment, tr("What should change here?"), window, cx);
        let p = self.args.p;
        let frozen = self.frozen();
        let cur = self.tab.min(self.args.pages.len().saturating_sub(1));
        let still = self.args.pictures.get(cur).and_then(Clone::clone);
        let unavailable = self.args.pages[cur].1.trim().is_empty();
        let live_page = self.page(cur, window, cx);
        let live = live_page.is_some();
        let tabs = if self.full_open { None } else { self.tabs(false, window, cx) };
        let header = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(p.line)
            .bg(color(p, "--surface2", p.soft))
            .text_size(self.args.scale.reading_size(TypeRole::Meta))
            .text_color(p.muted)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(10.))
                    .gap_y(px(6.))
                    .child(
                        div()
                            .px(px(6.))
                            .rounded(px(5.))
                            .bg(p.soft)
                            .text_size(self.args.scale.reading_size(TypeRole::Caption))
                            .font_family(CODE_FONT)
                            .child("prototype"),
                    )
                    .child(div().min_h(px(26.)).flex().items_center().text_color(p.ink).child(self.args.title.clone()))
                    .children(self.args.placeholders.clone().filter(|_| !self.full_open).map(|text| {
                        // Web DraftChip: "Draft" opens the placeholders note; a tooltip carries it here.
                        div()
                            .id("proto-draft")
                            .flex_none()
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(color(p, "--coralT", p.soft))
                            .text_color(p.accent_text)
                            .text_size(self.args.scale.reading_size(TypeRole::Caption))
                            .cursor_pointer()
                            .child(tr("Draft"))
                            .tooltip(move |window, cx| {
                                crate::theme::Tip::new(trf("Not final. {text}", &[("text", &text)])).build(window, cx)
                            })
                    }))
                    .children(tabs)
                    .when(live && !self.full_open && self.args.width > 390., |el| {
                        el.child(self.width_controls(false, cx))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .min_h(px(26.))
                    .children(still.clone().map(|path| {
                        crate::conversation::images::ConversationImage::Local(path)
                            .copy_button(self.args.target.desktop.clone())
                    }))
                    .when(live && !frozen, |el| {
                        el.child(
                            Button::new("proto-comment")
                                .small()
                                .ghost()
                                .cursor_pointer()
                                .icon(crate::dock::path_icon(16, "M2.5 3.5h11v7h-6l-3 2.5v-2.5h-2z").size(px(13.)))
                                .selected(self.picking)
                                .disabled(!self.picking && self.pins.len() >= COMMENTS_MAX)
                                .tooltip(tr("Comment on a part of the prototype"))
                                .accessibility_label(tr("Comment on a part of the prototype"))
                                .on_click(cx.listener(|card, _, _, cx| {
                                    let on = !card.picking;
                                    card.set_picking(on, cx);
                                })),
                        )
                    })
                    .when(live, |el| {
                        let many = self.args.many;
                        el.child(
                            Button::new("proto-reload")
                                .small()
                                .ghost()
                                .cursor_pointer()
                                .icon(crate::dock::path_icon(16, "M13 8a5 5 0 1 1-1.5-3.5M13 2.5v3h-3").size(px(13.)))
                                .tooltip(if many { tr("Replay this variant, keeping the values set") } else { tr("Reload, keeping the values set") })
                                .accessibility_label(if many { tr("Replay this variant") } else { tr("Reload the prototype") })
                                .on_click(cx.listener(move |card, _, _, cx| {
                                    if let Some(page) = card.pages[cur].clone() {
                                        page.update(cx, |page, cx| page.reload(cx));
                                    }
                                })),
                        )
                        .child(
                            Button::new("proto-full")
                                .small()
                                .ghost()
                                .cursor_pointer()
                                .icon(gpui_kit_assets::IconName::Maximize)
                                .tooltip(tr("Full screen"))
                                .accessibility_label(trf("Open {title} full screen", &[("title", &self.args.title)]))
                                .on_click(cx.listener(|card, _, window, cx| card.open_full(window, cx))),
                        )
                    }),
            );
        let page_width = self.inline_page_width();
        let height = self.args.height;
        let available = self.inline_width.map_or(page_width, f32::from).max(1.);
        let fit = (available / page_width).min(1.);
        let scrolls = fit < MIN_INLINE_SCALE;
        let scale = if scrolls { 1. } else { fit };
        let (display_width, display_height) = (page_width * scale, height * scale);
        let stage = if unavailable {
            message(p, tr("The page's file is missing."), true).into_any_element()
        } else {
            let page = match live_page {
                Some(page) => live_frame::surface(page, SurfaceMode::Card, Fit::Scale)
                    .staged(Staged { width: display_width, height: display_height, radius: 0. })
                    .when(!scrolls, |surface| surface.page_wheel())
                    .inert(frozen)
                    .into_any_element(),
                None => message(p, tr("Loading…"), false).into_any_element(),
            };
            div().id("proto-stage").w(px(display_width)).max_w_full().relative()
                .when(scrolls, |el| {
                    el.overflow_x_scroll()
                        .lock_scroll_axis()
                        .track_scroll(&self.inline_scroll)
                        .pb(Scrollbar::width())
                })
                .child(page)
                .when(scrolls, |el| el.child(Scrollbar::horizontal(&self.inline_scroll).mode(ScrollbarMode::Always)))
                .into_any_element()
        };
        let pins = self.pins.clone();
        let inline_height = self.inline_height.clone();
        let inline_width = self.inline_width;
        let card = cx.weak_entity();
        div()
            .id("proto-frame")
            .role(Role::Group)
            .aria_label(trf("prototype · {title}", &[("title", &self.args.title)]))
            .w(px((self.args.width + 2.).max(440.)))
            .max_w_full()
            .min_w_0()
            .relative()
            .when(self.full_open, |el| el.min_h(inline_height.get()))
            .when(!self.full_open, |el| {
                el.child(gpui::canvas(
                    move |bounds, window, cx| {
                        inline_height.set(bounds.size.height);
                        if inline_width != Some(bounds.size.width) {
                            window.defer(cx, move |_, cx| {
                                let _ = card.update(cx, |card, cx| {
                                    card.inline_width = Some(bounds.size.width);
                                    cx.notify();
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                ).absolute().inset_0())
            })
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .child(header)
            .when(self.picking, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(6.))
                        .text_size(self.args.scale.reading_size(TypeRole::Meta))
                        .text_color(p.muted)
                        .child(tr("Click a part of the prototype to comment on it."))
                        .child(
                            Button::new("proto-cancel-pick")
                                .ghost()
                                .cursor_pointer()
                                .label(tr("Cancel"))
                                .on_click(cx.listener(|card, _, _, cx| card.set_picking(false, cx))),
                        ),
                )
            })
            .child(div().w_full().flex().justify_center().child(stage))
            .children(self.pending.clone().filter(|_| !frozen).map(|(page, on, _)| {
                let many = self.args.many;
                let label = self.args.pages[page].0.clone();
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .text_size(self.args.scale.reading_size(TypeRole::Meta))
                    .capture_key_down(cx.listener(|card, event: &gpui::KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" => card.add_pending(window, cx),
                            "escape" => {
                                card.pending = None;
                                cx.notify();
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.))
                            .text_color(p.muted)
                            .child(tr("Comment on"))
                            .when(many, |el| el.child(tag(p, label, "neutral")))
                            .child(div().font_family(CODE_FONT).child(on)),
                    )
                    .child(div().flex_1().min_w(px(140.)).child(Input::new(&self.comment)
                        .with_size(gpui_component::Size::Size(px(18. * self.args.scale.multiplier() / 0.875)))
                        .appearance(false).aria_label(tr("Comment")).w_full()))
                    .child(
                        Button::new("proto-comment-cancel")
                            .ghost()
                            .cursor_pointer()
                            .label(tr("Cancel"))
                            .on_click(cx.listener(|card, _, _, cx| {
                                card.pending = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("proto-comment-add")
                            .primary()
                            .cursor_pointer()
                            .label(tr("Add"))
                            .on_click(cx.listener(|card, _, window, cx| card.add_pending(window, cx))),
                    )
            }))
            .map(|el| {
                if frozen {
                    el.when(!self.args.question.is_empty(), |el| {
                        el.child(div().px(px(14.)).pt(px(8.)).border_t_1().border_color(p.line).child(self.question(p)))
                    })
                    .child(self.sent_list(cx))
                } else {
                    el.when(!pins.is_empty(), |el| {
                        el.child(
                            div()
                                .px(px(14.))
                                .py(px(8.))
                                .border_t_1()
                                .border_color(p.line)
                                .child(self.comment_list(&pins, true, cx)),
                        )
                    })
                    .when(!self.full_open, |el| el.child(self.form(false, cx)))
                }
            })
    }
}
