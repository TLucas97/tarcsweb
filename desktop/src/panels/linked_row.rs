//! One linked session (web: PairRow.tsx): LED, name, state, one line, and what to do now. The Linked tab lists every
//! one; the controller's chat shows only those waiting for the user, above the composer (web: PairWaiting.tsx).
use crate::{
    blocks::{BlockContext, render_pair_question},
    display_time,
    dock::led::{self, LedPattern},
    i18n::{tr, trf},
    panels::{pairing::controls, relative_session_time},
    protocol::{ClientMessage, DockState, SessionSummary, pairing::PairRow},
    shell::Desktop,
    theme::{TypeRole, dialog as kit},
};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, accesskit::Live, div, prelude::FluentBuilder, px,
};
use gpui_component::Disableable as _;
use gpui_kit_assets::IconName;

impl Desktop {
    /// Above a controller's composer: its linked sessions that wait for the user, with their actions in place.
    pub(crate) fn render_pair_waiting(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let session = self.store.selected()?;
        let waiting: Vec<&String> = controls(session).iter().filter(|target| {
            let data = self.pair_rows().iter().find(|row| row.id == **target);
            self.linked_status(target, data).0 == "Needs you"
        }).collect();
        if waiting.is_empty() {
            return None;
        }
        let p = self.palette;
        Some(div().id("linked-waiting").role(Role::Group).aria_label(tr("Needs you"))
            .flex().flex_col().min_w_0().flex_none().rounded(px(10.))
            .border_1().border_color(p.line).bg(p.surface)
            .children(waiting.into_iter().enumerate().map(|(index, target)| {
                div().when(index > 0, |row| row.border_t_1().border_color(p.line))
                    .child(self.render_linked_row(&session.id, target, None, cx))
            }))
            .into_any_element())
    }

    /// One polite line for the controller's linked sessions, so a new ask is heard without moving focus.
    pub(crate) fn linked_announcement(&self, session: &SessionSummary) -> impl IntoElement {
        let announcement = controls(session).iter().map(|target| {
            let data = self.pair_rows().iter().find(|row| row.id == *target);
            let (word, _, _) = self.linked_status(target, data);
            let name = self.peer_name_account(target).0.unwrap_or_else(|| tr("Session"));
            let update = data.and_then(|row| {
                row.asks.first().map(|pin| pin.ask.command.as_deref().unwrap_or(&pin.ask.summary))
                    .or_else(|| row.questions.iter().flatten().next().map(|ask| ask.title.as_str()))
            });
            match update {
                Some(update) => format!("{name}: {}, {update}", tr(word)),
                None => format!("{name}: {}", tr(word)),
            }
        }).collect::<Vec<_>>().join(". ");
        div().id("linked-announcement").role(Role::Status).h(px(0.))
            .a11y_synthetic_children(move |tree| {
                let node = tree.parent_node();
                node.set_live(Live::Polite);
                node.set_live_atomic();
                node.set_label(announcement.clone());
            })
    }

    pub(super) fn linked_meta(&self, peer: &str, word: &'static str, data: Option<&PairRow>) -> String {
        let now = display_time::now();
        if word == "Working" {
            let step = data.and_then(|r| r.now.as_deref()).filter(|s| !s.is_empty()).unwrap_or(tr("Working"));
            if let Some(at) = data.and_then(|r| r.since) {
                display_time::elapsed(at, now, 60_000.);
                let minutes = ((now - at) / 60_000.) as u64;
                return format!("{step} · {}", trf("{n} min", &[("n", &minutes)]));
            }
            return step.to_owned();
        }
        if word == "In the background"
            && let Some(procs) = self.store.roster.iter().find(|r| r.id == peer).and_then(|r| r.background_procs.as_ref())
        {
            return trf("In the background · {time}", &[("time", &crate::state::run_for(procs.since))]);
        }
        let state = match word {
            "Ready" | "Finished" => tr("Ready"),
            "Failed" => tr("Stopped##linked"),
            _ => return tr(word).to_owned(),
        };
        let Some(row) = self.store.roster.iter().find(|r| r.id == peer) else { return state.to_owned() };
        let at = if row.done_at > 0. { row.done_at as i64 } else { row.last_active };
        if at <= 0 { return state.to_owned() }
        display_time::elapsed(at as f64, now, 60_000.);
        let minutes = (now as i64 - at) / 60_000;
        let ago = match minutes {
            ..=0 => tr("just now").to_owned(),
            1..=59 => trf("{n}m ago", &[("n", &minutes)]),
            60..=1439 => trf("{n}h ago", &[("n", &(minutes / 60))]),
            _ => relative_session_time(at, now as i64),
        };
        format!("{state} · {ago}")
    }

