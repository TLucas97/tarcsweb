use super::{PANELS, PanelId, PanelRenderer, agent::AgentDetail};
use crate::{
    blocks::{BlockContext, render_peer_permission},
    conversation::markdown::markdown_view,
    dock::{
        basename, chrome_icon,
        path_icon,
    },
    i18n::{tr, trf},
    protocol::{
        AgentState, ClientMessage, DockState, PinnedAsk, Provider, ServerMessage,
        SessionSummary,
        pairing::{Pair, PairRow},
    },
    shell::Desktop,
    theme::{
        TypeRole,
        dialog::{self as kit, KitDisabled as _},
    },
};
use gpui::{
    AnyElement, AppContext, Context, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Role, StatefulInteractiveElement, Styled, Task, WeakEntity, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_base::Checkbox;
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    switch::Switch,
};
use gpui_kit_assets::IconName;
use std::{collections::HashMap, time::Duration};

#[derive(Default)]
pub(crate) struct PairingUi {
    pub(crate) expanded_question: Option<(String, String, String, bool)>,
    expanded_rows: HashMap<(String, String), (bool, bool)>,
    saves: HashMap<String, PairSave>,
    log: Option<AgentDetail>,
    poll: Option<Task<()>>,
}

struct PairSave {
    targets: Vec<String>,
    dialog: Option<WeakEntity<PairDialog>>,
    _timeout: Task<()>,
}

pub(crate) fn pair_icon() -> gpui_component::Icon {
    path_icon(
        14,
        "M5.4 4.3H4.2a2.7 2.7 0 0 0 0 5.4h1.2M8.6 4.3h1.2a2.7 2.7 0 0 1 0 5.4H8.6M4.9 7h4.2",
    )
}

pub(crate) fn controls(session: &SessionSummary) -> &[String] {
    match &session.pair {
        Some(Pair::Controller { controls, .. }) => controls,
        _ => &[],
    }
}

pub(crate) fn controller(session: &SessionSummary) -> Option<&str> {
    match &session.pair {
        Some(Pair::Target { by }) => Some(by),
        _ => None,
    }
}

pub(crate) fn can_control(session: &SessionSummary) -> bool {
    session.account_id.as_deref().unwrap_or("main") == "main"
        && controller(session).is_none()
}

pub(crate) fn account_label<'a>(id: Option<&str>, name: Option<&'a str>) -> Option<&'a str> {
    if id == Some("main") && name == Some("Personal") {
        Some(tr("Personal"))
    } else {
        name
    }
}

fn needs_you(session: &SessionSummary) -> bool {
    session.needs_you || session.state == DockState::Waiting
}

