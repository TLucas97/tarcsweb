use super::{
    Row,
    images::{ConversationImage, ViewerTrigger},
    markdown::{markdown_view, thumbnail_size},
    rows::Kind,
};
use crate::{
    blocks::bind_card_ctrl_enter,
    dock::{basename, chrome_icon},
    dock::led::{Led, LedPattern},
    i18n::{tr, trf},
    panels::pairing::{controls, pair_icon},
    protocol::{
        Attachment, ClientMessage, DockState, FileKind,
        pairing::{DraftState, PairDraft, PairOpenOptions},
    },
    shell::Desktop,
    theme::{Palette, TypeRole, dialog::{self as kit, KitDisabled as _}},
};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, RenderOnce, Role, SharedString, StatefulInteractiveElement,
    Styled, StyledImage as _, Task, WeakEntity, Window,
    div, img, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{InputEvent, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit_assets::IconName;
use std::{cell::RefCell, collections::VecDeque, time::Duration};

const TEXT_LIMIT: usize = 16_000;

#[derive(Default)]
pub(crate) struct PairDraftEditors(RefCell<VecDeque<Entity<DraftEditor>>>);

impl Desktop {
    pub(crate) fn retarget_pair_draft(
        &mut self,
        session: &str,
        id: &str,
        target: Option<String>,
        open: Option<PairOpenOptions>,
    ) -> bool {
        if !self.is_selected(session) || !self.can_write() {
            return false;
        }
        if !self.store.active.transcript.lookup(Kind::PairDraft, id)
            .and_then(|index| self.store.active.transcript.rows[index].pair_draft.as_ref())
            .is_some_and(|draft| draft.state == DraftState::Pending && draft.open.is_some() == open.is_some())
        {
            return false;
        }
        self.request(ClientMessage::PairRetarget {
            session_id: session.to_owned(), id: id.to_owned(), target, open,
        })
    }

    pub(crate) fn pair_draft_focused(&self, window: &Window, cx: &App) -> bool {
        self.pair_drafts.0.borrow().iter().any(|editor| {
            editor
                .read(cx)
                .input
                .focus_handle(cx)
                .contains_focused(window, cx)
        })
    }

    pub(super) fn render_pair_card(
        &self,
        row: &Row,
        index: usize,
        width: Pixels,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let width = width.min(px(760.)).max(px(0.));
        let meta = self.text_scale.reading_size(TypeRole::Meta);
        if let Some(draft) = &row.pair_draft {
            if draft.state == DraftState::Pending {
                return DraftCard {
                    desktop: entity.downgrade(),
                    session: self.store.current.clone().unwrap_or_default(),
                    draft: (**draft).clone(),
                    width,
                }
                .into_any_element();
            }
            if draft.state == DraftState::Discarded {
                return gpui::Empty.into_any_element();
            }
            let name = self
                .peer_name_account(&draft.target)
                .0
                .unwrap_or(&draft.name);
            let failed = draft.state == DraftState::Failed;
            let label = match draft.state {
                DraftState::Failed => tr("Not sent").to_owned(),
                DraftState::Queued => trf("Queued for {name}", &[("name", &name)]),
                DraftState::Held => trf("Waiting for {name}'s handoff", &[("name", &name)]),
                _ if draft.auto == Some(true) && draft.open.is_some() => trf("Opened {name}", &[("name", &name)]),
                _ => trf("Sent to {name}", &[("name", &name)]),
            };
            let ink = if failed { p.red } else { p.muted };
            if draft.auto == Some(true) {
                let expanded = row.open.contains("pair-auto-message");
                let id = row.id.clone();
                let desktop = entity.downgrade();
                let toggle = tr(if expanded { "Collapse" } else { "Expand" });
                return frame(p, width)
                    .child(Button::new("pair-auto-message").ghost().cursor_pointer()
                        .w_full().justify_start().px(px(12.)).gap(px(8.)).text_size(meta).text_color(ink)
                        .child(pair_icon())
                        .child(div().min_w_0().truncate().child(label))
                        .child(div().ml_auto().child(chrome_icon(if expanded { IconName::ChevronUp } else { IconName::ChevronDown })))
                        .tooltip(toggle)
                        .on_click(move |_, _, cx| {
                            let _ = desktop.update(cx, |app, cx| {
                                if let Some(row) = app.store.active.transcript.rows.get_mut(index).filter(|row| row.id == id) {
                                    let key = "pair-auto-message".into();
                                    if !row.open.remove(&key) {
                                        row.open.insert(key);
                                    }
                                    app.list.remeasure_items(index..index + 1);
                                    cx.notify();
                                }
                            });
                        }))
                    .when(expanded, |card| card
                        .children(draft.error.clone().map(|error| div().px(px(14.)).text_size(meta).text_color(p.red).child(error)))
                        .child(self.pair_content(row, index, false, entity))
                        .children(draft_files(&draft.files, self.web_url().as_deref(), &entity.downgrade(), p, meta)))
                    .into_any_element();
            }
            return frame(p, width)
                .child(
                    header(p, meta, false)
                        .child(pair_icon().text_color(ink))
                        .child(div().text_color(ink).child(label))
                        .children(
                            draft
                                .error
                                .as_ref()
                                .filter(|_| failed)
                                .map(|error| div().min_w_0().child(error.clone())),
                        ),
                )
                .child(self.pair_content(row, index, true, entity))
                .children(draft_files(
                    &draft.files,
                    self.web_url().as_deref(),
                    &entity.downgrade(),
                    p,
                    meta,
                ))
                .into_any_element();
        }
        let Some(result) = &row.pair_result else {
            return gpui::Empty.into_any_element();
        };
        let name = self
            .peer_name_account(&result.target)
            .0
            .unwrap_or(&result.name);
        let target = result.target.clone();
        let desktop = entity.downgrade();
        let report = SharedString::from(result.text.clone());
        let scale = self.text_scale.multiplier();
        let summary: Vec<_> = match &result.summary {
            Some(summary) => summary.iter().map(String::as_str).take(3).collect(),
            None => result.text.lines().map(str::trim).filter(|line| !line.is_empty()).take(3).collect(),
        };
        let title = trf(if result.ok { "{name} finished" } else { "{name} stopped" }, &[("name", &name)]);
        frame(p, width)
            .child(
                header(p, meta, false)
                    .child(Led::new(
                        "pair-result-led",
                        if result.ok {
                            LedPattern::Check
                        } else {
                            LedPattern::Fault
                        },
                        if result.ok { p.accent } else { p.red },
                        p.faint.opacity(0.4),
                        false,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(title),
                    ),
            )
            .when(!summary.is_empty(), |card| card.child(
                div().px(px(14.)).pt(px(8.)).flex().flex_col().gap(px(3.))
                    .text_size(self.text_scale.reading_size(TypeRole::Ui)).text_color(p.ink)
                    .children(summary.into_iter().map(|point| div().flex().gap(px(7.))
                        .child(div().flex_none().text_color(p.muted).child("•"))
                        .child(div().flex_1().min_w_0().child(point.to_owned()))))
            ))
            .child(div().flex().flex_wrap().gap(px(6.)).px(px(9.)).py(px(7.))
                .child(kit::secondary_button("pair-result-report", tr("Full report"), p)
                    .h(px(32.)).text_size(meta)
                    .on_click(move |_, window, cx| {
                        let report = report.clone();
                        window.open_dialog(cx, move |dialog, window, cx| {
                            kit::compact_frame(dialog, 800., p, window, cx)
                                .on_ok(|_, _, _| false)
                                .child(kit::titled_body(tr("Full report"), p).child(
                                    div().id("linked-report").role(Role::Document)
                                        .aria_label(tr("Full report"))
                                        .max_h(window.viewport_size().height * 0.7).overflow_y_scroll()
                                        .child(markdown_view("linked-report-text", report.clone(), p, scale)),
                                ))
                        });
                    }))
                .child(kit::secondary_button("pair-result-open", tr("Open session"), p)
                    .h(px(32.)).text_size(meta)
                    .child(chrome_icon(IconName::ExternalLink).size(px(12.)))
                    .on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| app.open_session(target.clone(), window, cx));
                    })))
            .into_any_element()
    }

    fn pair_content(
        &self,
        row: &Row,
        index: usize,
        truncate: bool,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scale = self.text_scale.multiplier();
        let long = truncate && (row.text.encode_utf16().count() > 1200 || row.text.splitn(13, '\n').count() > 12);
        let expanded = row.open.contains("pair-content");
        let content = div()
            .w_full()
            .child(markdown_view(SharedString::from(format!("pair-content-{}", row.id)), row.text.clone(), p, scale));
        let desktop = entity.downgrade();
        let id = row.id.clone();
        div()
            .flex()
            .flex_col()
            .items_start()
            .pl(px(14.))
            .pr(px(14.))
            .pt(px(10.))
            .pb(px(12.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .when(long && !expanded, |el| el.max_h(px(220.)).overflow_hidden())
                    .child(content)
                    .when(long && !expanded, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(56.))
                                .bg(gpui::linear_gradient(
                                    180.,
                                    gpui::linear_color_stop(p.surface.opacity(0.), 0.),
                                    gpui::linear_color_stop(p.surface, 1.),
                                )),
                        )
                    }),
            )
            .when(long, |body| {
                body.child(
                    Button::new("pair-content-toggle")
                        .ghost()
                        .cursor_pointer()
                        .h(px(20.))
                        .mt(px(4.))
                        .ml(px(-7.))
                        .px(px(7.))
                        .text_size(self.text_scale.reading_size(TypeRole::Meta))
                        .text_color(p.muted)
                        .label(tr(if expanded { "Show less" } else { "Show all" }))
                        .on_click(move |_, _, cx| {
                            let _ = desktop.update(cx, |app, cx| {
                                let Some(row) = app
                                    .store
                                    .active
                                    .transcript
                                    .rows
                                    .get_mut(index)
                                    .filter(|row| row.id == id)
                                else {
                                    return;
                                };
                                let key = "pair-content".into();
                                if !row.open.remove(&key) {
                                    row.open.insert(key);
                                }
                                app.list.remeasure_items(index..index + 1);
                                cx.notify();
                            });
                        }),
                )
            })
            .into_any_element()
    }
}

