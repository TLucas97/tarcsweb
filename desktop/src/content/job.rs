//! A content tool's job card: waits for approval, runs, then shows its result in the native player.
//! `content-job` messages keep it live (web/src/content/JobCard.tsx).

use super::{
    Desktop, chip, frame, media, muted, row, send, tr, trf, usd, want_assets,
};
use crate::{
    blocks::BlockContext,
    protocol::{ClientMessage, ContentJob, ContentJobApprovalReason, ContentJobState, ContentKind, ServerEvent},
    theme::{CODE_FONT, Palette, TextScale, TypeRole},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, WeakEntity, Window, div, px, relative,
};
use gpui_component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
};
use std::{cell::RefCell, collections::HashMap, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Acting {
    Approve,
    Deny,
    Cancel,
}

thread_local! {
    // A click waits here until the job's state changes; at most one per job, capped with the jobs.
    static ACTING: RefCell<HashMap<String, (Acting, String)>> = RefCell::new(HashMap::new());
}

fn state_key(state: &ContentJobState) -> String {
    serde_json::to_string(state).unwrap_or_default()
}

pub(crate) fn state_label(state: &ContentJobState) -> &'static str {
    match state {
        ContentJobState::AwaitingApproval => tr("Waiting for approval"),
        ContentJobState::Queued => tr("Queued"),
        ContentJobState::Running => tr("Generating"),
        ContentJobState::Done => tr("Done"),
        ContentJobState::Failed => tr("Failed"),
        ContentJobState::Cancelled => tr("Cancelled"),
        ContentJobState::Unknown(_) => "",
    }
}

pub(crate) fn cost_text(job: &ContentJob) -> String {
    // A plan that bills in credits (ElevenLabs) shows what the plan counted, not dollars.
    if job.state == ContentJobState::Done && let Some(credits) = job.credits_used {
        let n = format!("{credits:.0}");
        return trf(if credits == 1. { "{n} credit" } else { "{n} credits" }, &[("n", &n)]);
    }
    match (job.state == ContentJobState::Done, job.cost_micro_usd) {
        (true, Some(cost)) if cost == 0. => tr("Free").into(),
        (true, Some(cost)) => usd(cost),
        _ if job.free == Some(true) => tr("Free").into(),
        _ => trf("Estimate {amount}", &[("amount", &usd(job.estimate_micro_usd))]),
    }
}

fn tool_name(kind: &ContentKind) -> &'static str {
    match kind {
        ContentKind::Video => "content_video",
        ContentKind::Image => "content_image",
        ContentKind::Voice => "content_voice",
        ContentKind::Sfx => "content_sfx",
        ContentKind::Music => "content_music",
        ContentKind::Transcript => "content_transcribe",
        ContentKind::Unknown(_) => "content",
    }
}

