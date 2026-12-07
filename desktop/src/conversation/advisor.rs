use crate::i18n::{tr, trf};
use super::{Row, toggle_disclosure, working::WorkingClock};
use crate::{
    dock::led::{Led, LedPattern},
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
        let label = tr(match state {
            AdvisorState::Consulting => "Consulting Fable",
            AdvisorState::Reviewed => "Fable reviewed the work",
            AdvisorState::Declined => "Fable declined to advise",
            _ if error.as_deref() == Some("stopped") => "Fable consult stopped",
            _ => "Fable unavailable",
        });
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
            AdvisorBilling::Plan => Some(("plan", tr("Your plan"))),
            AdvisorBilling::Credits => Some(("credits", tr("Usage credits"))),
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
                Led::new(
                    row.id.clone(),
                    if live { LedPattern::Think } else if failed { LedPattern::Fault } else { LedPattern::Calm },
                    if failed { p.red } else { p.accent },
                    p.muted.opacity(0.22),
                    live && self.window_visible && !self.lite_mode(),
                ).in_slot(14.),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.ink)
                    .child(label),
            )
            .when(live, |el| {
                el.child(WorkingClock {
                    since: *since,
                    stopwatch: false,
                    tiles: None,
                })
            })
            .children(usage.as_ref().filter(|_| !live).map(|u| {
                let tokens = u.input + u.output;
                div()
                    .font_family(CODE_FONT)
                    .text_color(p.muted)
                    .child(if tokens < 1000. {
                        trf("{n} tokens", &[("n", &format_args!("{tokens:.0}"))])
                    } else {
                        trf("{n}k tokens", &[("n", &format_args!("{:.1}", tokens / 1000.))])
                    })
            }))
            .children(
                usage
                    .as_ref()
                    .and_then(|u| u.cost_usd)
                    .map(|n| div().flex_none().font_family(CODE_FONT).child(cost(n))),
            )
            .children(error.as_ref().filter(|error| failed && *error != "stopped").map(|error| {
                div().min_w_0().max_w(px(240.)).truncate()
                    .font_family(CODE_FONT).child(error.clone())
            }))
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
                    .text_size(self.text_scale.reading_size(TypeRole::Caption))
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
                .gap(px(18.))
                .child(div().flex_none().w(px(52.)).text_color(p.muted).child(label))
                .child(div().min_w_0().text_color(p.ink).child(value))
        };
        let id = row.id.clone();
        let desktop = entity.downgrade();
        div().id("advisor").role(Role::Group).aria_label(label)
            .flex().flex_col().w_full().max_w(px(1000.)).overflow_hidden()
            .border_1().border_color(if live { p.accent.opacity(0.4) } else { p.line })
            .rounded(px(10.)).bg(p.surface).text_color(p.muted)
            .text_size(self.text_scale.reading_size(TypeRole::Ui))
            .child(if live { head.into_any_element() } else {
                head.id(key).role(Role::Button).aria_label(label).aria_expanded(open)
                    .focusable().tab_stop(true).cursor_pointer().hover(move |el| el.bg(p.hover))
                    .on_click(move |_, _, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            toggle_disclosure(app, index, &id, &key.into(), cx)
                        });
                    }).into_any_element()
            })
            .when(open, |el| el.child(div().flex().flex_col().gap(px(5.))
                .px(px(14.)).pt(px(10.)).pb(px(12.)).border_t_1().border_color(p.line)
                .children(model.as_ref().map(|value| line(tr("Model"), crate::composer::label_model(value))))
                .children(usage.as_ref().map(|u| div().flex().flex_col().gap(px(5.))
                    .child(line(tr("Read"), trf("{n} tokens · the whole conversation", &[("n", &format_args!("{:.0}", u.input))])))
                    .child(line(tr("Wrote"), trf("{n} tokens", &[("n", &format_args!("{:.0}", u.output))])))
                    .children(u.cost_usd.map(|n| line(tr("Cost"), trf("{cost} · estimate", &[("cost", &cost(n))]))))))
                .children(billing.map(|(_, label)| line(tr("Billed to"), label.to_owned())))
                .children(error.as_ref().map(|err| line(tr("Error"), err.clone())))
                .when(!failed, |body| body
                    .when(usage.is_none(), |body| body.child(line(tr("Tokens"), tr("Not reported").into())))
                    .children(text.as_ref().map(|advice| {
                        div().mt(px(5.)).px(px(10.)).py(px(8.)).rounded(px(8.))
                            .bg(p.soft).text_color(p.ink).child(advice.clone())
                    })))))
            .into_any_element()
    }
}