fn frame(p: Palette, width: Pixels) -> gpui::Div {
    div()
        .w(width)
        .max_w_full()
        .flex()
        .flex_col()
        .min_w_0()
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .overflow_hidden()
        .bg(p.surface)
}

fn draft_files(
    files: &[Attachment],
    web_url: Option<&str>,
    desktop: &WeakEntity<Desktop>,
    p: Palette,
    meta: Pixels,
) -> Option<gpui::Div> {
    if files.is_empty() {
        return None;
    }
    let chips = files.iter().enumerate().map(|(index, file)| {
        let image = file
            .src
            .as_deref()
            .and_then(|src| Some((src, ConversationImage::attachment(src, web_url)?)));
        let Some((src, image)) = image else {
            let kind = match file.kind {
                FileKind::Image => tr("Image"),
                FileKind::Pdf => "PDF",
                _ => tr("Text"),
            };
            return div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .max_w(px(260.))
                .px(px(10.))
                .rounded(px(8.))
                .bg(p.soft)
                .text_size(meta)
                .text_color(p.ink)
                .child(div().min_w_0().truncate().child(file.name.clone()))
                .child(div().flex_none().text_color(p.muted).child(kind))
                .into_any_element();
        };
        let width =
            thumbnail_size(src, 120.).map_or(180., |(w, h)| (120. * w / h).clamp(64., 280.));
        let name = SharedString::from(file.name.clone());
        let desktop = desktop.clone();
        ViewerTrigger(
            (SharedString::from(format!("pair-file-{src}")), index).into(),
            Button::new(("pair-file", index))
                .ghost()
                .cursor_pointer()
                .w(px(width))
                .h(px(120.))
                .p_0()
                .accessibility_label(name.clone())
                .tooltip(name.clone())
                .child(
                    img(image.thumbnail())
                        .size_full()
                        .rounded(px(8.))
                        .object_fit(gpui::ObjectFit::Cover)
                        .with_fallback(|| div().child(tr("Image unavailable")).into_any_element()),
                )
                .on_click(move |_, window, cx| {
                    image.open(name.clone(), desktop.clone(), window, cx)
                }),
        )
        .into_any_element()
    });
    Some(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .px(px(14.))
            .pb(px(12.))
            .children(chips),
    )
}

