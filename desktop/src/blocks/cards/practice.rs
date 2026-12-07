use crate::i18n::{tr, trf};
// Practice mode's chat rows (web Rich.tsx PracticeRow and PracticeOffer): practice_open's card and practice_offer's chips.
use super::*;
use crate::protocol::{PracticeMark, ToolDetailPracticeConceptsItem};
use gpui_component::{Disableable as _, button::ButtonCustomVariant};

// The closing lines the spec names (`concept <id> "<title>": <mark>`), for a result that carries them as text.
pub(super) fn concept_rows(text: &str) -> Vec<(String, PracticeMark)> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("concept ")?;
            let (_, rest) = rest.split_once(" \"")?;
            let (title, mark) = rest.rsplit_once("\": ")?;
            let mark = match mark.trim() {
                "understood" => PracticeMark::Understood,
                "again" => PracticeMark::Again,
                "not-yet" => PracticeMark::NotYet,
                "skipped" => PracticeMark::Skipped,
                _ => return None,
            };
            Some((title.to_owned(), mark))
        })
        .collect()
}

// The block's card: one row per concept once it ends, and Back to practice while it runs.
#[derive(IntoElement)]
pub(super) struct PracticeRow {
    pub session: String,
    pub block: String,
    pub topic: String,
    pub concepts: Vec<ToolDetailPracticeConceptsItem>,
    // The tool result's closing rows (its practice field, or the spec's concept lines in its text).
    pub result_rows: Vec<(String, PracticeMark)>,
    pub error: Option<String>,
    pub palette: Palette,
    pub scale: TextScale,
    pub desktop: WeakEntity<Desktop>,
}

impl RenderOnce for PracticeRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let scale = self.scale;
        let (running, marks) = self.desktop.upgrade().map_or((false, None), |desktop| {
            let app = desktop.read(cx);
            (app.practice_running(&self.session, &self.block), app.practice_marks(&self.session, &self.block))
        });
        let rows = marks.unwrap_or(self.result_rows);
        let heading = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(9.))
            .flex_1()
            .child(div().font_family(crate::theme::CODE_FONT).text_color(p.muted).child("practice"))
            .child(div().min_w_0().truncate().child(self.topic.clone()));
        let body = match self.error {
            Some(error) => message(p, &error, true),
            None => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.))
                .px(px(14.))
                .pt(px(8.))
                .pb(px(12.))
                .when(!rows.is_empty(), |body| {
                    body.child(div().w_full().flex().flex_col().children(rows.iter().enumerate().map(|(index, (title, mark))| {
                        let (symbol, label) = crate::conversation::practice_mark_label(mark);
                        let tone = if *mark == PracticeMark::Understood {
                            p.appearance.color("--green").unwrap_or(p.accent_text)
                        } else {
                            p.muted
                        };
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_x(px(16.))
                            .py(px(7.))
                            .when(index + 1 < rows.len(), |row| row.border_b_1().border_color(p.line))
                            .child(div().min_w_0().text_size(scale.reading_size(TypeRole::Body)).child(title.clone()))
                            .child(
                                div()
                                    .flex()
                                    .text_color(tone)
                                    .child(div().min_w(px(16.)).mr(px(4.)).text_center().child(symbol))
                                    .child(label),
                            )
                    })))
                })
                .when(rows.is_empty(), |body| {
                    body.child(div().mt(px(4.)).flex().flex_wrap().gap(px(6.)).children(self.concepts.iter().map(|concept| {
                        div()
                            .px(px(10.))
                            .py(px(2.))
                            .rounded_full()
                            .border_1()
                            .border_color(p.line2)
                            .text_size(scale.reading_size(TypeRole::Meta))
                            .text_color(p.muted)
                            .child(concept.title.clone())
                    })))
                })
                .when(running, |body| {
                    let (desktop, block) = (self.desktop.clone(), self.block.clone());
                    body.child(
                        crate::conversation::practice_secondary("practice-row-open", tr("Back to practice"), p, cx).on_click(
                            move |_, window, cx| {
                                let _ = desktop.update(cx, |app, cx| app.reopen_practice(&block, window, cx));
                            },
                        ),
                    )
                }),
        };
        frame_with_heading(p, scale, self.topic, 560., body, [], heading)
    }
}

// practice_offer's chips: either opens practice mode at once in its wait state.
#[derive(IntoElement)]
pub(super) struct PracticeOffer {
    pub session: String,
    pub topic: String,
    pub title: String,
    pub questions: usize,
    pub palette: Palette,
    pub scale: TextScale,
    pub desktop: WeakEntity<Desktop>,
}

impl RenderOnce for PracticeOffer {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let enabled = self.desktop.upgrade().is_some_and(|desktop| {
            let app = desktop.read(cx);
            app.is_selected(&self.session) && app.can_write() && !app.practice_busy(&self.session)
        });
        let chip = |id: &'static str, label: String, check: bool, cx: &App| {
            let (desktop, session, topic, title) =
                (self.desktop.clone(), self.session.clone(), self.topic.clone(), self.title.clone());
            let questions = self.questions;
            // Web .pr-chip: a pill on --surface, the primary one on --fill.
            let (bg, fg, hover) = if check {
                (p.surface, p.ink, p.soft)
            } else {
                (p.fill, p.on_fill, p.appearance.color("--fill-hover").unwrap_or(p.fill))
            };
            Button::new(id)
                .cursor_pointer()
                .custom(ButtonCustomVariant::new(cx).color(bg).foreground(fg).hover(hover).active(hover))
                .bg(bg)
                .label(label)
                .h(px(40.))
                .px(px(16.))
                .rounded(px(20.))
                .when(check, |chip| chip.border_1().border_color(p.line2))
                .when(!enabled, |chip| chip.opacity(0.5))
                .disabled(!enabled)
                .on_click(move |_, window, cx| {
                    let (session, topic, title) = (session.clone(), topic.clone(), title.clone());
                    let _ = desktop
                        .update(cx, |app, cx| app.start_practice(session, topic, title, questions, check, window, cx));
                })
        };
        div()
            .id("practice-offer")
            .role(Role::Group)
            .aria_label(self.title.clone())
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .text_size(self.scale.size(TypeRole::Ui))
            .child(chip("practice-offer-start", trf("Practice this · {n} questions", &[("n", &self.questions)]), false, cx))
            .child(chip("practice-offer-check", tr("Check what I know").into(), true, cx))
    }
}
