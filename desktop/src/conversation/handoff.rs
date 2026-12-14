use crate::i18n::{tr, trf};
use crate::{
    dock::WorkPulse,
    protocol::{ClientMessage, HandoffPhase, HandoffState, Status},
    shell::Desktop,
    theme::{CODE_FONT, EMPHASIZED, Palette, TextScale, TypeRole, bezier},
};
use gpui::{
    Animation, AnimationExt as _, App, BoxShadow, Context, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, point, prelude::FluentBuilder, px,
    relative,
};
use gpui_component::{Disableable as _, Icon};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

thread_local! {
    // When each handoff card first mounted, keyed by its start; entries older than ten minutes are dropped.
    static FIRST_SEEN: std::cell::RefCell<std::collections::HashMap<u64, std::time::Instant>> = Default::default();
}

const STEPS: [(HandoffPhase, &str); 3] = [
    (HandoffPhase::Writing, "Writing handoff"),
    (HandoffPhase::Compacting, "Compacting"),
    (HandoffPhase::Handing, "Handing over"),
];
const X_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M4 4l6 6M10 4l-6 6" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const CHECK_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M2.5 6.2l2.3 2.3 4.7-5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;

impl Desktop {
    pub(super) fn render_handoff(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let session = self.store.current.as_ref()?;
        let handoff = self.store.notifications.get(session)?.handoff.as_ref()?;
        let live = is_live(handoff);
        // A finished card past its linger takes no slot, so the footer's gaps never frame an empty box.
        let linger = if handoff.phase == HandoffPhase::Failed { 20_000. } else { 8_000. };
        if !live && handoff.ended_at.is_none_or(|end| end + linger <= now_ms()) {
            return None;
        }
        Some(HandoffCard {
            session: session.clone(),
            desktop: cx.weak_entity(),
            handoff: handoff.clone(),
            palette: self.palette,
            scale: self.text_scale,
            writable: self.can_write(),
            busy: self.store.active.transcript.status != Status::Idle,
            animate_step: !self.lite_mode() && self.window_visible,
            pulse: live.then(|| self.work_pulse(self.palette.accent)),
        })
    }
}

fn is_live(h: &HandoffState) -> bool {
    matches!(h.phase, HandoffPhase::Writing | HandoffPhase::Compacting | HandoffPhase::Handing)
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64
}

/// Same output as the web's `dur` (Working.tsx): 5s, 2m 05s, 1h 02m.
pub(super) fn dur(ms: f64) -> String {
    let s = (ms / 1000.).floor().max(0.) as u64;
    let m = s / 60;
    if s < 60 {
        format!("{s}s")
    } else if m < 60 {
        format!("{m}m {:02}s", s % 60)
    } else {
        format!("{}h {:02}m", m / 60, m % 60)
    }
}

fn tok(n: f64) -> String {
    if n >= 1e6 {
        let v = (n / 1e5).round() / 10.;
        if v.fract() == 0. { format!("{v:.0}M") } else { format!("{v:.1}M") }
    } else if n >= 1000. {
        format!("{:.0}k", (n / 1000.).round())
    } else {
        format!("{n:.0}")
    }
}

fn svg_icon(svg: &'static str, size: f32) -> Icon {
    Icon::empty().data(svg.as_bytes()).size(px(size)).flex_none()
}

/// A ticking elapsed label with its own entity, so only it re-renders each second.
struct Elapsed {
    since: f64,
}

impl Render for Elapsed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |_, _| {
            SharedString::from(dur(crate::display_time::run_time(self.since, None, now_ms())))
        })
    }
}

fn elapsed(since: f64, window: &mut Window, cx: &mut App) -> gpui::Entity<Elapsed> {
    window.use_keyed_state(("handoff-elapsed", since.to_bits() as usize), cx, |_, _| Elapsed { since })
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Done,
    Now,
    Bad,
    Todo,
}

#[derive(IntoElement)]
struct HandoffCard {
    session: String,
    desktop: WeakEntity<Desktop>,
    handoff: HandoffState,
    palette: Palette,
    scale: TextScale,
    writable: bool,
    busy: bool,
    animate_step: bool,
    pulse: Option<WorkPulse>,
}