/// Web `.pair-brief`: what the draft covers, its skills, the skill search and what the agent added.
fn draft_brief(brief: &crate::protocol::pairing::PairBrief, p: Palette, meta: Pixels) -> gpui::Div {
    let section = |title: &'static str, color: gpui::Hsla, items: Vec<String>| {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().text_color(p.muted).font_weight(FontWeight::MEDIUM).child(tr(title).to_owned()))
            .children(items.into_iter().map(move |item| {
                div().flex().gap(px(6.)).child(div().flex_none().text_color(color).child("•")).child(div().flex_1().min_w_0().child(item))
            }))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(14.))
        .pt(px(10.))
        .pb(px(12.))
        .border_t_1()
        .border_color(p.line)
        .text_size(meta)
        .text_color(p.ink)
        .child(section("Covers", p.muted, brief.points.clone()))
        .when(!brief.skills.is_empty(), |el| {
            el.child(section("Skills", p.muted, brief.skills.iter().map(|s| format!("{}: {}", s.name, s.why)).collect()))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(p.muted).font_weight(FontWeight::MEDIUM).child(tr("Skill search").to_owned()))
                .child(brief.search.clone()),
        )
        .when(!brief.added.is_empty(), |el| el.child(section("Added by the agent", p.accent, brief.added.clone())))
}