    pub(super) fn linked_status(&self, peer: &str, data: Option<&PairRow>) -> (&'static str, LedPattern, bool) {
        let row = self.store.roster.iter().find(|row| row.id == peer);
        if data.is_some_and(|row| !row.asks.is_empty() || row.questions.iter().flatten().next().is_some())
            || row.is_some_and(|row| row.needs_you || row.state == DockState::Waiting)
        {
            ("Needs you", LedPattern::Needs, true)
        } else if let Some(row) = row {
            if row.state == DockState::Working {
                ("Working", led::activity_of(row.activity.as_deref()), true)
            } else if row.background {
                ("Working", LedPattern::Delegating, true)
            } else if row.background_procs.is_some() {
                ("In the background", LedPattern::Delegating, true)
            } else if row.failed.is_some() {
                ("Failed", LedPattern::Fault, false)
            } else if row.state == DockState::Done {
                ("Finished", LedPattern::Check, false)
            } else {
                ("Ready", LedPattern::Calm, false)
            }
        } else {
            ("Closed##session", LedPattern::Calm, false)
        }
    }

    pub(super) fn linked_led(&self, peer: &str, pattern: LedPattern, moving: bool, side: bool) -> led::Led {
        // LED views are cached globally. Give each visible slot its own key without retaining past sessions.
        let slot = self.store.selected().and_then(|s| controls(s).iter().position(|id| id == peer)).unwrap_or_default();
        // The animated edit cycle fills all nine dots, obscuring the distinction from the waiting ring.
        self.session_led(format!("linked-{side}-{slot}"), pattern, moving && pattern != LedPattern::Edit)
    }

