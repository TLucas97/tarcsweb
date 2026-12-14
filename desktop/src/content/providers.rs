//! Settings → Integrations: one card per content provider, with its key, monthly cap and this month's spend
//! (web/src/content/Providers.tsx).

use super::{Desktop, chip, muted, row, send, tr, trf, usd, want_providers};
use crate::{
    protocol::{ClientMessage, ContentKind, ContentProviderView, ContentProviderViewKey},
    theme::{CODE_FONT, Palette},
};
use gpui::{
    App, AppContext as _, Context, Div, ElementId, Entity, FontWeight, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Subscription, WeakEntity, Window, div, prelude::FluentBuilder as _, px,
    relative,
};
use gpui_component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
};
use std::time::{Duration, Instant};

// The meter turns amber from this share of the cap.
const NEAR: f64 = 0.8;
// A remove waits for a second click this long.
const ARM: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Key,
    Remove,
    Cap,
}

struct ProviderUi {
    provider: String,
    desktop: WeakEntity<Desktop>,
    key: Entity<InputState>,
    cap: Entity<InputState>,
    shown_cap: f64,
    cap_focused: bool,
    req: Option<(String, What)>,
    armed: Option<Instant>,
    // Whether the key field's placeholder was last set for a saved key.
    hint: Option<bool>,
    _subscriptions: [Subscription; 2],
}

fn cap_text(micro: f64) -> String {
    let text = format!("{:.2}", micro / 1e6);
    let text = text.trim_end_matches('0').trim_end_matches('.').to_owned();
    if crate::i18n::pt_br() { text.replace('.', ",") } else { text }
}

impl ProviderUi {
    fn new(view: &ContentProviderView, desktop: WeakEntity<Desktop>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let cap = cx.new(|cx| InputState::new(window, cx).default_value(cap_text(view.cap_micro_usd)));
        let on_key = cx.subscribe_in(&key, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_key(window, cx);
            }
        });
        let on_cap = cx.subscribe_in(&cap, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
            InputEvent::Focus => this.cap_focused = true,
            InputEvent::Blur | InputEvent::PressEnter { .. } => {
                this.cap_focused = matches!(event, InputEvent::PressEnter { .. });
                this.commit_cap(window, cx);
            }
            _ => {}
        });
        Self {
            provider: view.id.clone(),
            desktop,
            key,
            cap,
            shown_cap: view.cap_micro_usd,
            cap_focused: false,
            req: None,
            armed: None,
            hint: None,
            _subscriptions: [on_key, on_cap],
        }
    }

    fn busy(&self) -> bool {
        self.req.as_ref().is_some_and(|(id, _)| super::with(|store| store.reply(id).is_none()))
    }

    fn set(&mut self, what: What, key: Option<Option<String>>, cap: Option<f64>, cx: &mut Context<Self>) -> bool {
        let id = format!("gpui-content-{:016x}", rand::random::<u64>());
        let message = ClientMessage::ContentProviderSet { id: id.clone(), provider: self.provider.clone(), key, cap_micro_usd: cap };
        if !send(&self.desktop, cx, message) {
            return false;
        }
        self.req = Some((id, what));
        cx.notify();
        true
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.key.read(cx).value().trim().to_owned();
        if value.is_empty() || self.busy() {
            return;
        }
        // The value leaves once; the field never shows it again.
        if self.set(What::Key, Some(Some(value)), None, cx) {
            self.key.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if self.armed.is_some_and(|at| at.elapsed() < ARM) {
            self.armed = None;
            self.set(What::Remove, Some(None), None, cx);
            return;
        }
        self.armed = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARM).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    fn commit_cap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.cap.read(cx).value().trim().replace(',', ".");
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0. && !text.is_empty());
        let Some(value) = value else {
            let shown = cap_text(self.shown_cap);
            self.cap.update(cx, |input, cx| input.set_value(shown, window, cx));
            return;
        };
        let micro = (value * 1e6).round();
        if micro != self.shown_cap && !self.busy() {
            self.set(What::Cap, None, Some(micro), cx);
        }
    }
}

/// The "Content providers" group, placed under the other integrations.
#[derive(IntoElement)]
pub(crate) struct ProvidersSection {
    pub desktop: WeakEntity<Desktop>,
    pub palette: Palette,
    pub enabled: bool,
    pub scale: crate::theme::TextScale,
}

fn card(p: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(16.))
        .py(px(13.))
        .text_size(px(14.5))
        .rounded(px(12.))
        .border_1()
        .border_color(p.line)
        .bg(p.soft)
}