impl RenderOnce for HandoffCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let h = self.handoff;
        let p = self.palette;
        let live = is_live(&h);
        let failed = h.phase == HandoffPhase::Failed;
        let now = now_ms();
        let linger = if failed { 20_000. } else { 8_000. };
        let deadline = h.ended_at.map(|end| end + linger);
        if !live && deadline.is_none_or(|end| end <= now) {
            return div().into_any_element();
        }
        if let Some(end) = deadline.filter(|_| !live) {
            crate::display_time::redraw_at(end.ceil(), window, cx);
        }
        let faint = p.faint;
        let decor = p.appearance.color("--decor").unwrap_or(p.faint);
        let red_tint = p.appearance.color("--redT").unwrap_or(p.red.opacity(0.12));
        // --coralT is an rgba() token; its alpha differs per skin.
        let ring_alpha = p
            .appearance
            .token("--coralT")
            .and_then(|t| t.trim_end_matches(')').rsplit(',').next()?.trim().parse::<f32>().ok())
            .unwrap_or(0.16);
        let ui = self.scale.reading_size(TypeRole::Ui);
        let meta = self.scale.reading_size(TypeRole::Meta);
        let caption = self.scale.reading_size(TypeRole::Caption);

        let title = match h.phase {
            HandoffPhase::Done => tr("Context handed off"),
            HandoffPhase::Failed => tr("Handoff failed"),
            _ => tr("Context handoff"),
        };
        let phase_name = match &h.phase {
            HandoffPhase::Writing => tr("writing"),
            HandoffPhase::Compacting => tr("compacting"),
            HandoffPhase::Handing => tr("handing"),
            HandoffPhase::Done => tr("done"),
            HandoffPhase::Failed => tr("failed"),
            HandoffPhase::Unknown(name) => name.as_str(),
        };
        let key = format!("handoff:{}:{}", self.session, h.started_at);
        let state = window.use_keyed_state(key, cx, |_, _| None::<bool>);
        let requested = *state.read(cx);
        let close_label = if live {
            if h.held.is_empty() {
                tr("Stop the handoff")
            } else {
                tr("Stop the handoff and send waiting messages here")
            }
        } else {
            tr("Hide this card")
        };
        let command = |retry: bool| {
            let desktop = self.desktop.clone();
            let session_id = self.session.clone();
            let state = state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = desktop.update(cx, |app, cx| {
                    if !app.is_selected(&session_id)
                        || !app.can_write()
                        || (retry && *state.read(cx) == Some(true))
                        || (!retry && live && *state.read(cx) == Some(false))
                    {
                        return;
                    }
                    let session_id = session_id.clone();
                    if app.request(if retry {
                        ClientMessage::Handoff { session_id }
                    } else {
                        ClientMessage::HandoffDismiss { session_id }
                    }) {
                        state.update(cx, |sent, cx| {
                            *sent = Some(retry);
                            cx.notify();
                        });
                    }
                });
            }
        };

        let tokens = h.pre.map(|pre| match h.post {
            Some(post) => format!("{} → {}", tok(pre), tok(post)),
            None => trf("{n} tokens", &[("n", &tok(pre))]),
        });
        let timer = match h.ended_at {
            Some(end) => div().child(dur(end - h.started_at)),
            None => div().child(elapsed(h.started_at, window, cx)),
        };
        let close_disabled = !self.writable || (live && requested == Some(false));
        let close = super::action("dismiss-handoff", close_label)
            .flex_none()
            .self_center()
            .size(px(24.))
            .mt(px(-4.))
            .mb(px(-4.))
            .ml(px(-4.))
            .mr(px(-6.))
            .rounded(px(6.))
            .text_color(faint)
            .child(svg_icon(X_SVG, 14.))
            .tooltip(close_label)
            .disabled(close_disabled)
            .on_click(command(false));

        let top = div()
            .flex()
            .items_baseline()
            .gap(px(10.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if failed { p.red } else { p.ink })
                    .child(title),
            )
            .children(tokens.map(|t| {
                div().font_family(CODE_FONT).text_size(meta).text_color(p.muted).child(t)
            }))
            .child(
                timer
                    .ml_auto()
                    .font_family(CODE_FONT)
                    .text_size(meta)
                    .text_color(faint),
            )
            .child(close);

        let active = STEPS.iter().position(|(phase, _)| *phase == h.phase);
        let failed_at = failed.then(|| {
            STEPS.iter().enumerate().fold(0, |k, (i, (phase, _))| {
                if h.steps.contains_key(phase) { i } else { k }
            })
        });
        let steps = STEPS.iter().enumerate().map(|(i, (phase, label))| {
            let step = if h.phase == HandoffPhase::Done
                || active.is_some_and(|at| i < at)
                || failed_at.is_some_and(|at| i < at)
            {
                Step::Done
            } else if active == Some(i) {
                Step::Now
            } else if failed_at == Some(i) {
                Step::Bad
            } else {
                Step::Todo
            };
            let marker = div()
                .flex_none()
                .size(px(16.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center();
            let marker = match step {
                Step::Done => marker.bg(p.fill).text_color(p.on_fill).child(svg_icon(CHECK_SVG, 10.)),
                Step::Bad => marker.bg(red_tint).text_color(p.red).child(svg_icon(X_SVG, 10.)),
                Step::Now => marker
                    .border(px(1.5))
                    .border_color(p.accent)
                    .child(div().size(px(6.)).rounded_full().bg(p.accent)),
                Step::Todo => marker.border(px(1.5)).border_color(p.line2),
            };
            // A step's time runs from its start to the next step's start, or the end.
            let from = (step != Step::Todo).then(|| h.steps.get(phase).copied()).flatten();
            let until = STEPS.get(i + 1).and_then(|(next, _)| h.steps.get(next)).copied().or(h.ended_at);
            let time = from.map(|from| match until {
                Some(until) => div().child(dur(until - from)),
                None => div().child(elapsed(from, window, cx)),
            });
            let label = div().font_family(CODE_FONT).whitespace_nowrap()
                .h(px(20.)).line_height(px(20.)).child(tr(label));
            let label = if step == Step::Now && self.animate_step && !cx.reduce_motion()
                && window.is_visible() && from.is_some_and(|from| now - from < 300.)
            {
                div().h(px(20.)).child(
                    label.overflow_hidden().with_animation(
                        ("handoff-step", i),
                        Animation::new(Duration::from_millis(116)),
                        |label, progress| label.h(px(10. + 10. * (progress * 2. - 1.).max(0.)))
                            .opacity((progress * 2.).min(1.)),
                    ),
                ).into_any_element()
            } else {
                label.into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(20.))
                .text_color(match step {
                    Step::Done => p.muted,
                    Step::Now => p.ink,
                    Step::Bad => p.red,
                    Step::Todo => faint,
                })
                .child(marker)
                .child(label)
                .children(time.map(|time| {
                    time.ml_auto().font_family(CODE_FONT).text_size(caption).text_color(faint)
                }))
        });

        let error = h.error.as_ref().map(|error| {
            let kept = h.path.as_ref().map(|path| format!(" · the handoff is kept at {path}")).unwrap_or_default();
            div()
                .text_size(meta)
                .text_color(p.red)
                .child(trf("{error}{kept}. It retries after the next reply.", &[("error", &error), ("kept", &kept)]))
        });
        let retry_disabled = !self.writable || self.busy || requested == Some(true);
        let act = failed.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    super::action("retry-handoff", tr("Try again"))
                        .flex_none()
                        .h(px(28.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .bg(p.soft)
                        .text_size(ui)
                        .text_color(if retry_disabled { decor } else { p.ink })
                        .label(tr("Try again"))
                        .disabled(retry_disabled)
                        .on_click(command(true)),
                )
                .when(self.busy, |el| {
                    el.child(div().text_size(meta).text_color(faint).child(tr("Available once it finishes")))
                })
        });
        let held = h.held.last().map(|last| {
            let lead = if !live {
                tr("Sent your waiting message").to_owned()
            } else if h.held.len() == 1 {
                tr("Your message waits and sends after the handoff").to_owned()
            } else {
                trf("{n} messages wait and sends after the handoff", &[("n", &h.held.len())])
            };
            div()
                .flex()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(meta)
                .text_color(p.muted)
                .child(div().flex_none().child(lead))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .font_family(CODE_FONT)
                        .text_color(p.ink)
                        .child(format!(" · {last}")),
                )
        });

        let card = div()
            .id("context-handoff-card")
            .relative()
            .flex()
            .items_start()
            .gap(px(12.))
            .pt(px(12.))
            .pb(px(12.))
            .pl(px(10.))
            .pr(px(14.))
            .rounded(px(12.))
            .border_1()
            .border_color(if live { p.accent.opacity(0.45) } else { p.line })
            .when(live, |el| {
                el.shadow(vec![BoxShadow {
                    color: p.accent.opacity(ring_alpha),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                }])
            })
            .bg(p.surface)
            .text_size(ui)
            .line_height(relative(1.5))
            .child(
                div()
                    .flex_none()
                    .size(px(52.))
                    .mt(px(-2.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(self.pulse)
                    .children((!live).then(|| {
                        div().size(px(28.)).rounded_full().flex().items_center().justify_center()
                            .bg(if failed { red_tint } else { p.fill })
                            .text_color(if failed { p.red } else { p.on_fill })
                            .child(svg_icon(if failed { X_SVG } else { CHECK_SVG }, 18.))
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .child(top)
                    .child(div().flex().flex_col().gap(px(6.)).children(steps))
                    .children(error)
                    .children(act)
                    .children(held),
            );
        // The a11y node sits outside the animated card so it stays in the tree while it plays.
        let outer = div()
            .id(SharedString::from(format!("context-handoff-{}", h.started_at)))
            .role(Role::Status)
            .aria_label(trf("Context handoff: {phase_name}", &[("phase_name", &phase_name)]))
            .mx(px(16.))
            .max_w(px(560.));
        // The entrance plays once per handoff: a card that remounts after scrolling back appears in place.
        let first_seen = FIRST_SEEN.with(|seen| {
            let mut seen = seen.borrow_mut();
            seen.retain(|_, at: &mut std::time::Instant| at.elapsed() < Duration::from_secs(600));
            *seen.entry(h.started_at.to_bits()).or_insert_with(std::time::Instant::now)
        });
        if cx.reduce_motion() || first_seen.elapsed() > Duration::from_millis(260) {
            outer.child(card).into_any_element()
        } else {
            outer.child(card.with_animation(
                ("handoff-in", h.started_at.to_bits() as usize),
                Animation::new(Duration::from_millis(260)).with_easing(|t| bezier(EMPHASIZED, t)),
                |el, t| el.opacity(t).top(px(6. * (1. - t))),
            ))
            .into_any_element()
        }
    }
}
