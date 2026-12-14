// Shared dialog chrome that mirrors the web's compact card (`.pal` + `.qd`), its buttons and its `.set-in` field.
use super::Palette;
use gpui::{
    App, Div, ElementId, Entity, Focusable as _, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Theme, WindowExt as _,
    Disableable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    dialog::{Dialog, DialogClose, DialogEntrance},
    input::{Input, InputState, Textarea, TextareaState},
};
use gpui_kit_assets::IconName;
use std::{rc::Rc, time::Instant};

/// The dim behind every dialog. The kit fades the surface and its shadow (`Fade`); the shell paints this scrim from the
/// same start with the theme's duration and curve, so scrim, shadow and panel arrive as one movement.
#[derive(Default)]
pub(crate) struct DialogScrim {
    opened: Option<Instant>,
    closing: Option<(Instant, f32)>,
    strength: f32,
}

impl gpui::Global for DialogScrim {}

fn enter_ms(cx: &App) -> f32 {
    cx.theme().motion_tokens().duration_normal.as_secs_f32() * 1000.
}

fn enter_ease(t: f32, cx: &App) -> f32 {
    cx.theme().motion_tokens().easing_enter.sample(t).clamp(0., 1.)
}

/// Light-skin scrim strength for the next dialog; dark skins always use the web's 37.5% black.
pub(crate) fn scrim_strength(strength: f32, cx: &mut App) {
    let scrim = cx.default_global::<DialogScrim>();
    if scrim.opened.is_none() || scrim.closing.is_some() {
        scrim.strength = strength;
    }
    // The kit backdrop is painted in a deferred pass that no parent opacity reaches, so it only takes the clicks.
    if cx.theme().overlay.a > 0. {
        Theme::update(cx, |theme| theme.colors.overlay = gpui::black().opacity(0.));
    }
}

pub(crate) fn scrim_active(cx: &App) -> bool {
    cx.try_global::<DialogScrim>().is_some_and(|scrim| scrim.strength > 0.)
}

/// Every dialog builder goes through here: centred, fading in on the shared scrim clock from its first frame.
pub(crate) fn present(dialog: Dialog, window: &mut Window, cx: &mut App) -> Dialog {
    let starting = cx.try_global::<DialogScrim>().is_none_or(|scrim| scrim.opened.is_none() || scrim.closing.is_some());
    if starting {
        scrim_strength(0.14, cx);
        let scrim = cx.default_global::<DialogScrim>();
        scrim.opened = Some(Instant::now());
        scrim.closing = None;
    }
    let elapsed = cx.global::<DialogScrim>().opened.map_or(0., |at| at.elapsed().as_secs_f32() * 1000.);
    // The shell's scrim lives in another view, so every view redraws until the entrance ends.
    if elapsed < enter_ms(cx) && !cx.reduce_motion() {
        window.on_next_frame(|window, _| window.refresh());
    }
    dialog.entrance(DialogEntrance::Fade).centered()
}

/// This frame's scrim as (opacity, light strength), driven by whether any dialog is still open. When the fade-out ends
/// it puts `rest` back as the kit overlay and returns None.
pub(crate) fn scrim_frame(open: bool, rest: Hsla, window: &mut Window, cx: &mut App) -> Option<(f32, f32)> {
    let duration = enter_ms(cx);
    let reduced = cx.reduce_motion();
    let scrim = cx.try_global::<DialogScrim>()?;
    if scrim.strength == 0. {
        return None;
    }
    let (opened, closing, strength) = (scrim.opened, scrim.closing, scrim.strength);
    let now = Instant::now();
    // Settings opens with its own entrance, so its scrim starts with the first frame that sees it open.
    let opened = match opened {
        Some(opened) => opened,
        None if open => {
            cx.global_mut::<DialogScrim>().opened = Some(now);
            now
        }
        None => {
            *cx.global_mut::<DialogScrim>() = DialogScrim::default();
            return None;
        }
    };
    let open_progress = |cx: &App| if reduced { 1. } else { enter_ease(opened.elapsed().as_secs_f32() * 1000. / duration, cx) };
    if open {
        if closing.is_some() {
            cx.global_mut::<DialogScrim>().closing = None;
        }
        let progress = open_progress(cx);
        if progress < 1. {
            window.request_animation_frame();
        }
        return Some((progress, strength));
    }
    let (since, from) = match closing {
        Some(closing) => closing,
        None => {
            let closing = (now, open_progress(cx));
            cx.global_mut::<DialogScrim>().closing = Some(closing);
            closing
        }
    };
    let t = since.elapsed().as_secs_f32() * 1000. / duration;
    if reduced || t >= 1. {
        *cx.global_mut::<DialogScrim>() = DialogScrim::default();
        cx.defer(move |cx| Theme::update(cx, |theme| {
            if theme.colors.overlay.a == 0. {
                theme.colors.overlay = rest;
            }
        }));
        return None;
    }
    window.request_animation_frame();
    // The kit reverses the same curve from where the entrance stood.
    Some((from * (1. - enter_ease(t, cx)), strength))
}