fn header(p: Palette, meta: Pixels, pending: bool) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .gap(px(12.))
        .px(px(12.))
        .py(px(7.))
        .text_size(meta)
        .text_color(p.muted)
        .border_b_1()
        .border_color(if pending { p.line } else { p.soft })
        .bg(surface_2(p))
}

fn surface_2(p: Palette) -> gpui::Hsla {
    p.appearance.color("--surface2").unwrap_or(p.surface)
}

#[derive(IntoElement)]
struct DraftCard {
    desktop: WeakEntity<Desktop>,
    session: String,
    draft: PairDraft,
    width: Pixels,
}

impl RenderOnce for DraftCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(desktop) = self.desktop.upgrade() else {
            return div();
        };
        let editor = {
            let mut editors = desktop.read(cx).pair_drafts.0.borrow_mut();
            let index = editors.iter().position(|editor| {
                let editor = editor.read(cx);
                editor.session == self.session && editor.draft.id == self.draft.id
            });
            index.and_then(|index| editors.remove(index))
        };
        // A draft that came back unsent has news (its error) for the kept editor.
        if let Some(editor) = &editor {
            let draft = self.draft.clone();
            editor.update(cx, |editor, _| editor.draft = draft);
        }
        let editor = editor.unwrap_or_else(|| {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 24)
                    .default_value(self.draft.text.clone())
            });
            cx.new(|cx: &mut Context<DraftEditor>| {
                cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                    if matches!(
                        event,
                        InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                    ) {
                        cx.notify();
                    }
                })
                .detach();
                DraftEditor {
                    input,
                    desktop: self.desktop,
                    session: self.session,
                    draft: self.draft,
                    answer: None,
                    show_details: false,
                    editing: false,
                    expanded: false,
                }
            })
        });
        let mut editors = desktop.read(cx).pair_drafts.0.borrow_mut();
        editors.push_front(editor.clone());
        editors.truncate(30);
        div().w(self.width).max_w_full().child(editor)
    }
}