pub(crate) fn job_card(_id: &str, job: &ContentJob, result: Option<&ServerEvent>, ctx: &BlockContext<'_>) -> AnyElement {
    let ended = match result {
        Some(ServerEvent::ToolResult { job: Some(job), .. }) => Some(job.clone()),
        _ => None,
    };
    JobCard {
        job: job.clone(),
        ended,
        session: ctx.session_id.into(),
        desktop: ctx.desktop.clone(),
        palette: ctx.palette,
        scale: ctx.text_scale,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct JobCard {
    job: ContentJob,
    ended: Option<ContentJob>,
    session: String,
    desktop: WeakEntity<Desktop>,
    palette: Palette,
    scale: TextScale,
}

impl RenderOnce for JobCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let scale = self.scale;
        let job = super::with(|store| store.jobs.get(&self.job.id).cloned())
            .or(self.ended)
            .unwrap_or(self.job);
        let state = state_key(&job.state);
        // A new state answers the click, so the buttons come back for the next one.
        let acting = ACTING.with_borrow_mut(|acting| {
            if acting.get(&job.id).is_some_and(|(_, at)| at != &state) {
                acting.remove(&job.id);
            }
            if acting.len() > 64 {
                acting.clear();
            }
            acting.get(&job.id).map(|(kind, _)| *kind)
        });
        let (folder, provider, enabled, reduce) = {
            let app = self.desktop.upgrade();
            let app = app.as_ref().map(|app| app.read(cx));
            (
                app.and_then(|app| app.store.roster.iter().find(|row| row.id == self.session).map(|row| row.cwd.clone())),
                super::with(|store| {
                    store.providers.as_ref().and_then(|list| list.iter().find(|v| v.id == job.provider).map(|v| v.label.clone()))
                })
                .unwrap_or_else(|| job.provider.clone()),
                app.is_some_and(|app| app.can_write() && app.store.connected()),
                cx.reduce_motion() || !window.is_visible(),
            )
        };

        // The result plays from the saved revision; the asset list carries it, else the output path does.
        let asset = job.asset_id.as_ref().and_then(|id| super::with(|store| store.by_id.get(id).cloned()));
        let rev = asset.as_ref().and_then(|asset| {
            asset.revisions.iter().find(|r| Some(r.revision) == job.revision).or(asset.revisions.last()).cloned()
        });
        let output = job.output.clone().filter(|path| std::path::Path::new(path).exists());
        if job.state == ContentJobState::Done && job.asset_id.is_some() && rev.is_none()
            && let Some(folder) = &folder
        {
            want_assets(&self.desktop, folder, false, cx);
        }
        let working = matches!(job.state, ContentJobState::Queued | ContentJobState::Running);
        let (fg, bg) = match job.state {
            ContentJobState::AwaitingApproval => (p.amber, p.amber_bg),
            ContentJobState::Done => (super::green(p), p.soft),
            ContentJobState::Failed => (p.red, p.soft),
            ContentJobState::Queued | ContentJobState::Running => (p.accent_text, p.soft),
            _ => (p.muted, p.soft),
        };
        let end = chip(p, scale, state_label(&job.state), fg, bg).into_any_element();
        let meta = row()
            .justify_between()
            .px(px(12.))
            .pt(px(10.))
            .text_size(scale.reading_size(TypeRole::Meta))
            .child(muted(p, match &job.model {
                Some(model) => format!("{provider} · {model}"),
                None => provider,
            }).truncate())
            .child(div().flex_none().font_family(CODE_FONT).text_color(p.muted).child(cost_text(&job)));

        let approval = (job.state == ContentJobState::AwaitingApproval).then_some(job.approval.as_ref()).flatten().map(|approval| {
            let cap = approval.reason == ContentJobApprovalReason::Cap;
            div()
                .mx(px(12.))
                .mt(px(10.))
                .p(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(if cap { p.amber_line } else { p.line })
                .bg(if cap { p.amber_bg } else { p.soft })
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(approval.text.clone())
                .child(
                    row()
                        .text_size(scale.reading_size(TypeRole::Meta))
                        .child(muted(p, tr("Estimate")))
                        .child(div().font_family(CODE_FONT).child(if job.free == Some(true) {
                            tr("Free").to_owned()
                        } else {
                            usd(job.estimate_micro_usd)
                        })),
                )
        });

        let progress = working.then(|| {
            let fraction = job.progress.map(|v| if v > 1. { v / 100. } else { v }.clamp(0., 1.));
            let track = div().relative().flex_1().h(px(6.)).rounded_full().bg(p.line2).overflow_hidden();
            let bar = match fraction {
                Some(f) => track.child(div().absolute().left_0().top_0().bottom_0().w(relative(f as f32)).rounded_full().bg(p.accent)),
                None if reduce => track.child(div().absolute().left_0().top_0().bottom_0().w(relative(0.3)).rounded_full().bg(p.accent)),
                None => track.child(
                    div().absolute().top_0().bottom_0().w(relative(0.3)).rounded_full().bg(p.accent).with_animation(
                        SharedString::from(format!("content-job-ind:{}", job.id)),
                        Animation::new(Duration::from_millis(1400)).repeat(),
                        |bar, t| bar.left(relative(-0.3 + 1.3 * t)),
                    ),
                ),
            };
            row()
                .px(px(12.))
                .pt(px(12.))
                .child(bar)
                .child(div().w(px(40.)).text_size(scale.reading_size(TypeRole::Meta)).font_family(CODE_FONT)
                    .text_color(p.muted).child(fraction.map(|f| format!("{:.0}%", f * 100.)).unwrap_or_default()))
        });

        let result = (job.state == ContentJobState::Done).then(|| {
            let title: SharedString = job.title.clone().into();
            let key: SharedString = format!("job:{}", job.id).into();
            let source = rev.as_ref().map(media::Source::revision).or_else(|| {
                let path = output.clone()?;
                let kind = match job.kind {
                    ContentKind::Video => media::Kind::Video,
                    ContentKind::Image => media::Kind::Image,
                    ContentKind::Transcript => return None,
                    _ => media::Kind::Audio,
                };
                Some(media::Source { path, url: None, kind })
            });
            match source {
                Some(source) => div()
                    .mt(px(10.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(media::Media { key, source, title, desktop: self.desktop.clone(), palette: p, anchor_target: Default::default(), marks: Vec::new() })
                    .into_any_element(),
                None => match &job.output {
                    Some(path) => div().px(px(12.)).pt(px(10.)).font_family(CODE_FONT)
                        .text_size(scale.reading_size(TypeRole::Meta)).text_color(p.muted).truncate()
                        .child(path.clone()).into_any_element(),
                    None => div().px(px(12.)).pt(px(10.)).child(muted(p, tr("Loading the result…"))).into_any_element(),
                },
            }
        });
        let message = match job.state {
            ContentJobState::Failed => Some(div().text_color(p.red).child(
                job.error.clone().unwrap_or_else(|| tr("The job failed.").into()),
            )),
            ContentJobState::Cancelled => job.error.clone().map(|error| muted(p, error)),
            _ => None,
        }
        .map(|el| el.px(px(12.)).pt(px(10.)));

        let footer = (job.state == ContentJobState::AwaitingApproval || working).then(|| {
            let click = |kind: Acting, message: ClientMessage| {
                let desktop = self.desktop.clone();
                let job_id = job.id.clone();
                let state = state.clone();
                move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                    if ACTING.with_borrow(|acting| acting.contains_key(&job_id)) {
                        return;
                    }
                    if send(&desktop, cx, message.clone()) {
                        ACTING.with_borrow_mut(|acting| acting.insert(job_id.clone(), (kind, state.clone())));
                        let _ = desktop.update(cx, |_, cx| cx.notify());
                    }
                }
            };
            let disabled = acting.is_some() || !enabled;
            let buttons = if job.state == ContentJobState::AwaitingApproval {
                let cap = job.approval.as_ref().is_some_and(|a| a.reason == ContentJobApprovalReason::Cap);
                vec![
                    Button::new("content-job-deny").cursor_pointer().ghost().label(tr("Deny")).disabled(disabled)
                        .on_click(click(Acting::Deny, ClientMessage::ContentJobAnswer { job_id: job.id.clone(), approve: false })),
                    Button::new("content-job-approve").cursor_pointer().primary()
                        .label(if cap { tr("Approve over cap") } else { tr("Approve") }).disabled(disabled)
                        .on_click(click(Acting::Approve, ClientMessage::ContentJobAnswer { job_id: job.id.clone(), approve: true })),
                ]
            } else {
                vec![Button::new("content-job-cancel").cursor_pointer().ghost().label(tr("Cancel")).disabled(disabled)
                    .on_click(click(Acting::Cancel, ClientMessage::ContentJobCancel { job_id: job.id.clone() }))]
            };
            row()
                .justify_between()
                .px(px(12.))
                .pt(px(12.))
                .child(muted(p, match acting {
                    Some(Acting::Approve) => tr("Approving…"),
                    Some(Acting::Deny) => tr("Denying…"),
                    Some(Acting::Cancel) => tr("Cancelling…"),
                    None => "",
                }).text_size(scale.reading_size(TypeRole::Meta)))
                .child(row().children(buttons))
        });

        frame(
            p,
            scale,
            tool_name(&job.kind),
            job.title.clone(),
            Some(end),
            div()
                .flex()
                .flex_col()
                .pb(px(12.))
                .child(meta)
                .children(approval)
                .children(progress)
                .children(result)
                .children(message)
                .children(footer),
        )
    }
}
