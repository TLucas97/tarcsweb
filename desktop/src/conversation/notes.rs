use crate::i18n::{tr, trf};
use crate::{
    protocol::{ClientMessage, GroupState, SessionSummary},
    shell::Desktop,
    theme::{Palette, TypeRole},
};
use gpui::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Role, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Icon,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};

type NoteParts<'a> = (&'a SessionSummary, &'a GroupState, Option<&'a String>, Option<String>);

impl Desktop {
    fn group_note_parts(&self) -> Option<NoteParts<'_>> {
        let selected = self.store.selected()?;
        let group_id = &selected.group.as_ref()?.id;
        let group = self.store.groups.iter().find(|item| item.id == *group_id)?;
        let summary = self
            .store
            .group_summaries
            .get(&selected.id)
            .filter(|text| !text.trim().is_empty());
        let cleanup = group
            .cleanup_at
            .filter(|_| group.cleanup_notice)
            .and_then(super::local_time::month_day);
        (summary.is_some() || cleanup.is_some()).then_some((selected, group, summary, cleanup))
    }

    /// A group note or handoff card ends the conversation; the shell keeps the heads-up row clear of it.
    pub(crate) fn has_footer_card(&self) -> bool {
        self.group_note_parts().is_some()
            || self
                .store
                .current
                .as_ref()
                .and_then(|id| self.store.notifications.get(id))
                .is_some_and(|notices| notices.handoff.is_some())
    }

    pub(super) fn render_group_notes(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let (selected, group, summary, cleanup) = self.group_note_parts()?;
        let palette = self.palette;
        let scale = self.text_scale.multiplier();
        let frame = |id, heading, excerpt: String, hint, action| {
            div()
                .id(id)
                .role(Role::Note)
                .aria_label(heading)
                .mx(px(16.))
                .my(px(4.))
                .px(px(12.))
                .py(px(6.))
                .max_w(px(720.))
                .rounded(px(8.))
                .border_1()
                .border_color(palette.line)
                .bg(palette.surface)
                .flex()
                .items_center()
                .gap(px(9.))
                // The web GroupIcon; Lucide's users icon is not bundled.
                .child(gpui_component::Icon::empty().data(GROUP_ICON.as_bytes()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
                                .child(div().truncate().child(excerpt)),
                        )
                        .child(
                            div()
                                .text_color(palette.muted)
                                .text_size(px(12. * scale))
                                .child(hint),
                        ),
                )
                .child(action)
        };
        let session = selected.id.clone();
        let keep_id = group.id.clone();
        Some(
            div()
                .flex()
                .flex_col()
                .children(summary.map(|summary| {
                    let named = summary
                        .lines()
                        .map(|line| {
                            let Some((id, rest)) = line
                                .strip_prefix('[')
                                .and_then(|line| line.split_once("] "))
                            else {
                                return line.to_owned();
                            };
                            let name = std::iter::once(&group.main)
                                .chain(&group.children)
                                .find(|member| {
                                    member.id == id || member.saved_id.as_deref() == Some(id)
                                })
                                .map_or(tr("Former session"), |member| member.name.as_str());
                            format!("**{name}:** {rest}")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let excerpt = named
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or_default()
                        .replace("**", "");
                    let text: gpui::SharedString = super::markdown::typed_source(&named).into();
                    frame(
                        "group-summary",
                        tr("Shared summary"),
                        excerpt,
                        tr("Added since you last read it"),
                        super::action("read-group-summary", "Read the shared summary")
                            .label(tr("Read##verb"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if app.is_selected(&session) {
                                    app.store.group_summaries.remove(&session);
                                    super::open_reader(
                                        tr("Shared group summary"),
                                        text.clone(),
                                        palette,
                                        scale,
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                }
                            })),
                    )
                }))
                .children(cleanup.map(|date| {
                    frame(
                        "group-cleanup",
                        tr("Group cleanup"),
                        date,
                        tr("Removes the group and shared summary. Keeps its sessions."),
                        super::action("keep-group", "Keep group")
                            .label(tr("Keep group"))
                            .disabled(!self.can_write())
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if app.can_write() {
                                    app.request(ClientMessage::GroupKeep {
                                        group_id: keep_id.clone(),
                                    });
                                    cx.notify();
                                }
                            })),
                    )
                })),
        )
    }

    pub(super) fn render_transcript_note(&self, row: &super::Row) -> Option<AnyElement> {
        let text = row.text.as_str();
        let palette = self.palette;
        if let Some((name, body)) = text
            .strip_prefix("[Message for agent \"")
            .and_then(|text| text.split_once("\" · "))
            .and_then(|(name, tail)| tail.split_once("]\n").map(|(_, rest)| (name, rest)))
            .and_then(|(name, rest)| rest.split_once("\n\n").map(|(_, body)| (name, body)))
        {
            return Some(
                div()
                    .id("agent-note")
                    .role(Role::Note)
                    .border_l_2()
                    .border_color(palette.line)
                    .pl(px(12.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(trf("To agent {name}", &[("name", &name)])),
                    )
                    .child(super::markdown_view(
                        "agent-message",
                        body.to_owned(),
                        palette,
                        self.text_scale.multiplier(),
                    ))
                    .into_any_element(),
            );
        }
        let (label, path, title, body) = if let Some(rest) = text.trim_start().strip_prefix("<task-notification>") {
            let (note, _) = rest.split_once("</task-notification>")?;
            let title = note.split_once("<summary>")?.1.split_once("</summary>")?.0.trim();
            let body = note.split_once("<result>").and_then(|(_, body)| body.rsplit_once("</result>"))
                .map_or(title, |(body, _)| body.trim());
            ("Task notification", None, title.to_owned(), body)
        } else if let Some(rest) = [
            "The conversation was just compacted. A handoff document written right before it is at ",
            "This conversation moved here from another agent. A handoff document written right before the switch is at ",
            "This session was opened from another session. A handoff document written for it is at ",
        ].iter().find_map(|prefix| text.strip_prefix(prefix)) {
            let path = rest.lines().next().unwrap_or_default();
            let path = path.strip_suffix('.').unwrap_or(path);
            let body = text.split_once("\n\n").map_or("", |(_, body)| note_body(body));
            ("Handoff", Some(path), title_of(body, tr("Handoff")), body)
        } else if let Some(rest) = text.strip_prefix("This session was opened from another session, which had no conversation to hand off yet.") {
            let body = note_body(rest.trim());
            let body = body.strip_prefix("User instruction:\n").unwrap_or(body);
            ("Task", None, title_of(body, tr("Task")), body)
        } else if text.starts_with("This session is being continued from a previous conversation") {
            ("Compaction summary", None, tr("Earlier turns were summarized").into(), text)
        } else {
            return None;
        };
        let from_session = text.starts_with("This session was opened from another session")
            || text.starts_with("This conversation moved here from another agent");
        let title_size = self.text_scale.reading_size(TypeRole::Body);
        let caption_size = self.text_scale.reading_size(TypeRole::Caption);
        Some(
            div()
                .id("transcript-note")
                .role(Role::Note)
                .aria_label(tr(label))
                .w_full()
                .max_w(px(560.))
                .rounded(px(12.))
                .border_1()
                .border_color(palette.line)
                .bg(palette.surface)
                .pl(px(12.))
                .pr(px(10.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div().flex_none().flex().items_center().justify_center()
                        .size(px(32.)).rounded(px(8.)).bg(palette.soft)
                        .child(
                            Icon::new(gpui_kit_assets::IconName::FileText)
                                .size(px(16.))
                                .text_color(palette.muted),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .when(from_session, |el| el.child(
                            div()
                                .text_size(caption_size)
                                .line_height(caption_size * 1.4)
                                .text_color(palette.muted)
                                .child(tr("From another session")),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(8.))
                                .text_size(title_size)
                                .line_height(title_size * 1.4)
                                .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(tr(label)))
                                .child(div().min_w_0().truncate().text_color(palette.muted).child(title)),
                        )
                        .children(path.filter(|path| !path.is_empty()).map(|path| {
                            let path: gpui::SharedString = path.to_owned().into();
                            div()
                                .id("handoff-path")
                                .truncate()
                                .text_color(palette.faint)
                                .font_family(crate::theme::CODE_FONT)
                                .text_size(caption_size)
                                .line_height(caption_size * 1.4)
                                .child(path.clone())
                                .tooltip(move |window, cx| {
                                    gpui_component::tooltip::Tooltip::new(path.clone()).build(window, cx)
                                })
                        })),
                )
                .child(HistoricalRead {
                    button: super::reader_button(
                        "read-note",
                        "Read##verb",
                        label,
                        body.to_owned().into(),
                        palette,
                        self.text_scale.multiplier(),
                    )
                    .h(px(30.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .text_size(self.text_scale.reading_size(TypeRole::Ui)),
                    palette,
                })
                .into_any_element(),
        )
    }
}

#[derive(IntoElement)]
struct HistoricalRead {
    button: Button,
    palette: Palette,
}

impl RenderOnce for HistoricalRead {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        self.button.custom(
            ButtonCustomVariant::new(cx)
                .color(p.soft)
                .foreground(p.ink)
                .hover(p.hover)
                .active(p.hover),
        )
    }
}

fn note_body(body: &str) -> &str {
    body.rsplit_once("\n\n---\nThis message was sent automatically.")
        .map_or(body, |(body, _)| body)
}

fn title_of(body: &str, fallback: &str) -> String {
    let lines = || body.lines().map(str::trim).filter(|line| !line.is_empty());
    lines()
        .find(|line| line.starts_with('#'))
        .or_else(|| lines().next())
        .unwrap_or(fallback)
        .trim_start_matches('#')
        .trim()
        .chars()
        .filter(|ch| !matches!(ch, '*' | '_' | '`'))
        .collect()
}

pub(super) const GROUP_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="1.8" width="7.5" height="4" rx="1.2"/><path d="M4.5 5.8v6.7H8M4.5 8.5H8"/><rect x="8" y="7" width="6" height="3" rx="1"/><rect x="8" y="11" width="6" height="3" rx="1"/></svg>"#;