struct DraftEditor {
    input: Entity<TextareaState>,
    desktop: WeakEntity<Desktop>,
    session: String,
    draft: PairDraft,
    answer: Option<Task<()>>,
    show_details: bool,
    // The textarea instead of the rendered Markdown.
    editing: bool,
    expanded: bool,
}

impl DraftEditor {
    // The list caches row heights; a body that changes size asks for a new measure.
    fn remeasure(&self, cx: &mut Context<Self>) {
        let _ = self.desktop.update(cx, |app, cx| {
            if app.is_selected(&self.session)
                && let Some(index) = app.store.active.transcript.lookup(Kind::PairDraft, &self.draft.id)
            {
                app.list.remeasure_items(index..index + 1);
                cx.notify();
            }
        });
        cx.notify();
    }

    fn answer(&mut self, send: bool, cx: &mut Context<Self>) {
        if self.answer.is_some() {
            return;
        }
        let text = self.input.read(cx).value();
        let text = text.trim();
        if send && (text.is_empty() || text.encode_utf16().count() > TEXT_LIMIT) {
            return;
        }
        let session_id = self.session.clone();
        let id = self.draft.id.clone();
        let delivered = self
            .desktop
            .update(cx, |app, cx| {
                if !app.is_selected(&session_id)
                    || !app.can_write()
                    || !app
                        .store
                        .active
                        .transcript
                        .lookup(Kind::PairDraft, &id)
                        .and_then(|index| {
                            app.store.active.transcript.rows[index].pair_draft.as_ref()
                        })
                        .is_some_and(|draft| draft.state == DraftState::Pending)
                {
                    return false;
                }
                let sent = app.request(if send {
                    ClientMessage::PairSend {
                        session_id,
                        id,
                        text: text.to_owned(),
                    }
                } else {
                    ClientMessage::PairDiscard { session_id, id }
                });
                if !sent {
                    cx.notify();
                }
                sent
            })
            .unwrap_or(false);
        if delivered {
            if self.editing {
                self.editing = false;
                self.remeasure(cx);
            }
            self.answer = Some(cx.spawn(async move |editor, cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = editor.update(cx, |editor, cx| {
                    editor.answer = None;
                    cx.notify();
                });
            }));
            cx.notify();
        }
    }
}

impl DraftEditor {
    /// The draft as Markdown, folded past the length the sent card folds at.
    fn rendered(&self, text: &SharedString, p: Palette, scale: f32, meta: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let long = text.encode_utf16().count() > 1200 || text.splitn(13, '\n').count() > 12;
        let folded = long && !self.expanded;
        div()
            .flex()
            .flex_col()
            .items_start()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(12.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .when(folded, |el| el.max_h(px(220.)).overflow_hidden())
                    .child(markdown_view(SharedString::from(format!("pair-draft-md-{}", self.draft.id)), text.clone(), p, scale))
                    .when(folded, |el| {
                        el.child(div().absolute().bottom_0().left_0().right_0().h(px(56.)).bg(gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(p.surface.opacity(0.), 0.),
                            gpui::linear_color_stop(p.surface, 1.),
                        )))
                    }),
            )
            .when(long, |body| {
                body.child(
                    Button::new("pair-draft-fold")
                        .ghost()
                        .cursor_pointer()
                        .h(px(20.))
                        .mt(px(4.))
                        .ml(px(-7.))
                        .px(px(7.))
                        .text_size(meta)
                        .text_color(p.muted)
                        .label(tr(if self.expanded { "Show less" } else { "Show all" }))
                        .on_click(cx.listener(|editor, _, _, cx| {
                            editor.expanded = !editor.expanded;
                            editor.remeasure(cx);
                        })),
                )
            })
            .into_any_element()
    }
}