impl Desktop {
    pub(super) fn available_panels(
        &self,
    ) -> impl Iterator<Item = &'static (PanelId, &'static str, PanelRenderer)> {
        let paired = self.store.selected().is_some_and(|row| row.pair.is_some());
        PANELS
            .iter()
            .filter(move |(id, _, _)| *id != PanelId::Pair || paired)
    }

    pub(crate) fn peer_name_account(&self, id: &str) -> (Option<&str>, Option<&str>) {
        if let Some(row) = self.store.roster.iter().find(|r| r.id == id) {
            return (
                Some(&row.name),
                account_label(row.account_id.as_deref(), row.account_name.as_deref()),
            );
        }
        self.store
            .past
            .iter()
            .find(|r| r.id == id)
            .map_or((None, None), |row| {
                (
                    Some(row.name.as_str()),
                    account_label(row.account_id.as_deref(), row.account_name.as_deref()),
                )
            })
    }

    pub(super) fn pair_badge(&self) -> (usize, bool) {
        let targets = self.store.selected().map_or(&[][..], controls);
        self.store
            .roster
            .iter()
            .filter(|row| targets.contains(&row.id))
            .fold((0, false), |(waiting, working), row| {
                (
                    waiting + usize::from(needs_you(row)),
                    working || row.state == DockState::Working,
                )
            })
    }

    pub(crate) fn open_pair_dialog(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .store
            .roster
            .iter()
            .find(|row| row.id == id)
        else {
            return;
        };
        let source = id.to_owned();
        let incoming = !can_control(session);
        let picked = if !incoming {
            controls(session).to_vec()
        } else if let Some(by) = controller(session) {
            vec![by.to_owned()]
        } else {
            self.store
                .selected()
                .filter(|row| can_control(row))
                .map(|row| row.id.clone())
                .into_iter()
                .collect()
        };
        let desktop = cx.entity().downgrade();
        let p = self.palette;
        let view = cx.new(|cx| PairDialog {
            owner: source.clone(),
            source,
            incoming,
            picked,
            desktop,
            error: None,
            submission: None,
            focus: cx.focus_handle(),
            initial: true,
        });
        window.open_dialog(cx, move |dialog, window, cx| {
            let weak = view.downgrade();
            let confirm = weak.clone();
            kit::compact_frame(dialog, 520., p, window, cx)
                .overlay_closable(false)
                .on_ok(move |_, window, cx| {
                    let _ = confirm.update(cx, |view, cx| view.submit(window, cx));
                    false
                })
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        let this = cx.entity().downgrade();
                        let _ = view.desktop.update(cx, |app, _| {
                            if let Some(save) = app.pairing.saves.get_mut(&view.owner)
                                && save.dialog.as_ref() == Some(&this)
                            {
                                save.dialog = None;
                            }
                        });
                    });
                })
                .child(view.clone())
        });
    }

    fn save_pair(
        &mut self,
        id: String,
        targets: Vec<String>,
        dialog: Option<WeakEntity<PairDialog>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pairing.saves.contains_key(&id) || self.stress.is_some() || !self.store.connected()
        {
            return false;
        }
        if !self.request(ClientMessage::PairSet {
            session_id: id.clone(),
            targets: targets.clone(),
        }) {
            return false;
        }
        let source = id.clone();
        let timeout = cx.spawn_in(window, async move |app, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = cx.update(|window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.finish_pair_save(
                        &source,
                        Some(tr("The server did not answer").into()),
                        window,
                        cx,
                    );
                });
            });
        });
        self.pairing.saves.insert(
            id,
            PairSave {
                targets,
                dialog,
                _timeout: timeout,
            },
        );
        cx.notify();
        true
    }

    fn finish_pair_save(
        &mut self,
        id: &str,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(save) = self.pairing.saves.remove(id) else {
            return;
        };
        if let Some(error) = error {
            if let Some(dialog) = save.dialog.and_then(|dialog| dialog.upgrade()) {
                dialog.update(cx, |dialog, cx| {
                    dialog.error = Some(error);
                    cx.notify();
                });
            } else {
                self.store.notice = Some(error.into());
            }
        } else {
            for row in &mut self.store.roster {
                if row.id == id {
                    let autopilot = match row.pair {
                        Some(Pair::Controller { autopilot, .. }) => autopilot,
                        _ => None,
                    };
                    row.pair = (!save.targets.is_empty() || autopilot == Some(true))
                        .then(|| Pair::Controller { controls: save.targets.clone(), autopilot });
                } else if save.targets.contains(&row.id) {
                    row.pair = Some(Pair::Target { by: id.to_owned() });
                } else if controller(row) == Some(id) {
                    row.pair = None;
                }
            }
            self.sync_pair_panel();
            if save.dialog.and_then(|dialog| dialog.upgrade()).is_some() {
                window.close_dialog(cx);
                if !save.targets.is_empty()
                    && (self.is_selected(id)
                        || save.targets.iter().any(|target| self.is_selected(target)))
                    && window.viewport_size().width >= px(1024.)
                {
                    self.panel_ui.expanded = false;
                    self.select_work_tab(PanelId::Pair, window, cx);
                    self.set_side_panel_hidden(false, window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn pairing_disconnected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.pairing.saves.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            self.finish_pair_save(&id, Some(tr("Not connected").into()), window, cx);
        }
    }

    pub(crate) fn observe_pairing(
        &mut self,
        message: &ServerMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match message {
            ServerMessage::ClaudeAccounts { accounts } => self.store.accounts.clone_from(accounts),
            ServerMessage::PairSet { session_id, error } => {
                self.finish_pair_save(session_id, error.clone(), window, cx);
            }
            ServerMessage::AgentActivity { session_id, subs } => {
                if let Some(log) = &mut self.pairing.log {
                    log.observe_activity(session_id, subs);
                }
            }
            ServerMessage::AgentDetail {
                session_id,
                id,
                detail,
            } => {
                if let Some(log) = self
                    .pairing
                    .log
                    .as_mut()
                    .filter(|log| log.session == *session_id && log.id == *id)
                {
                    log.text = Some(detail.clone());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn pair_rows(&self) -> &[PairRow] {
        self.store
            .current
            .as_ref()
            .and_then(|id| self.store.notifications.get(id))
            .map_or(&[], |notice| notice.pairs.as_slice())
    }

    pub(crate) fn pair_autopilot_switch(&self, session: &SessionSummary, cx: &Context<Self>) -> Switch {
        let session_id = session.id.clone();
        Switch::new("linked-autopilot")
            .small()
            .label(tr("Autopilot"))
            .checked(matches!(&session.pair, Some(Pair::Controller { autopilot: Some(true), .. })))
            .color(self.palette.accent)
            .disabled(!self.can_write())
            .on_change(cx.listener(move |app, on: &bool, _, _| {
                if app.is_selected(&session_id) && app.can_write() {
                    app.request(ClientMessage::PairAutopilot { session_id: session_id.clone(), on: *on });
                }
            }))
    }

    pub(super) fn pair_panel_action(&self, cx: &Context<Self>) -> Option<Switch> {
        let session = self.store.selected().filter(|row| controller(row).is_none())?;
        Some(self.pair_autopilot_switch(session, cx))
    }

    pub(crate) fn sync_pair_panel(&mut self) {
        self.pairing.expanded_rows.retain(|(owner, target), (needed, _)| {
            self.store.roster.iter().any(|row| row.id == *owner && controls(row).contains(target))
                && self.store.roster.iter().any(|row| row.id == *target && needs_you(row) == *needed)
        });
        if self.panel == PanelId::Pair && self.store.selected().is_none_or(|row| row.pair.is_none())
        {
            self.panel = self
                .panel_ui
                .preferences
                .side_tab
                .filter(|tab| *tab != PanelId::Pair)
                .unwrap_or(PanelId::Tasks);
            self.pairing.log = None;
            self.pairing.poll = None;
        }
    }

    pub(crate) fn pair_button(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        label: String,
        tip: &'static str,
    ) -> Button {
        Button::new(id)
            .ghost()
            .cursor_pointer()
            .size(px(26.))
            .p_0()
            .rounded(px(7.))
            .text_color(self.palette.muted)
            .child(if icon == IconName::Square {
                div()
                    .size(px(9.))
                    .rounded(px(1.5))
                    .bg(self.palette.muted)
                    .into_any_element()
            } else if icon == IconName::Send {
                // Not among the embedded chrome icons: the web SendIcon's stroke.
                crate::dock::path_icon(12, "M1.5 6h8M6.5 2.5 10 6l-3.5 3.5").size(px(12.)).into_any_element()
            } else {
                chrome_icon(icon).into_any_element()
            })
            .accessibility_label(label)
            .tooltip(tr(tip))
    }

    pub(super) fn render_pairs(&self, cx: &Context<Self>) -> AnyElement {
        let mut pane = div()
            .id("paired-pane")
            .role(Role::TabPanel)
            .aria_label(tr("Linked##tab"))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .gap(px(8.))
            .pt(px(4.))
            .px(px(12.))
            .pb(px(12.));
        if self.panel_ui.expanded {
            pane = pane.items_center().pt(px(8.)).px(px(20.)).pb(px(20.));
        }
        if let Some(session) = self.store.selected() {
            if let Some(by) = controller(session) {
                pane = pane.child(self.render_peer(&session.id, by, true, cx));
            } else {
                let mut targets = controls(session).to_vec();
                targets.sort_by_cached_key(|id| {
                    let data = self.pair_rows().iter().find(|row| row.id == *id);
                    match self.linked_status(id, data).0 {
                        "Needs you" => 0,
                        "Working" | "In the background" => 1,
                        "Ready" | "Finished" => 2,
                        "Failed" => 3,
                        _ => 4,
                    }
                });
                pane = pane.child(div().w_full().max_w(px(820.)).flex_none().flex().flex_col()
                    .children(targets.iter().map(|id| self.render_peer(&session.id, id, false, cx)))
                    .children(can_control(session).then(|| div().flex().child(self.linked_session_popover(
                        "linked-panel-popover",
                        self.pair_button("linked-panel-add", IconName::Plus, tr("Linked session").to_owned(), "New linked session")
                            .w_auto().px(px(8.)).child(tr("Linked session")),
                        None,
                        gpui::Anchor::TopLeft,
                        cx,
                    )))));
            }
        }
        pane.into_any_element()
    }

    fn render_peer(
        &self,
        session: &str,
        peer: &str,
        is_controller: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let row = self.store.roster.iter().find(|row| row.id == peer);
        let data = self.pair_rows().iter().find(|data| data.id == peer);
        let (word, pattern, moving) = self.linked_status(peer, data);
        let waiting = word == "Needs you";
        let key = (session.to_owned(), peer.to_owned());
        let expanded = self.pairing.expanded_rows.get(&key)
            .filter(|(needed, _)| *needed == waiting).map_or(waiting, |(_, open)| *open);
        let name = self
            .peer_name_account(peer)
            .0
            .unwrap_or_else(|| tr("Session"));
        let id = peer.to_owned();
        let open = self.pair_button("pair-open", IconName::ExternalLink, trf("Open {name}", &[("name", &name)]), "Open")
            .on_click(cx.listener(move |app, _, window, cx| app.open_session(id.clone(), window, cx)));
        let (owner, target) = if is_controller { (peer, session) } else { (session, peer) };
        let can_unpair = !is_controller || row.is_some_and(|row| controls(row).iter().any(|id| id == target));
        let mut unpair = can_unpair.then(|| {
            let owner = owner.to_owned();
            let target = target.to_owned();
            self.pair_button("pair-unpair", IconName::Unlink, trf("Unpair {name}", &[("name", &name)]), "Unpair##linked")
                .text_color(p.red)
                .on_click(cx.listener(move |app, _, window, cx| {
                    let targets = app
                        .store
                        .roster
                        .iter()
                        .find(|row| row.id == owner)
                        .map_or(&[][..], controls)
                        .iter()
                        .filter(|id| *id != &target)
                        .cloned()
                        .collect();
                    app.save_pair(owner.clone(), targets, None, window, cx);
                }))
        });
        let asks = data.map_or(&[][..], |data| data.asks.as_slice());
        let mut extras = div().flex().flex_wrap().items_center().gap(px(8.))
            .border_t_1().border_color(p.line).pt(px(8.));
        if !is_controller && expanded {
            for (auto, label) in [(true, "Approve safe asks"), (false, "Send without card")] {
                let owner = owner.to_owned();
                let target = target.to_owned();
                extras = extras.child(Switch::new(label).xsmall().label(tr(label))
                    .color(p.accent)
                    .disabled(!self.can_write() || row.is_none_or(|r| r.account_id.as_deref().unwrap_or("main") != "main"))
                    .checked(data.is_some_and(|d| if auto { d.auto } else { d.direct }))
                    .on_change(cx.listener(move |app, on: &bool, _, _| {
                        app.request(if auto {
                            ClientMessage::PairAuto { session_id: owner.clone(), target: target.clone(), on: *on }
                        } else {
                            ClientMessage::PairDirect { session_id: owner.clone(), target: target.clone(), direct: *on }
                        });
                    })));
            }
            extras = extras.child(div().ml_auto().children(unpair.take()));
        }
        div()
            .id((
                ElementId::from("paired-peer"),
                gpui::SharedString::from(peer.to_owned()),
            ))
            .role(Role::Group)
            .aria_label(name.to_owned())
            .flex_none()
            .w_full()
            .max_w(px(820.))
            .when(is_controller, |row| row.rounded(px(10.)).border_1().border_color(p.line))
            .when(!is_controller, |row| {
                let label = self.linked_meta(peer, word, data);
                row.when(expanded, |row| row.bg(p.soft).border_b_1().border_color(p.line))
                    .child(div().id("linked-toggle").role(Role::Button).aria_expanded(expanded)
                        .aria_label(format!("{name}, {label}")).cursor_pointer()
                        // Same inset on every side, so the LED, buttons and toggles share the row's left edge.
                        .flex().items_center().gap(px(10.)).p(px(10.))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.pairing.expanded_rows.insert(key.clone(), (waiting, !expanded));
                            cx.notify();
                        }))
                        .child(div().flex_none().child(self.linked_led(peer, pattern, moving, true)))
                        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(name.to_owned()))
                        .child(div().max_w(gpui::relative(0.52)).truncate().text_size(self.text_scale.size(TypeRole::Meta)).text_color(p.muted)
                            .when(waiting, |chip| chip.rounded_full().bg(p.amber_bg).text_color(p.amber).px(px(8.)).py(px(2.)))
                            .child(label))
                        .child(div().text_color(p.faint).child(chrome_icon(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }))))
                    .when(expanded, |row| row.child(self.render_linked_row(session, peer, Some(extras), cx)))
            })
            .when(is_controller, |row| row.child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(8.))
                    .py(px(7.))
                    .pl(px(13.))
                    .pr(px(7.))
                    .child(
                        div()
                            .flex_none()
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.muted)
                            .child(pair_icon()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .ml(px(10.))
                            .mr(px(6.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.to_owned()),
                            )
                            .child(div().text_color(p.muted).text_size(self.text_scale.size(TypeRole::Meta))
                                .child(tr("Controls this session"))),
                    )
                    .child(open)
                    .children(unpair),
            ))
            .when(!is_controller && expanded && asks.iter().enumerate().any(|(i, pin)| i > 0 || pin.auto.is_some() || pin.ask.detail.is_some()), |section| {
                section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .border_t_1()
                        .border_color(p.line)
                        .pl(px(15.))
                        .pr(px(11.))
                        .py(px(10.))
                        .children(asks.iter().enumerate()
                            .filter(|(index, pin)| *index > 0 || pin.auto.is_some() || pin.ask.detail.is_some())
                            .map(|(index, pin)| self.render_pair_ask(pin, index > 0, cx))),
                )
            })
            .children(
                data.filter(|data| !is_controller && expanded && !data.agents.is_empty())
                    .map(|data| self.render_pair_agents(data, cx)),
            )
            .into_any_element()
    }

    fn render_pair_ask(&self, pin: &PinnedAsk, show_card: bool, cx: &Context<Self>) -> AnyElement {
        let ctx = BlockContext {
            session_id: &pin.ask.session_id,
            palette: self.palette,
            text_scale: self.text_scale,
            desktop: cx.entity().downgrade(),
            find: None,
        };
        // Web `autoLine`: the ask's auto-approve state under the card.
        use crate::protocol::PinnedAskAuto;
        let line = match pin.auto {
            Some(PinnedAskAuto::Reviewing) => Some(tr("This session is reviewing it").to_owned()),
            Some(PinnedAskAuto::Queued) => Some(tr("Waiting for this session").to_owned()),
            Some(PinnedAskAuto::Held) => pin.why.clone(),
            Some(PinnedAskAuto::Left) => Some(trf("Left to you: {reason}", &[("reason", &pin.why.clone().unwrap_or_default())])),
            _ => None,
        };
        let held = pin.auto == Some(PinnedAskAuto::Held);
        div()
            .id(gpui::SharedString::from(pin.id.clone()))
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(show_card, |row| row.child(render_peer_permission(&pin.ask, &ctx)))
            .children(line.map(|line| div().px(px(14.)).whitespace_normal()
                .text_size(self.text_scale.reading_size(TypeRole::Meta))
                .text_color(if held { self.palette.accent_text } else { self.palette.muted }).child(line)))
            .children(pin.ask.detail.as_ref().map(|detail| {
                div()
                    .id("paired-ask-diff")
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .child(self.render_diff_frame(
                        detail,
                        &pin.id,
                        None,
                        true,
                        self.text_scale.reading_size(TypeRole::Meta),
                        &cx.entity(),
                    ))
            }))
            .into_any_element()
    }

    pub(crate) fn has_paired_permission(&self, session: &str, id: &str) -> bool {
        self.store
            .selected()
            .is_some_and(|row| controls(row).iter().any(|target| target == session))
            && self
                .pair_rows()
                .iter()
                .flat_map(|row| &row.asks)
                .any(|pin| pin.ask.session_id == session && pin.ask.id == id)
    }

    pub(crate) fn has_paired_question(&self, session: &str, id: &str) -> bool {
        self.store
            .selected()
            .is_some_and(|row| controls(row).iter().any(|target| target == session))
            && self.pair_rows().iter().any(|row| {
                row.id == session
                    && row.questions.iter().flatten().any(|question| question.id == id)
            })
    }

    fn render_pair_agents(&self, data: &PairRow, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .p(px(4.))
            .border_t_1()
            .border_color(p.line)
            .children(data.agents.iter().map(|agent| {
                let log = self
                    .pairing
                    .log
                    .as_ref()
                    .filter(|log| log.session == data.id && log.id == agent.id);
                let (word, color) = match agent.state {
                    AgentState::Running => ("Working", p.amber),
                    AgentState::Waiting => ("Needs you", p.accent),
                    AgentState::Done => (
                        "Finished##agent",
                        p.appearance.color("--green").unwrap_or(p.muted),
                    ),
                    AgentState::Failed => ("Failed", p.red),
                    AgentState::Stopped => ("Stopped", p.faint),
                    _ => ("Ready", p.faint),
                };
                let status = if agent.state == AgentState::Running && !agent.now.is_empty() {
                    &agent.now
                } else {
                    tr(word)
                };
                let session = data.id.clone();
                let id = agent.id.clone();
                div()
                    .child(
                        Button::new((
                            ElementId::from("pair-agent"),
                            gpui::SharedString::from(id.clone()),
                        ))
                        .ghost()
                        .cursor_pointer()
                        .w_full()
                        .min_h(px(30.))
                        .h_auto()
                        .py(px(4.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .justify_start()
                        .accessibility_label(format!("{}, {status}", agent.name))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .w_full()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_none()
                                        .size(px(7.))
                                        .mx(px(3.))
                                        .rounded_full()
                                        .bg(color),
                                )
                                .child(
                                    div()
                                        .max_w(gpui::relative(0.55))
                                        .min_w_0()
                                        .truncate()
                                        .child(agent.name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(self.text_scale.size(TypeRole::Meta))
                                        .text_color(p.muted)
                                        .child(status.to_owned()),
                                )
                                .child(
                                    chrome_icon(if log.is_some() {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(px(10.))
                                    .text_color(p.faint),
                                ),
                        )
                        .on_click(
                            cx.listener(move |app, _, _, cx| {
                                app.toggle_pair_log(&session, &id, cx)
                            }),
                        ),
                    )
                    .children(log.map(|log| self.render_pair_log(log)))
            }))
            .when(data.more > 0, |list| {
                let id = data.id.clone();
                list.child(
                    Button::new("pair-more")
                        .ghost()
                        .cursor_pointer()
                        .w_full()
                        .h(px(30.))
                        .justify_start()
                        .text_color(p.muted)
                        .label(trf("+{n} more", &[("n", &data.more)]))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_session(id.clone(), window, cx)
                        })),
                )
            })
            .into_any_element()
    }

    fn render_pair_log(&self, log: &AgentDetail) -> AnyElement {
        let p = self.palette;
        let text = log.text.as_ref().and_then(Option::as_ref);
        let entries = log
            .activity
            .as_ref()
            .map_or(&[][..], |activity| activity.entries.as_slice());
        let streamed = entries.iter().any(|entry| entry.t.is_some());
        div()
            .id("pair-agent-log")
            .flex()
            .flex_col()
            .gap(px(8.))
            .max_h(px(240.))
            .overflow_y_scroll()
            .mx(px(4.))
            .mt(px(2.))
            .mb(px(6.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(p.soft)
            .children(
                text.filter(|text| !streamed && !text.text.trim().is_empty())
                    .map(|text| {
                        markdown_view(
                            "pair-agent-text",
                            text.text.clone(),
                            p,
                            self.text_scale.multiplier(),
                        )
                    }),
            )
            .children(entries.iter().map(|entry| {
                if let Some(text) = &entry.t {
                    return markdown_view(
                        gpui::SharedString::from(entry.id.clone()),
                        text.clone(),
                        p,
                        self.text_scale.multiplier(),
                    )
                    .into_any_element();
                }
                div()
                    .flex()
                    .gap(px(8.))
                    .min_w_0()
                    .text_size(self.text_scale.size(TypeRole::Meta))
                    .children(entry.verb.as_ref().map(|verb| {
                        div()
                            .w(px(42.))
                            .flex_none()
                            .truncate()
                            .text_color(p.muted)
                            .child(verb.clone())
                    }))
                    .child(
                        div().min_w_0().child(
                            entry
                                .s
                                .clone()
                                .or_else(|| entry.desc.clone())
                                .unwrap_or_default(),
                        ),
                    )
                    .into_any_element()
            }))
            .children(
                text.and_then(|text| {
                    text.result
                        .as_ref()
                        .filter(|result| result.as_str() != text.text)
                })
                .map(|result| {
                    markdown_view(
                        "pair-agent-result",
                        result.clone(),
                        p,
                        self.text_scale.multiplier(),
                    )
                }),
            )
            .into_any_element()
    }

    fn toggle_pair_log(&mut self, session: &str, id: &str, cx: &mut Context<Self>) {
        self.pairing.poll = None;
        if self
            .pairing
            .log
            .as_ref()
            .is_some_and(|log| log.session == session && log.id == id)
        {
            self.pairing.log = None;
        } else {
            self.pairing.log = Some(AgentDetail::new(session.into(), id.into(), true));
            self.request(ClientMessage::AgentLoad {
                session_id: session.into(),
                id: id.into(),
            });
            self.request(ClientMessage::AgentActivity {
                session_id: session.into(),
                since: vec![(id.into(), 0.)],
            });
            let owner = self.store.current.clone();
            let (session, id) = (session.to_owned(), id.to_owned());
            self.pairing.poll = Some(cx.spawn(async move |app, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    let keep = app
                        .update(cx, |app, _| {
                            let visible = app.store.current == owner
                                && app.panel == PanelId::Pair
                                && app.window_visible
                                && !app.panel_ui.hidden;
                            if !visible || !app.store.connected() {
                                app.pairing.log = None;
                                return false;
                            }
                            let Some(agent) = app
                                .pair_rows()
                                .iter()
                                .find(|row| row.id == session)
                                .and_then(|row| row.agents.iter().find(|agent| agent.id == id))
                            else {
                                return false;
                            };
                            let live =
                                matches!(agent.state, AgentState::Running | AgentState::Waiting);
                            let since = app
                                .pairing
                                .log
                                .as_ref()
                                .and_then(|log| log.activity.as_ref())
                                .map_or(0., |log| log.rev);
                            app.request(ClientMessage::AgentLoad {
                                session_id: session.clone(),
                                id: id.clone(),
                            });
                            app.request(ClientMessage::AgentActivity {
                                session_id: session.clone(),
                                since: vec![(id.clone(), since)],
                            });
                            live
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }
}

struct PairDialog {
    source: String,
    // The source cannot control, so the dialog picks its controller.
    incoming: bool,
    // The controller whose save this dialog waits for.
    owner: String,
    picked: Vec<String>,
    desktop: WeakEntity<Desktop>,
    error: Option<String>,
    submission: Option<(String, Vec<String>)>,
    focus: gpui::FocusHandle,
    initial: bool,
}

impl PairDialog {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((owner, targets)) = self.submission.take() else {
            return;
        };
        self.error = None;
        self.owner = owner.clone();
        let dialog = cx.entity().downgrade();
        let sent = self
            .desktop
            .update(cx, |app, cx| {
                app.save_pair(owner, targets, Some(dialog), window, cx)
            })
            .unwrap_or(false);
        if !sent {
            self.error = Some(tr("Not connected").into());
        }
        cx.notify();
    }
}

impl Render for PairDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.submission = None;
        let Some(desktop) = self.desktop.upgrade() else {
            return div();
        };
        if std::mem::take(&mut self.initial) {
            self.focus.focus(window, cx);
        }
        let app = desktop.read(cx);
        let Some(source) = app.store.roster.iter().find(|row| row.id == self.source) else {
            return div();
        };
        let p = app.palette;
        let incoming = self.incoming;
        let by = controller(source);
        let now = if incoming {
            by.map(str::to_owned).into_iter().collect()
        } else {
            controls(source).to_vec()
        };
        let mut folders = vec![source.cwd.as_str()];
        let mut rows = Vec::new();
        for row in &app.store.roster {
            let fits = if incoming {
                by.map_or_else(|| can_control(row), |id| id == row.id)
            } else {
                controls(row).is_empty()
                    && controller(row).is_none_or(|id| id == source.id)
            };
            if fits && row.id != source.id {
                rows.push((
                    &row.cwd,
                    &row.id,
                    &row.name,
                    &row.provider,
                    row.account_id.as_deref(),
                    row.account_name.as_deref(),
                ));
            }
        }
        for row in &app.store.past {
            if !incoming
                && now.contains(&row.id)
                && !app.store.roster.iter().any(|open| open.id == row.id)
            {
                rows.push((
                    &row.cwd,
                    &row.id,
                    &row.name,
                    &row.provider,
                    row.account_id.as_deref(),
                    row.account_name.as_deref(),
                ));
            }
        }
        for (cwd, ..) in &rows {
            if !folders.contains(&cwd.as_str()) {
                folders.push(cwd);
            }
        }
        let targets = now
            .iter()
            .chain(
                rows.iter()
                    .map(|(_, id, ..)| *id)
                    .filter(|id| !now.contains(id)),
            )
            .filter(|id| self.picked.contains(id))
            .cloned()
            .collect::<Vec<_>>();
        let busy = app.pairing.saves.contains_key(&self.owner);
        let enabled = !busy && targets != now;
        self.submission = if !enabled {
            None
        } else if !incoming {
            Some((source.id.clone(), targets.clone()))
        } else {
            by.or(targets.first().map(String::as_str)).map(|owner| {
                let row = app.store.roster.iter().find(|row| row.id == owner);
                let mut list = row.map_or(&[][..], controls).to_vec();
                list.retain(|id| *id != source.id);
                if by.is_none() {
                    list.push(source.id.clone());
                }
                (owner.to_owned(), list)
            })
        };
        let focus = self.focus.clone();
        let first_id = folders.iter().find_map(|folder| {
            rows.iter()
                .find(|(cwd, ..)| cwd.as_str() == *folder)
                .map(|(_, id, ..)| *id)
        });
        let mut list = div()
            .id("pair-dialog-list")
            .flex()
            .flex_col()
            .gap(px(8.))
            .mx(px(-8.))
            .max_h((window.viewport_size().height * 0.44).min(px(420.)))
            .overflow_y_scroll();
        for folder in folders {
            let group = rows
                .iter()
                .filter(|(cwd, ..)| cwd.as_str() == folder)
                .map(|(_, id, name, provider, account_id, account)| {
                    let checked = self.picked.contains(id);
                    let id = (*id).clone();
                    let label = (*name).clone();
                    let account = account_label(*account_id, *account);
                    let provider = match provider {
                        Provider::Codex => Some(("Codex", "Runs on Codex")),
                        Provider::Opencode => Some(("OpenCode", "Runs on OpenCode")),
                        _ => None,
                    };
                    Checkbox::new((
                        ElementId::from("pair-pick"),
                        gpui::SharedString::from(id.clone()),
                    ))
                    .when(first_id == Some(&id), |row| row.track_focus(&focus))
                    .cursor_pointer()
                    .w_full()
                    .h(px(38.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .hover(|row| row.bg(p.soft))
                    .focus_visible(|row| {
                        row.shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(0.), p.accent_text)
                                .spread_radius(px(2.)),
                        ])
                    })
                    .accessibility_label(
                        account
                            .map_or_else(|| label.clone(), |account| format!("{label}, {account}")),
                    )
                    .checked(checked)
                    .disabled(busy)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .h_full()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(p.muted)
                                    .when(checked, |box_| {
                                        let accent =
                                            p.appearance.color("--accent-solid").unwrap_or(p.fill);
                                        box_.bg(accent).border_color(accent).child(
                                            chrome_icon(IconName::Check).size(px(12.)).text_color(
                                                p.appearance
                                                    .color("--on-accent")
                                                    .unwrap_or(p.on_fill),
                                            ),
                                        )
                                    }),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .children(provider.map(|(label, tooltip)| {
                                div()
                                    .id("pair-provider")
                                    .flex_none()
                                    .ml(px(6.))
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(p.ink.opacity(0.4))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .opacity(0.8)
                                    .tooltip(move |window, cx| {
                                        crate::theme::Tip::new(tr(tooltip))
                                            .build(window, cx)
                                    })
                                    .child(tr(label))
                            }))
                            .children(account.map(|account| {
                                div()
                                    .max_w(gpui::relative(0.4))
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(p.muted)
                                    .child(account.to_owned())
                            })),
                    )
                    .on_change({
                        let view = cx.entity().downgrade();
                        move |_, _, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if let Some(index) =
                                    view.picked.iter().position(|picked| picked == &id)
                                {
                                    view.picked.remove(index);
                                } else {
                                    if view.incoming {
                                        view.picked.clear();
                                    }
                                    view.picked.push(id.clone());
                                }
                                cx.notify();
                            });
                        }
                    })
                })
                .collect::<Vec<_>>();
            if !group.is_empty() {
                list = list.child(
                    div()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(8.))
                                .py(px(4.))
                                .text_color(p.faint)
                                .text_size(px(12.))
                                .child(chrome_icon(IconName::Folder).size(px(12.)).mx(px(2.)))
                                .child(div().truncate().child(basename(folder).to_owned())),
                        )
                        .children(group),
                );
            }
        }
        let own_row = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(10.))
            .h(px(40.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(p.soft)
            .child(pair_icon().text_color(p.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(source.name.clone()),
            )
            .children(
                account_label(source.account_id.as_deref(), source.account_name.as_deref()).map(
                    |name| {
                        div()
                            .max_w(gpui::relative(0.4))
                            .truncate()
                            .text_size(px(13.))
                            .text_color(p.muted)
                            .child(name.to_owned())
                    },
                ),
            );
        let submit = if !now.is_empty() && targets.is_empty() {
            tr("Unpair")
        } else {
            tr("Pair")
        };
        let choices = if rows.is_empty() {
            div()
                .text_color(p.muted)
                .child(tr("No sessions to pair"))
                .into_any_element()
        } else {
            list.into_any_element()
        };
        let own = own_row.into_any_element();
        let (top, bottom) = if incoming {
            (choices, own)
        } else {
            (own, choices)
        };
        kit::compact_body(tr("Pair sessions"), None, p)
            .child(kit::labeled(tr("Controller"), top, p))
            .child(kit::labeled(tr("Controls"), bottom, p))
            .children(self.error.as_ref().map(|error| {
                div()
                    .id("pair-dialog-error")
                    .role(Role::Alert)
                    .text_color(p.red)
                    .child(error.clone())
            }))
            .child(
                kit::actions()
                    .child(div().flex_none().child(kit::cancel_button(tr("Cancel"), p)))
                    .child(
                        kit::primary_button("pair-save", submit, p, cx)
                            .kit_disabled(!enabled)
                            .when(first_id.is_none(), |button| button.track_focus(&focus))
                            .on_click(cx.listener(|view, _, window, cx| view.submit(window, cx))),
                    ),
            )
    }
}