/// Web `.pal`: no padding, 14px corners, surface fill and a 1px line edge; the body draws the rest.
pub(crate) fn compact_frame(dialog: Dialog, width: f32, p: Palette, window: &mut Window, cx: &mut App) -> Dialog {
    present(dialog, window, cx)
        .close_button(false)
        .p(px(0.))
        .rounded(px(14.))
        .bg(p.surface)
        .border_color(p.line)
        .width(px(width).min(window.viewport_size().width - px(32.)))
}

/// Web `.qd`: 20/22/18 padding, 14px gaps, a 16px/600 title and a 13px muted hint pulled up 8px.
pub(crate) fn compact_body(title: impl Into<SharedString>, hint: Option<SharedString>, p: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .pt(px(20.))
        .px(px(22.))
        .pb(px(18.))
        .text_color(p.ink)
        .child(
            div()
                .text_size(px(16.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .children(hint.map(|hint| {
            div().mt(px(-8.)).text_size(px(13.)).line_height(px(18.85)).text_color(p.muted).child(hint)
        }))
}

/// A titled body for viewers and logs: the title and a 28px close button share one centre line.
pub(crate) fn titled_body(title: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .pt(px(16.))
        .px(px(22.))
        .pb(px(18.))
        .text_color(p.ink)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .mr(px(-8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.into()),
                )
                // DialogClose closes through the dialog's own cancel path, so `on_close` still runs.
                .child(div().flex_none().size(px(28.)).child(DialogClose::new().trigger(move |button| {
                    button
                        .cursor_pointer()
                        .ghost()
                        .icon(IconName::Close)
                        .size(px(28.))
                        .rounded(px(8.))
                        .text_color(p.muted)
                        .accessibility_label(crate::i18n::tr("Close"))
                }))),
        )
}

/// A secondary "Cancel" that closes through the dialog's cancel path (`on_close` runs), unlike `close_dialog`.
pub(crate) fn cancel_button(label: impl Into<SharedString>, p: Palette) -> DialogClose {
    let label = label.into();
    DialogClose::new().trigger(move |button| {
        button
            .cursor_pointer()
            .ghost()
            .label(label)
            .h(px(34.))
            .px(px(12.))
            .rounded(px(6.))
            .text_size(px(14.))
            .text_color(p.muted)
    })
}

/// The web `ConfirmDialog`: compact card, title, optional hint, Cancel and one action. Enter on Cancel cancels.
pub(crate) fn confirm(
    window: &mut Window,
    cx: &mut App,
    p: Palette,
    title: impl Into<SharedString>,
    hint: Option<SharedString>,
    action: impl Into<SharedString>,
    danger: bool,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, action) = (title.into(), action.into());
    let on_confirm = Rc::new(on_confirm);
    let cancel_focus = cx.focus_handle();
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        // Like the web ConfirmDialog, Cancel starts focused so a stray Enter never confirms.
        if first.replace(false) {
            cancel_focus.focus(window, cx);
        }
        let (on_ok, on_click) = (on_confirm.clone(), on_confirm.clone());
        let cancel = cancel_focus.clone();
        let button = if danger {
            danger_button("confirm-ok", action.clone(), p, cx)
        } else {
            primary_button("confirm-ok", action.clone(), p, cx)
        };
        compact_frame(dialog, 460., p, window, cx)
            .on_ok(move |_, window, cx| {
                if !cancel.is_focused(window) {
                    on_ok(window, cx);
                }
                true
            })
            .child(
                compact_body(title.clone(), hint.clone(), p).child(
                    actions()
                        .child(
                            secondary_button("confirm-cancel", crate::i18n::tr("Cancel"), p)
                                .track_focus(&cancel_focus)
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(button.on_click(move |_, window, cx| {
                            on_click(window, cx);
                            window.close_dialog(cx);
                        })),
                ),
            )
    });
}

/// The web `ConfirmDialog` with `alt`: Cancel, a second way on (`.qd-alt`) and the main action.
pub(crate) fn confirm_or(
    window: &mut Window,
    cx: &mut App,
    p: Palette,
    title: impl Into<SharedString>,
    hint: Option<SharedString>,
    action: impl Into<SharedString>,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    alt: impl Into<SharedString>,
    on_alt: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, action, alt) = (title.into(), action.into(), alt.into());
    let (on_confirm, on_alt) = (Rc::new(on_confirm), Rc::new(on_alt));
    let cancel_focus = cx.focus_handle();
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            cancel_focus.focus(window, cx);
        }
        let (on_ok, on_click, on_second) = (on_confirm.clone(), on_confirm.clone(), on_alt.clone());
        let cancel = cancel_focus.clone();
        compact_frame(dialog, 500., p, window, cx)
            .on_ok(move |_, window, cx| {
                if !cancel.is_focused(window) {
                    on_ok(window, cx);
                }
                true
            })
            .child(
                compact_body(title.clone(), hint.clone(), p).child(
                    actions()
                        .child(
                            secondary_button("confirm-cancel", crate::i18n::tr("Cancel"), p)
                                .track_focus(&cancel_focus)
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(secondary_button("confirm-alt", alt.clone(), p).text_color(p.ink).on_click(move |_, window, cx| {
                            on_second(window, cx);
                            window.close_dialog(cx);
                        }))
                        .child(primary_button("confirm-ok", action.clone(), p, cx).on_click(move |_, window, cx| {
                            on_click(window, cx);
                            window.close_dialog(cx);
                        })),
                ),
            )
    });
}