impl Render for DraftEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(desktop) = self.desktop.upgrade() else {
            return div();
        };
        let app = desktop.read(cx);
        let p = app.palette;
        let web_url = app.web_url();
        let scale = app.text_scale.multiplier();
        let meta = app.text_scale.reading_size(TypeRole::Meta);
        let ui = app.text_scale.reading_size(TypeRole::Ui);
        let (name, target_account) = app.peer_name_account(&self.draft.target);
        let name = name.unwrap_or(&self.draft.name);
        let opens = self.draft.open.is_some();
        let account = match &self.draft.open {
            Some(open) => {
                let id = app.linked_account_id(&open.folder, open.account.as_deref());
                Some(app.linked_account_label(id))
            }
            None => target_account.or(self.draft.account.as_deref()),
        }.map(str::to_owned);
        let label = self.draft.open.as_ref().map_or_else(
            || trf("To · {name}", &[("name", &name)]),
            |open| trf("New linked session · {folder}", &[("folder", &basename(&open.folder))]),
        );
        let busy = app
            .store
            .roster
            .iter()
            .find(|row| row.id == self.draft.target)
            .is_some_and(|row| matches!(row.state, DockState::Working | DockState::Waiting));
        let disabled = self.answer.is_some() || !app.can_write();
        let targets: Vec<_> = app.store.selected().map_or(&[][..], controls).iter()
            .filter(|id| **id != self.draft.target)
            .map(|id| (id.clone(), app.peer_name_account(id).0.unwrap_or_else(|| tr("Session")).to_owned()))
            .collect();
        let destination = Button::new("pair-draft-destination").ghost().cursor_pointer()
            .h(px(26.)).px(px(7.)).min_w_0().rounded(px(6.)).border_1().border_color(p.line)
            .text_size(meta).text_color(p.ink)
            .accessibility_label(label.clone())
            .tooltip(tr("Change destination"))
            .kit_disabled(disabled)
            .child(div().min_w_0().truncate().child(label))
            .child(chrome_icon(IconName::ChevronDown).size(px(11.)));
        let destination = if let Some(open) = &self.draft.open {
            Desktop::linked_popup(
                "pair-draft-open-popover", destination, Some((&self.draft.id, open)),
                gpui::Anchor::TopLeft, self.desktop.clone(),
            ).into_any_element()
        } else {
            let desktop = self.desktop.clone();
            let session = self.session.clone();
            let id = self.draft.id.clone();
            destination.disabled(disabled || targets.is_empty())
                .dropdown_menu(move |mut menu, _, _| {
                    for (target, name) in &targets {
                        let (desktop, session, id, target) = (desktop.clone(), session.clone(), id.clone(), target.clone());
                        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                            let _ = desktop.update(cx, |app, _| {
                                app.retarget_pair_draft(&session, &id, Some(target.clone()), None);
                            });
                        }));
                    }
                    menu
                }).into_any_element()
        };
        let points = self.draft.brief.as_ref().map_or(0, |brief| brief.points.len());
        let files = self.draft.files.len();
        let only_images = files > 0 && self.draft.files.iter().all(|file| file.kind == FileKind::Image);
        // Zero counts stay out, as on the web.
        let counts = [
            (points > 0).then(|| trf(if points == 1 { "{n} point" } else { "{n} points" }, &[("n", &points)])),
            (files > 0).then(|| trf(match (only_images, files) {
                (true, 1) => "{n} image",
                (true, _) => "{n} images",
                (false, 1) => "{n} file",
                (false, _) => "{n} files",
            }, &[("n", &files)])),
        ].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let text = self.input.read(cx).value();
        let can_send = !disabled
            && !text.trim().is_empty()
            && text.trim().encode_utf16().count() <= TEXT_LIMIT;
        let focus = self.input.focus_handle(cx);
        let editor = cx.entity().downgrade();
        bind_card_ctrl_enter(
            format!("pair-draft:{}:{}", self.session, self.draft.id),
            &focus,
            cx,
            move |_, cx| {
                let _ = editor.update(cx, |editor, cx| editor.answer(true, cx));
            },
        );
        let mut card = frame(p, px(760.)).w_full();
        if focus.contains_focused(window, cx) {
            card = card.border_color(p.muted);
        }
        card.child(
            header(p, meta, true)
                .child(div().flex_1().min_w_0().flex().items_center().child(destination))
                .children(account.map(|name| div().min_w_0().truncate().child(name)))
                .child(Button::new("pair-draft-details").ghost().cursor_pointer()
                    .flex_none().h(px(26.)).px(px(7.)).text_size(meta).text_color(p.muted)
                    .label(if counts.is_empty() { tr("Details").to_owned() } else { counts }).disabled(self.draft.brief.is_none() && files == 0)
                    .on_click(cx.listener(|editor, _, _, cx| {
                        editor.show_details = !editor.show_details;
                        editor.remeasure(cx);
                    }))),
        )
        .child(if self.editing && !disabled {
            div().mx(px(12.)).my(px(8.)).px(px(8.)).py(px(4.))
                .rounded(px(8.)).border_1().border_color(p.line).bg(p.bg).child(
                Textarea::new(&self.input)
                    .appearance(false)
                    .p_0()
                    .w_full()
                    .text_size(px(16. * scale))
                    .line_height(px(24. * scale))
                    .aria_label(tr(if opens { "Handoff" } else { "Message" })),
            ).into_any_element()
        } else {
            self.rendered(&text, p, scale, meta, cx)
        })
        .when(self.show_details, |card| card
            .children(self.draft.brief.as_ref().map(|brief| draft_brief(brief, p, meta)))
            .children(draft_files(&self.draft.files, web_url.as_deref(), &self.desktop, p, meta)))
        .children(self.draft.error.clone().map(|error| {
            div()
                .flex()
                .gap(px(4.))
                .px(px(14.))
                .pb(px(10.))
                .text_size(meta)
                .text_color(p.muted)
                .child(div().flex_none().text_color(p.red).child(tr("Not sent")))
                .child(div().flex_1().min_w_0().child(error))
        }))
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .items_center()
                .pl(px(14.))
                .pr(px(10.))
                .py(px(8.))
                .border_t_1()
                .border_color(p.line)
                .bg(surface_2(p))
                .children(self.draft.open.as_ref().filter(|open| open.worktree).map(|_| {
                    div().mr_auto().text_size(meta).text_color(p.muted).child(tr("Own worktree"))
                }))
                .child(
                    Button::new("pair-edit")
                        .ghost()
                        .cursor_pointer()
                        .h(px(32.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.line)
                        .text_size(ui)
                        .text_color(p.ink)
                        .label(tr(if self.editing { "Done editing" } else { "Edit" }))
                        .kit_disabled(disabled)
                        .on_click(cx.listener(|editor, _, window, cx| {
                            editor.editing = !editor.editing;
                            if editor.editing {
                                editor.input.focus_handle(cx).focus(window, cx);
                            }
                            editor.remeasure(cx);
                        })),
                )
                .child(
                    Button::new("pair-discard")
                        .ghost()
                        .cursor_pointer()
                        .h(px(28.))
                        .px(px(7.))
                        .text_size(ui)
                        .text_color(p.muted)
                        .accessibility_label(tr("Discard"))
                        .tooltip(tr("Discard"))
                        .child(chrome_icon(IconName::Close).size(px(13.)))
                        .kit_disabled(disabled)
                        .on_click(cx.listener(|editor, _, _, cx| editor.answer(false, cx))),
                )
                .child(
                    Button::new("pair-submit")
                        .cursor_pointer()
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(p.fill)
                                .foreground(p.on_fill)
                                .hover(p.fill)
                                .active(p.fill),
                        )
                        .h(px(32.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .gap(px(6.))
                        .bg(p.fill)
                        .border_color(p.fill)
                        .text_color(p.on_fill)
                        .text_size(ui)
                        .label(tr(if opens { "Open session" } else if busy { "Queue" } else { "Send" }))
                        .kit_disabled(!can_send)
                        .child("↑")
                        .on_click(cx.listener(|editor, _, _, cx| editor.answer(true, cx))),
                ),
        )
    }
}