fn kind_name(kind: &ContentKind) -> &'static str {
    match kind {
        ContentKind::Video => tr("Video"),
        ContentKind::Image => tr("Image"),
        ContentKind::Voice => tr("Voice"),
        ContentKind::Sfx => tr("Sound effects"),
        ContentKind::Music => tr("Music"),
        ContentKind::Transcript => tr("Transcripts"),
        ContentKind::Unknown(_) => "",
    }
}

fn month_name(month: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ];
    let mut parts = month.split('-');
    match (parts.next(), parts.next().and_then(|m| m.parse::<usize>().ok())) {
        (Some(year), Some(m @ 1..=12)) => trf("{month} {year}", &[("month", &tr(MONTHS[m - 1])), ("year", &year)]),
        _ => month.to_owned(),
    }
}

impl RenderOnce for ProvidersSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        if self.enabled {
            want_providers(&self.desktop, cx);
        }
        let providers = super::with(|store| store.providers.clone());
        let body: Vec<gpui::AnyElement> = match providers {
            None => vec![card(p)
                .child(row().justify_between().child(skeleton(p, 160., 14.)).child(skeleton(p, 90., 14.)))
                .child(skeleton(p, 420., 30.))
                .child(skeleton(p, 420., 8.))
                .into_any_element()],
            Some(list) if list.is_empty() => vec![card(p).child(muted(p, tr("No content providers"))).into_any_element()],
            Some(list) => list
                .iter()
                .map(|view| self.provider(view, window, cx).into_any_element())
                .collect(),
        };
        div().flex().flex_col().gap(px(10.)).children(body)
    }
}

fn skeleton(p: Palette, width: f32, height: f32) -> Div {
    div().w(px(width)).max_w_full().h(px(height)).rounded(px(6.)).bg(p.line2)
}