    // The tab and chat share the permission and question handlers.
    pub(crate) fn render_linked_row(&self, session: &str, peer: &str, extras: Option<gpui::Div>, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let side = extras.is_some();
        let data = self.pair_rows().iter().find(|row| row.id == peer);
        let (word, pattern, moving) = self.linked_status(peer, data);
        let name = self.peer_name_account(peer).0.unwrap_or_else(|| tr("Session"));
        let ask = data.and_then(|row| row.asks.first()).map(|pin| &pin.ask);
        let question = data.and_then(|row| row.questions.iter().flatten().next());
        let detail = ask.map(|ask| ask.command.as_ref().map_or_else(
            || format!("{}: {}", ask.tool, ask.summary),
            |command| trf("Wants to run {command}", &[("command", command)]),
        )).or_else(|| question.map(|q| q.title.clone()));
        let target = peer.to_owned();
        let open = cx.listener(move |app, _, window, cx| app.open_session(target.clone(), window, cx));
        let meta = self.text_scale.size(TypeRole::Meta);
        let secondary = |id: &'static str, label: &'static str| {
            let button = kit::secondary_button(id, tr(label), p).text_size(meta);
            if side {
                button.h(px(28.)).px(px(10.)).rounded(px(8.)).border_1().border_color(p.line2).text_color(p.ink)
            } else {
                button.h(px(26.)).px(px(8.))
            }
        };
        let mut expanded_card = None;
        let mut actions = div().flex().items_center().flex_none().gap(px(if side { 8. } else { 4. }));
        if let Some(ask) = ask {
            for (allow, label) in [(false, "Deny"), (true, "Allow")] {
                let id = ask.id.clone();
                let target = peer.to_owned();
                let button = if allow {
                    kit::primary_button(label, tr(label), p, cx)
                        .h(px(if side { 28. } else { 26. })).px(px(if side { 10. } else { 8. })).text_size(meta)
                } else {
                    secondary(label, label)
                };
                actions = actions.child(button
                    .disabled(!self.can_write() || self.permission_reply_pending(peer, &id))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.has_paired_permission(&target, &id) {
                            app.send_permission_answer(ClientMessage::PermissionAnswer {
                                session_id: target.clone(), id: id.clone(), allow, reply: None,
                            }, cx);
                        }
                    })));
            }
        } else if let Some(question) = question {
            if question.detail.is_some() {
                let key = (session.to_owned(), peer.to_owned(), question.id.clone(), side);
                let expanded = self.pairing.expanded_question.as_ref() == Some(&key);
                actions = actions.child(secondary("answer", "Answer##verb")
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.pairing.expanded_question = (!expanded).then(|| key.clone());
                        cx.notify();
                    })));
                if expanded {
                    expanded_card = render_pair_question(question, &BlockContext {
                        session_id: peer, palette: p, text_scale: self.text_scale,
                        desktop: cx.weak_entity(), find: None,
                    });
                }
            }
        } else {
            if let Some(result) = data.and_then(|row| row.result.as_ref()).filter(|_| matches!(word, "Ready" | "Finished" | "Failed")) {
                let result = format!("pair:{result}");
                actions = actions.child(secondary("see-result", "See result")
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if side {
                            app.panel_ui.work_sheet = false;
                            if app.panel_ui.expanded {
                                crate::theme::focus_overlay::close_focus(window, cx);
                            }
                        }
                        app.jump_to_conversation_item(&result, window, cx);
                    })));
            }
        }
        if side {
            actions = actions.child(self.pair_button(
                "linked-open", IconName::ExternalLink, trf("Open {name}", &[("name", &name)]), "Open",
            ).on_click(open));
            if matches!(word, "Working" | "In the background") {
                let id = peer.to_owned();
                actions = actions.child(self.pair_button(
                    "pair-stop", IconName::Square, trf("Stop {name}", &[("name", &name)]), "Stop",
                ).disabled(!self.can_write())
                    .on_click(cx.listener(move |app, _, _, _| {
                        app.request(ClientMessage::Interrupt { session_id: id.clone() });
                    })));
            }
            let ask_line = if let Some(command) = ask.and_then(|a| a.command.as_ref()) {
                Some(div().flex().flex_wrap().items_center().gap(px(4.))
                    .child(tr("Wants to run"))
                    .child(div().min_w_0().whitespace_normal().font_family(crate::theme::CODE_FONT)
                        .bg(p.bg).rounded(px(4.)).px(px(5.)).child(command.clone())))
            } else if word == "In the background" {
                self.store.roster.iter().find(|r| r.id == peer)
                    .map(|row| div().whitespace_normal().child(crate::state::background_title(row)))
            } else {
                detail.map(|line| div().whitespace_normal().child(line))
            };
            return div().px(px(10.)).pb(px(10.)).flex().flex_col().gap(px(10.)).text_size(meta)
                .children(ask_line)
                .child(actions.flex_wrap())
                .children(expanded_card)
                .children(data.filter(|row| row.queued > 0).map(|row|
                    div().text_color(p.muted).child(trf("{n} queued", &[("n", &row.queued)]))))
                .children(extras)
                .into_any_element();
        }
        if question.is_none() || ask.is_some() {
            actions = actions.child(self.pair_button(
                "linked-open", IconName::ExternalLink,
                trf("Open {name}", &[("name", &name)]), "Open",
            ).on_click(open));
        } else if question.is_some_and(|q| q.detail.is_none()) {
            actions = actions.child(secondary("open", "Open").on_click(open));
        }
        div().id((ElementId::from("linked-row"), SharedString::from(peer.to_owned())))
            .flex().flex_col().min_w_0().gap(px(4.)).py(px(6.))
            .when(!side, |row| row.px(px(12.)))
            .child(div().flex().items_center().gap(px(8.)).min_w_0()
                .child(div().flex_none().child(self.linked_led(peer, pattern, moving, false)))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().flex().flex_wrap().items_baseline().gap_x(px(8.))
                        .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD)
                            .text_size(self.text_scale.size(TypeRole::Ui)).child(name.to_owned()))
                        .child(div().text_size(meta).text_color(p.muted).child(tr(word))))
                    .children(detail.map(|detail| div().min_w_0().truncate().text_size(meta).text_color(p.muted).child(detail))))
                .child(actions))
            .children(expanded_card)
            .into_any_element()
    }
}
