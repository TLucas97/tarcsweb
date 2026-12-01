use super::{Row, toggle_disclosure, working::WorkingClock};
use crate::{
    protocol::{AdvisorBilling, AdvisorState, ServerEvent},
    shell::Desktop,
    theme::{CODE_FONT, TypeRole},
};
use gpui::{
    AnyElement, Entity, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};

impl Desktop {
    pub(super) fn render_advisor(
        &self,
        row: &Row,
        index: usize,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let Some(ServerEvent::Advisor {
            state,
            since,
            model,
            error,
            text,
            usage,
            billing,
            ..
        }) = row.advisor.as_deref()
        else {
            return div().into_any_element();
        };
        let live = *state == AdvisorState::Consulting;
        let failed = *state == AdvisorState::Unavailable;
        let key = "advisor-details";
        let open = !live && row.open.contains(key);
        let p = self.palette;
        let cost = |n: f64| {
            if n < 0.01 {
                format!("~${n:.3}")
            } else {
                format!("~${n:.2}")
            }
        };
        let billing = billing.as_ref().and_then(|billing| match billing {
            AdvisorBilling::Plan => Some(("plan", "Your plan")),
            AdvisorBilling::Credits => Some(("credits", "Usage credits")),
            _ => None,
        });
        let head = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .w_full()
            .px(px(12.))
            .py(px(7.))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(14.))
                    .children((0..9).map(|cell| {
                        div()
                            .absolute()
                            .left(px(1. + 4. * (cell % 3) as f32))
                            .top(px(1. + 4. * (cell / 3) as f32))
                            .size(px(2.5))
                            .rounded_full()
                            .bg(if failed && matches!(cell, 0 | 2 | 4 | 6 | 8) {
                                p.red
                            } else if live && matches!(cell, 3 | 5) {
                                p.accent
                            } else {
                                p.muted.opacity(0.22)
                            })
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.ink)
                    .child(row.text.clone()),
            )
            .when(live, |el| {
                el.child(WorkingClock {
                    since: *since,
                    stopwatch: true,
                    tiles: None,
                })
            })
            .children(usage.as_ref().filter(|_| !live).map(|u| {
                let tokens = u.input + u.output;
                div()
                    .font_family(CODE_FONT)
                    .text_color(p.muted)
                    .child(if tokens < 1000. {
                        format!("{tokens:.0} tokens")
                    } else {
                        format!("{:.1}k tokens", tokens / 1000.)
                    })
            }))
            .children(
                usage
                    .as_ref()
                    .and_then(|u| u.cost_usd)
                    .map(|n| div().flex_none().font_family(CODE_FONT).child(cost(n))),
            )
            .children(billing.map(|(tag, _)| {
                let (background, foreground) = if tag == "plan" {
                    (
                        p.appearance.color("--greenT").unwrap_or(p.soft),
                        p.appearance.color("--green").unwrap_or(p.muted),
                    )
                } else {
                    (
                        p.appearance.color("--coral-wash").unwrap_or(p.soft),
                        p.accent_text,
                    )
                };
                div()
                    .flex_none()
                    .rounded_full()
                    .bg(background)
                    .text_color(foreground)
                    .text_size(self.text_scale.size(TypeRole::Caption))
                    .px(px(7.))
                    .child(tag)
            }))
            .when(!live, |head| {
                head.child(super::DisclosureChevron {
                    open,
                    icon: gpui_component::IconName::ChevronDown,
                    degrees: 180.,
                    ms: 180,
                    size: 10.,
                })
            });
        let line = |label: &'static str, value: String| {
            div()
                .flex()
                .gap(px(8.))
                .child(div().w(px(70.)).text_color(p.muted).child(label))
                .child(value)
        };
        let id = row.id.clone();
        let desktop = entity.downgrade();
        div().id("advisor").role(Role::Group).aria_label(row.text.clone())
            .flex().flex_col().w_full().max_w(px(1000.)).overflow_hidden()
            .border_1().border_color(if live { p.accent.opacity(0.4) } else { p.line })
            .rounded(px(10.)).bg(p.surface).text_color(p.muted)
            .text_size(self.text_scale.size(TypeRole::Ui))
            .child(if live { head.into_any_element() } else {
                head.id(key).role(Role::Button).aria_label(row.text.clone()).aria_expanded(open)
                    .focusable().tab_stop(true).cursor_pointer().hover(move |el| el.bg(p.hover))
                    .on_click(move |_, _, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            toggle_disclosure(app, index, &id, &key.into(), cx)
                        });
                    }).into_any_element()
            })
            .when(open, |el| el.child(div().flex().flex_col().gap(px(4.))
                .px(px(14.)).py(px(10.)).border_t_1().border_color(p.line)
                .children(model.as_ref().map(|value| line("Model", value.clone())))
                .children(usage.as_ref().map(|u| div()
                    .child(line("Read", format!("{:.0} tokens · the whole conversation", u.input)))
                    .child(line("Wrote", format!("{:.0} tokens", u.output)))
                    .children(u.cost_usd.map(|n| line("Cost", format!("{} · estimate", cost(n)))))))
                .children(billing.map(|(_, label)| line("Billed to", label.to_owned())))
                .children(error.as_ref().map(|err| line("Error", err.clone())))
                .when(!failed, |body| body
                    .when(usage.is_none(), |body| body.child(line("Tokens", "Not reported".into())))
                    .child(div().text_color(p.muted).child(text.clone().unwrap_or_else(|| "The advice is encrypted. Claude reads it; the app can only show that it arrived.".into()))))))
            .into_any_element()
    }
}