impl ProvidersSection {
    fn provider(&self, view: &ContentProviderView, window: &mut Window, cx: &mut App) -> Div {
        let p = self.palette;
        let desktop = self.desktop.clone();
        let ui = window.use_keyed_state(ElementId::from(SharedString::from(format!("content-provider:{}", view.id))), cx, |window, cx| {
            ProviderUi::new(view, desktop, window, cx)
        });
        // The saved cap shows again whenever the field is not being edited.
        if ui.read(cx).shown_cap != view.cap_micro_usd {
            let cap = view.cap_micro_usd;
            ui.update(cx, |ui, cx| {
                ui.shown_cap = cap;
                if !ui.cap_focused {
                    ui.cap.update(cx, |input, cx| input.set_value(cap_text(cap), window, cx));
                }
            });
        }
        let state = ui.read(cx);
        let reply = state.req.as_ref().and_then(|(id, what)| super::with(|store| store.reply(id).cloned()).map(|error| (*what, error)));
        let busy = state.req.is_some() && reply.is_none();
        let armed = state.armed.is_some_and(|at| at.elapsed() < ARM);
        let has = view.key != ContentProviderViewKey::Missing;
        let enabled = self.enabled;
        let status = match (&state.req, &reply) {
            (None, _) => None,
            (Some(_), None) => Some(tr("Saving…")),
            (_, Some((_, Some(_)))) => None,
            (_, Some((What::Remove, None))) => Some(tr("Key removed")),
            (_, Some((What::Key, None))) => Some(tr("Key saved")),
            (_, Some((What::Cap, None))) => Some(tr("Cap saved")),
        };
        let error = reply.and_then(|(_, error)| error);

        let used = view.spent_micro_usd + view.reserved_micro_usd;
        // A zero cap is a mode (ask first, or plan credits), not a limit that spend can exceed.
        let share = if view.cap_micro_usd > 0. { used / view.cap_micro_usd } else { 0. };
        let level = if share >= 1. { p.red } else if share >= NEAR { p.amber } else { p.accent };
        let spent = if view.cap_micro_usd > 0. { (view.spent_micro_usd / view.cap_micro_usd).min(1.) } else { 0. };
        let (key_fg, key_bg, key_text) = match view.key {
            ContentProviderViewKey::Keyring => (super::green(p), p.surface, tr("Key in keyring")),
            ContentProviderViewKey::File => (super::green(p), p.surface, tr("Key in file")),
            _ => (p.amber, p.amber_bg, tr("No key")),
        };
        let zero = (view.cap_micro_usd == 0.).then(|| {
            if view.zero_means_plan == Some(true) { tr("Use plan credits") } else { tr("Ask before any spend") }
        });
        let kinds = view.kinds.iter().map(kind_name).filter(|k| !k.is_empty()).collect::<Vec<_>>().join(" · ");
        let label = |text: &'static str| div().w(px(110.)).flex_none().text_color(p.muted).child(tr(text));

        let save = {
            let ui = ui.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| ui.update(cx, |ui, cx| ui.save_key(window, cx))
        };
        let remove = {
            let ui = ui.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| ui.update(cx, |ui, cx| ui.remove(cx))
        };
        let key_input = state.key.clone();
        if ui.read(cx).hint != Some(has) {
            key_input.update(cx, |input, cx| {
                input.set_placeholder(if has { "••••••••••••" } else { tr("Paste the key") }, window, cx);
            });
            ui.update(cx, |ui, _| ui.hint = Some(has));
        }
        let typed = !key_input.read(cx).value().trim().is_empty();
        let state = ui.read(cx);

        card(p)
            .child(
                row()
                    .gap(px(10.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(view.label.clone()))
                    .child(muted(p, kinds).text_size(px(13.)).flex_1().min_w_0().truncate())
                    .child(chip(p, self.scale, key_text, key_fg, key_bg))
                    .children(view.balance.clone().flatten().map(|balance| {
                        div().font_family(CODE_FONT).text_size(px(13.)).text_color(p.muted).child(balance)
                    })),
            )
            .child(
                row()
                    .gap(px(10.))
                    .child(label("API key"))
                    .child(div().flex_1().min_w_0().child(Input::new(&state.key).disabled(!enabled || busy)))
                    .child(
                        Button::new(SharedString::from(format!("content-key-save:{}", view.id))).cursor_pointer().primary()
                            .label(if has { tr("Replace key") } else { tr("Save key") })
                            .disabled(!enabled || busy || !typed)
                            .on_click(save),
                    )
                    .when(has, |el| {
                        el.child(
                            Button::new(SharedString::from(format!("content-key-remove:{}", view.id))).cursor_pointer().ghost()
                                .label(if armed { tr("Click again to remove") } else { tr("Remove key") })
                                .when(armed, |b| b.text_color(p.red))
                                .disabled(!enabled || busy)
                                .on_click(remove),
                        )
                    }),
            )
            .child(
                row()
                    .gap(px(10.))
                    .child(label("Monthly cap"))
                    .child(div().text_color(p.muted).font_family(CODE_FONT).child("US$"))
                    .child(div().w(px(120.)).child(Input::new(&state.cap).disabled(!enabled)))
                    .child(muted(p, status.or(zero).unwrap_or("")).text_size(px(13.))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        row()
                            .justify_between()
                            .text_size(px(13.))
                            .child(muted(p, month_name(&view.month)))
                            .child(div().font_family(CODE_FONT).child(match zero {
                                Some(_) => usd(used),
                                None => trf("{used} of {cap}", &[("used", &usd(used)), ("cap", &usd(view.cap_micro_usd))]),
                            })),
                    )
                    .child(
                        div()
                            .relative()
                            .h(px(8.))
                            .rounded_full()
                            .bg(p.line2)
                            .overflow_hidden()
                            .child(div().absolute().left_0().top_0().bottom_0().w(relative(share.min(1.) as f32)).bg(level.opacity(0.35)))
                            .child(div().absolute().left_0().top_0().bottom_0().w(relative(spent as f32)).bg(level)),
                    )
                    .child(
                        row()
                            .gap(px(14.))
                            .text_size(px(12.5))
                            .font_family(CODE_FONT)
                            .text_color(p.muted)
                            .child(row().gap(px(5.)).child(div().size(px(7.)).rounded_full().bg(level))
                                .child(match view.spent_credits.filter(|_| view.zero_means_plan == Some(true)) {
                                    Some(credits) => trf("{n} credits used", &[("n", &format!("{credits:.0}"))]),
                                    None => trf("{amount} spent", &[("amount", &usd(view.spent_micro_usd))]),
                                }))
                            .when(view.reserved_micro_usd > 0., |el| {
                                el.child(row().gap(px(5.)).child(div().size(px(7.)).rounded_full().bg(level.opacity(0.35)))
                                    .child(trf("{amount} reserved", &[("amount", &usd(view.reserved_micro_usd))])))
                            }),
                    ),
            )
            .children(view.error.clone().flatten().map(|error| div().text_color(p.red).text_size(px(13.)).child(error)))
            .children(error.map(|error| div().text_color(p.red).text_size(px(13.)).child(error)))
    }
}