/// Web `.qd-acts`: right aligned, 8px apart, 4px below the last section, wrapping when the labels do not fit.
pub(crate) fn actions() -> Div {
    div().mt(px(4.)).flex().flex_wrap().items_center().justify_end().gap(px(8.))
}

/// Web `.set-btn`: 34px, 0 14px, 8px corners, fill with on-fill text.
pub(crate) fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>, p: Palette, cx: &App) -> Button {
    filled_button(id, label, p.fill, p.on_fill, cx)
}

/// Web `.set-btn.danger`: the primary shape in red on the surface.
pub(crate) fn danger_button(id: impl Into<ElementId>, label: impl Into<SharedString>, p: Palette, cx: &App) -> Button {
    filled_button(id, label, p.red, p.surface, cx)
}

// `.set-btn` keeps its fill on hover; the custom variant stops the kit's inverted hover.
fn filled_button(id: impl Into<ElementId>, label: impl Into<SharedString>, fill: Hsla, ink: Hsla, cx: &App) -> Button {
    Button::new(id)
        .cursor_pointer()
        .custom(ButtonCustomVariant::new(cx).color(fill).foreground(ink).hover(fill).active(fill))
        .label(label)
        .h(px(34.))
        .px(px(14.))
        .rounded(px(8.))
        .bg(fill)
        .border_color(fill)
        .text_color(ink)
        .text_size(px(14.))
}

/// Disables a kit button the web way: the whole button at 50% (`.set-btn:disabled`).
pub(crate) trait KitDisabled: Sized {
    fn kit_disabled(self, disabled: bool) -> Self;
}

impl KitDisabled for Button {
    fn kit_disabled(self, disabled: bool) -> Self {
        let button = self.disabled(disabled);
        if disabled { button.opacity(0.5) } else { button }
    }
}

/// Web compact `.set-clear`: 34px, 0 12px, 6px corners, muted text with no fill.
pub(crate) fn secondary_button(id: impl Into<ElementId>, label: impl Into<SharedString>, p: Palette) -> Button {
    Button::new(id)
        .cursor_pointer()
        .ghost()
        .label(label)
        .h(px(34.))
        .px(px(12.))
        .rounded(px(6.))
        .text_size(px(14.))
        .text_color(p.muted)
}

/// Web field label: 13px muted, 6px above its control.
pub(crate) fn labeled(label: impl Into<SharedString>, control: impl IntoElement, p: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().text_size(px(13.)).line_height(px(18.85)).text_color(p.muted).child(label.into()))
        .child(control)
}

// Web `.set-in` paint: soft at rest; focus swaps to the surface with a 1px muted edge, no outer band.
fn field_frame(focused: bool, invalid: bool, p: Palette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded(px(8.))
        .border_1()
        .bg(if focused { p.surface } else { p.soft })
        .border_color(if invalid {
            p.red
        } else if focused {
            p.muted
        } else {
            p.soft.opacity(0.)
        })
}

/// Web `.set-in` single line: 34px, 0 11px, 8px corners, 15px text (14px for mono).
pub(crate) fn field(
    state: &Entity<InputState>,
    label: impl Into<SharedString>,
    invalid: bool,
    p: Palette,
    window: &Window,
    cx: &App,
) -> Div {
    let focused = state.read(cx).focus_handle(cx).contains_focused(window, cx);
    field_frame(focused, invalid, p)
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .child(Input::new(state).appearance(false).p_0().w_full().text_size(px(15.)).aria_label(label.into()))
}

/// Web `textarea.set-in`: the same paint with 8px 11px padding and 1.45 line height.
pub(crate) fn text_area(
    state: &Entity<TextareaState>,
    label: impl Into<SharedString>,
    invalid: bool,
    p: Palette,
    window: &Window,
    cx: &App,
) -> Div {
    let focused = state.read(cx).focus_handle(cx).contains_focused(window, cx);
    // No padding here: the editor already insets its text 10/8 px, so with the 1px edge it lands at the web's 11/8.
    field_frame(focused, invalid, p)
        .child(
            Textarea::new(state)
                .appearance(false)
                .p_0()
                .w_full()
                .text_size(px(15.))
                .line_height(px(21.75))
                .aria_label(label.into()),
        )
}
