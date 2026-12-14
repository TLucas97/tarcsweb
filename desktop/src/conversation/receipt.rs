use super::handoff::dur;
use crate::i18n::{tr, trf};
use crate::protocol::{ReceiptCheckStatus, TurnReceipt};
use crate::theme::Palette;
use gpui::{App, Div, IntoElement, Pixels, RenderOnce, Role, Window, div, prelude::*, px};
use std::rc::Rc;

#[derive(IntoElement)]
pub(super) struct Receipt {
    pub data: Rc<TurnReceipt>,
    pub palette: Palette,
    pub size: Pixels,
}

fn counts(p: Palette, add: f64, rm: f64) -> Div {
    div().flex().gap(px(5.)).flex_none()
        .child(div().text_color(p.appearance.color("--green").unwrap_or(p.muted)).child(format!("+{add}")))
        .child(div().text_color(p.red).child(format!("−{rm}")))
}

impl RenderOnce for Receipt {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let r = self.data;
        let state = window.use_keyed_state("receipt-open", cx, |_, _| false);
        let open = *state.read(cx);
        let n = r.files.len();
        let failed = r.checks.iter().filter(|c| c.status == ReceiptCheckStatus::Failed).count();
        let summary = div().id("receipt-summary").role(Role::Button).aria_expanded(open)
            .flex().flex_wrap().items_center().gap_x(px(12.)).cursor_pointer()
            .hover(|el| el.text_color(p.ink))
            .child(if open { "▾" } else { "▸" })
            .child(dur(r.ms))
            .child(if n == 1 { tr("1 file").to_owned() } else { trf("{n} files", &[("n", &n)]) })
            .child(counts(p, r.add, r.rm))
            .children(r.plan.as_ref().map(|plan| trf("Plan {done}/{total}", &[("done", &plan.done), ("total", &plan.total)])))
            .when(!r.checks.is_empty(), |el| el.child(trf("Checks {n}", &[("n", &r.checks.len())])))
            .when(failed > 0, |el| el.child(div().text_color(p.red).child(trf("{n} failed", &[("n", &failed)]))))
            .on_click(move |_, window, cx| {
                state.update(cx, |value, cx| {
                    *value = !*value;
                    cx.notify();
                });
                window.refresh();
            });
        let line = || div().flex().justify_between().pl(px(18.)).gap(px(12.));
        div().flex().flex_col().w_full().text_color(p.muted)
            .text_size(self.size).line_height(self.size * 1.6).child(summary)
            .when(open, |el| el
                .children(r.files.iter().map(|f| line()
                    .child(div().min_w_0().child(f.path.clone())).child(counts(p, f.add, f.rm))))
                .children(r.checks.iter().map(|c| {
                    let (label, color) = match c.status {
                        ReceiptCheckStatus::Passed => (tr("Passed"), p.appearance.color("--green").unwrap_or(p.muted)),
                        ReceiptCheckStatus::Failed => (tr("Failed"), p.red),
                        _ => (tr("Ran"), p.muted),
                    };
                    line().child(c.command.clone()).child(div().text_color(color).child(label))
                })))
    }
}
