use super::Desktop;
use crate::{
    dock::chrome_icon,
    i18n::{tr, trf},
    protocol::{
        ClientMessage, HeadsUp, HeadsUpActionKind, PeerAsk, PinnedAsk, ServerEvent, TerminalAsk,
        TerminalSession,
    },
    theme::TypeRole,
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Role, StatefulInteractiveElement, Styled, Task,
    Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(PartialEq, Eq)]
pub(crate) struct VisiblePermission {
    pub id: String,
    pub keyboard_blocked: bool,
}

#[derive(Default)]
pub(super) struct HeadsUpState {
    visible: Vec<VisiblePermission>,
    composer_ready: bool,
    answering: HashMap<(String, String), Instant>,
    session: Option<String>,
    seen: HashSet<String>,
    fresh: Option<String>,
    timer: Option<Task<()>>,
    open: bool,
    capture_fixture: bool,
    stack_trigger: Option<gpui::FocusHandle>,
    expanded: Option<String>,
    pin_diffs: HashSet<String>,
    flow_height: std::rc::Rc<std::cell::Cell<gpui::Pixels>>,
    thin_line: ThinLine,
}

/// Robot off: whether the turn line shows, and since when. Written by the line, read here to drop the heads-ups.
pub(crate) type ThinLine = std::rc::Rc<std::cell::Cell<(bool, Option<Instant>)>>;
// From 4px above the empty 40px slot down to 10px above the composer (web: .hus translateY(--rsh - 6px)).
const THIN_DROP: f32 = 34.;

impl HeadsUpState {
    pub(super) fn reset_viewport(&mut self) {
        self.visible.clear();
        self.composer_ready = false;
        self.flow_height.set(px(0.));
    }

    pub(super) fn flow_height(&self) -> gpui::Pixels {
        self.flow_height.get()
    }

    pub(super) fn clear_answers(&mut self) {
        self.answering.clear();
    }

    pub(super) fn finish_answer(&mut self, session: &str, id: &str) {
        self.answering
            .retain(|(sid, ask), _| sid != session || ask != id);
    }
}

enum Entry {
    Terminal(TerminalSession, TerminalAsk),
    Notice(HeadsUp),
    Plugin,
    Capture(&'static str),
}

impl Entry {
    fn key(&self) -> String {
        match self {
            Self::Terminal(_, ask) => format!("terminal:{}", ask.id),
            Self::Notice(notice) => notice.id.clone(),
            Self::Plugin => "plugin".to_owned(),
            Self::Capture(label) => (*label).to_owned(),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Terminal(session, ask) => format!(
                "{} · {} · {}",
                tr("Terminal"),
                session.name.as_deref().unwrap_or(tr("Terminal")),
                ask.title
                    .as_deref()
                    .or(ask.command.as_deref())
                    .unwrap_or(&ask.summary),
            ),
            // The server keeps these two in English: `local_heads_up_ask` matches on them.
            Self::Notice(notice) => match notice.text.as_str() {
                "A command is waiting for you" => tr("A command is waiting for you").to_owned(),
                "A file edit is waiting for you" => tr("A file edit is waiting for you").to_owned(),
                text => text.to_owned(),
            },
            Self::Plugin => tr("Plugin heads-up").to_owned(),
            Self::Capture(label) => (*label).to_owned(),
        }
    }

    // Web `.hu-draft`: a lone agent draft shows one line of its text under the title, so Send is an informed click.
    fn link_draft_text(&self, p: crate::theme::Palette, meta: gpui::Pixels) -> Option<gpui::Div> {
        let Self::Notice(notice) = self else { return None };
        notice.link_draft.as_ref()?;
        Some(
            // `.tx:has(>.hu-draft)` pads 2px; `.hu-draft` stacks with a 1px gap and a 1.4 line under the title.
            div()
                .min_w_0()
                .py(px(2.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().truncate().text_color(p.ink).child(notice.text.clone()))
                .when(!notice.detail.is_empty(), |text| text.child(
                    div().truncate().text_size(meta).line_height(meta * 1.4).text_color(p.muted).child(notice.detail.clone()),
                )),
        )
    }

    fn diff(&self) -> Option<&crate::protocol::DiffDetail> {
        match self {
            Self::Notice(notice) => notice.ask.as_ref()?.detail.as_ref(),
            Self::Terminal(_, ask) => ask.detail.as_ref(),
            Self::Plugin | Self::Capture(_) => None,
        }
    }

    fn claims(&self) -> Option<&HeadsUp> {
        match self {
            Self::Notice(notice) if notice.claims.is_some() || notice.closing.is_some() => {
                Some(notice)
            }
            _ => None,
        }
    }
}

impl Desktop {
    pub(crate) fn thin_line(&self) -> ThinLine {
        self.heads_up.thin_line.clone()
    }

    pub(crate) fn capture_heads_up_stack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_chrome_menu(window, cx);
        self.close_project_commands();
        self.dismiss_composer_overlay(cx);
        self.heads_up.capture_fixture = true;
        self.heads_up.stack_trigger.get_or_insert_with(|| cx.focus_handle()).focus(window, cx);
        self.heads_up.session.clone_from(&self.store.current);
        self.heads_up.open = true;
        cx.notify();
    }

    /// Capture-only: an open plugin heads-up shaped like the CLI's tip notice (no server event).
    pub(crate) fn capture_plugin_heads_up(&mut self, long: bool, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone() else { return };
        let body = if long {
            "Claude reads files in parallel when a task touches many of them, so a broad refactor across forty modules can finish its survey in one turn instead of forty. Ask it to plan first when the change is risky, then review the plan before any edit lands, and keep each step small enough to undo."
        } else {
            "Claude can read several files at once, so asking about a whole folder is faster than one file at a time."
        };
        let labels = if long {
            ["Learn more about parallel reads", "Knew this already, thanks", "Dismiss"]
        } else {
            ["Learn more", "Knew this already", "Dismiss"]
        };
        let button = |label: &str, dismiss: bool| serde_json::json!({
            "type": "Box", "props": { "marginRight": 3 },
            "children": [{
                "type": "Button",
                "props": if dismiss { serde_json::json!({ "role": "dismiss" }) } else { serde_json::json!({}) },
                "press": { "plugin": "capture", "handle": 0 },
                "children": [label],
            }],
        });
        let tree = serde_json::json!({
            "type": "Box", "props": { "flexDirection": "column", "marginTop": 1 },
            "children": [
                { "type": "Text", "props": { "wrap": "wrap" }, "children": [
                    { "type": "Text", "children": [
                        { "type": "Text", "props": { "color": "claude" }, "children": ["✦"] },
                        { "type": "Text", "children": [" Heads up · "] },
                    ] },
                    body,
                ] },
                { "type": "Box", "props": { "marginLeft": 2, "flexWrap": "wrap" }, "children": [
                    button(labels[0], false), button(labels[1], false), button(labels[2], true),
                ] },
            ],
        });
        let Ok(tree) = serde_json::from_value::<crate::protocol::UiNode>(tree) else { return };
        // Late, so the session's first notifications message cannot clear it.
        let timer = cx.background_executor().timer(Duration::from_millis(1500));
        cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |app, cx| {
                app.store.plugin_bands.insert(session, tree);
                app.plugin_notice_open = true;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn heads_up_capture_open(&self) -> bool {
        self.heads_up.open
    }

    pub(crate) fn heads_up_trigger(&self) -> Option<&gpui::FocusHandle> {
        self.heads_up.stack_trigger.as_ref()
    }

    pub(crate) fn close_heads_up_stack(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.heads_up.open) {
            cx.notify();
        }
    }
    pub(crate) fn heads_up_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &'static str,
        primary: bool,
        cx: &App,
    ) -> Button {
        let p = self.palette;
        let (background, foreground, hover) = if primary {
            (
                p.appearance.color("--accent-solid").unwrap_or(p.accent),
                p.appearance.color("--on-accent").unwrap_or(p.on_fill),
                p.appearance.color("--coral-deep").unwrap_or(p.accent),
            )
        } else {
            // --track with a --line2 ring: the web's --soft is ~1.1:1 on the card's --surface.
            (p.appearance.color("--track").unwrap_or(p.hover), p.ink, p.line2)
        };
        let ring = if primary { background } else { p.line2 };
        Button::new(id).cursor_pointer()
            .label(label)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(background)
                    .foreground(foreground)
                    .hover(hover)
                    .active(hover),
            )
            .bg(background)
            .text_color(foreground)
            .flex_none()
            .h(px(32.))
            .px(px(10.))
            .text_size(px(13.))
            .line_height(px(18.))
            .rounded(px(6.))
            .border_1()
            .border_color(ring)
    }

    fn local_heads_up_ask<'a>(&self, notice: &'a HeadsUp) -> Option<(&'a str, bool)> {
        let action = notice.action.as_ref()?;
        if action.kind != HeadsUpActionKind::Review || !notice.id.starts_with("perm:") {
            return None;
        }
        match self
            .store
            .active
            .pending_asks
            .get(&action.target)
            .map(|event| &event.body)
        {
            Some(ServerEvent::Permission {
                questions: None,
                plan: None,
                default_to_no,
                ..
            }) => Some((&action.target, default_to_no.unwrap_or(false))),
            None if notice.text.starts_with("A command ")
                || notice.text.starts_with("A file edit ") =>
            {
                Some((&action.target, false))
            }
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn report_visible_permission_asks(
        &mut self,
        session: &str,
        visible: Vec<VisiblePermission>,
        cx: &mut Context<Self>,
    ) {
        if self.is_selected(session) && self.heads_up.visible != visible {
            self.heads_up.visible = visible;
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn report_permission_composer_ready(&mut self, ready: bool) {
        self.heads_up.composer_ready = ready;
    }

    #[allow(dead_code)]
    pub(crate) fn answer_visible_permission_from_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.answer_visible_permission(true, window, cx)
    }

    pub(crate) fn permission_reply_pending(&self, session: &str, id: &str) -> bool {
        self.heads_up
            .answering
            .contains_key(&(session.to_owned(), id.to_owned()))
    }

    pub(crate) fn send_permission_answer(
        &mut self,
        message: ClientMessage,
        cx: &mut Context<Self>,
    ) -> bool {
        let ClientMessage::PermissionAnswer { session_id, id, .. } = &message else {
            return false;
        };
        if !self.can_write() || self.permission_reply_pending(session_id, id) {
            return false;
        }
        let key = (session_id.clone(), id.clone());
        if !self.request(message) {
            return false;
        }
        let sent_at = Instant::now();
        self.heads_up.answering.insert(key.clone(), sent_at);
        let timer = cx.background_executor().timer(Duration::from_secs(5));
        cx.spawn(async move |app, cx| {
            timer.await;
            let _ = app.update(cx, |app, cx| {
                if app.heads_up.answering.get(&key) == Some(&sent_at) {
                    app.heads_up.answering.remove(&key);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
        true
    }

    fn is_action_heads_up(notice: &HeadsUp) -> bool {
        notice.need || notice.claims.is_some() || notice.closing.is_some()
    }

    #[allow(dead_code)]
    pub(crate) fn conversation_owns_heads_up(&self, notice: &HeadsUp) -> bool {
        !Self::is_action_heads_up(notice)
    }

    pub(crate) fn permission_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        let allow = key.key == "enter";
        if (!allow && key.key != "n")
            || key.modifiers.modified()
            || event.is_held
            || event.prefer_character_input
        {
            return false;
        }
        self.answer_visible_permission(allow, window, cx)
    }

    pub(super) fn deny_visible_permission(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.answer_visible_permission(false, window, cx)
    }

    fn answer_visible_permission(
        &mut self,
        allow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_write()
            || !self.heads_up.composer_ready
            || crate::shell::modal_open(window, cx)
            || self.dock_open
            || self.panel_ui.expanded
            || self.panel_ui.runbar.open
        {
            return false;
        }
        let editor = self.composer.read(cx);
        let focus = editor.focus_handle(cx);
        if editor.text().len() != 0
            || window.focused(cx).is_some_and(|current| {
                current != self.conversation_focus && (!allow || current != focus)
            })
        {
            return false;
        }
        let Some((id, blocked, default_to_no)) = self
            .heads_up
            .visible
            .iter()
            .filter_map(|visible| {
                let event = self.store.active.pending_asks.get(&visible.id)?;
                match &event.body {
                    ServerEvent::Permission {
                        default_to_no,
                        questions: None,
                        plan: None,
                        ..
                    } => Some((
                        event.seq,
                        &visible.id,
                        visible.keyboard_blocked,
                        default_to_no.unwrap_or(false),
                    )),
                    _ => None,
                }
            })
            .min_by_key(|(seq, ..)| *seq)
            .map(|(_, id, blocked, default_to_no)| (id.clone(), blocked, default_to_no))
        else {
            return false;
        };
        if blocked || (allow && default_to_no) {
            return false;
        }
        let Some(session_id) = self.store.current.clone() else {
            return false;
        };
        if !self.send_permission_answer(
            ClientMessage::PermissionAnswer {
                session_id,
                id: id.clone(),
                allow,
                reply: None,
            },
            cx,
        ) {
            return false;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
        true
    }

    pub(super) fn render_action_heads_ups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.store.current.clone();
        let notices = session
            .as_ref()
            .and_then(|id| self.store.notifications.get(id));
        let pins = notices.map_or(&[][..], |notices| &notices.group_asks[..]);
        let pin_scope = tr("sub-sessions");
        let mut terminal: Vec<_> = self
            .store
            .terminal
            .iter()
            .flat_map(|session| session.asks.iter().map(move |ask| (session, ask)))
            .collect();
        terminal.sort_by(|(_, a), (_, b)| a.at.total_cmp(&b.at));
        let mut entries: Vec<_> = terminal
            .into_iter()
            .map(|(session, ask)| {
                let mut session = session.clone();
                session.asks.clear();
                Entry::Terminal(session, ask.clone())
            })
            .collect();
        if let Some(notices) = notices {
            entries.extend(
                notices
                    .heads_ups
                    .iter()
                    .filter(|notice| {
                        Self::is_action_heads_up(notice)
                            && !(notice.id.starts_with("perm:")
                                && notice.action.as_ref().is_some_and(|action| {
                                    action.kind == HeadsUpActionKind::Review
                                        && self
                                            .heads_up
                                            .visible
                                            .iter()
                                            .any(|visible| visible.id == action.target)
                                }))
                            && !notice.ask.as_ref().is_some_and(|ask| {
                                pins.iter().any(|pin| {
                                    pin.ask.session_id == ask.session_id && pin.ask.id == ask.id
                                })
                            })
                    })
                    .cloned()
                    .map(Entry::Notice),
            );
        }
        if session
            .as_ref()
            .is_some_and(|id| self.store.plugin_bands.contains_key(id))
        {
            entries.push(Entry::Plugin);
        }
        if self.heads_up.capture_fixture {
            entries.extend([Entry::Capture("Review changes"), Entry::Capture("Command finished")]);
        }
        let keys: Vec<_> = entries.iter().map(Entry::key).collect();
        let many = entries.len() > 1;
        let switched = self.heads_up.session != session;
        if switched {
            self.heads_up.session.clone_from(&session);
            self.heads_up.fresh = None;
            self.heads_up.timer = None;
            self.heads_up.open = false;
            self.heads_up.expanded = None;
        } else if let Some(added) = keys.iter().find(|key| !self.heads_up.seen.contains(*key)) {
            self.heads_up.fresh = Some(added.clone());
            let timer = cx.background_executor().timer(Duration::from_secs(4));
            self.heads_up.timer = Some(cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = weak.update(cx, |app, cx| {
                    app.heads_up.fresh = None;
                    cx.notify();
                });
            }));
        }
        if !switched {
            for entry in &entries {
                let key = entry.key();
                if entry.claims().is_some() && !self.heads_up.seen.contains(&key) {
                    self.heads_up.expanded = Some(key);
                    self.heads_up.open = many;
                    break;
                }
            }
        }
        if self.heads_up.expanded.as_ref().is_some_and(|key| !keys.contains(key)) {
            self.heads_up.expanded = None;
        }
        self.heads_up.pin_diffs.retain(|key| !switched && pins.iter().any(|pin| pin.id == *key));
        self.heads_up.seen = keys.iter().cloned().collect();
        if !many {
            self.heads_up.open = false;
        }
        if entries.is_empty() && pins.is_empty() {
            self.heads_up.flow_height.set(px(0.));
            return None;
        }
        let p = self.palette;
        let viewport = window.viewport_size();
        let compact_open = self.heads_up.open && viewport.height < px(500.);
        let room = self.heads_up_room(window) + if compact_open { px(30.) } else { px(0.) };
        let width = (viewport.width - px(24.)).max(px(0.)).min(px(620.));
        let pins_height = (viewport.height * 0.36).min(px(320.))
            .min(if entries.is_empty() { room } else { room * 0.5 });
        let has_pins = !pins.is_empty();
        let motion = window.is_visible() && !cx.reduce_motion() && !self.lite_mode();
        let pinned = has_pins.then(|| {
            div()
                .id("pinned-asks")
                .role(Role::Group)
                .aria_label(trf("Asks waiting in {where}", &[("where", &pin_scope)]))
                .flex()
                .flex_col()
                .gap(px(6.))
                .max_h(pins_height)
                .p(px(2.))
                .children((pins.len() > 1).then(|| {
                    div().flex_none().px(px(4.)).py(px(2.))
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .text_color(p.muted)
                        .child(trf("{n} asks waiting in {where}", &[("n", &pins.len()), ("where", &pin_scope)]))
                }))
                .child(
                    div().id("pinned-ask-list")
                        .flex().flex_col().min_h_0().gap(px(6.)).overflow_y_scroll()
                        .children(pins.iter().map(|pin| self.render_pinned_ask(pin, cx))),
                )
        });
        let strip = viewport.width >= px(720.) && session.is_some();
        let flow_height = self.heads_up.flow_height.clone();
        // Heads-ups sit right on the robot strip, 4px above the robot-off line (web: .hus), and 30px up with no strip.
        let flow_margin = if compact_open {
            px(0.)
        } else if strip && self.panel_ui.preferences.hide_robot {
            px(4.)
        } else if strip {
            px(30.) - (self.working_strip_height() - px(34.)).min(px(30.))
        } else {
            px(30.)
        };
        // Robot off and no line: a paint-only offset into the empty slot, so the chat's edge stays put.
        let drop = if strip && !compact_open && self.panel_ui.preferences.hide_robot {
            let (shown, since) = self.heads_up.thin_line.get();
            let t = since.filter(|_| motion).map_or(1., |since| (since.elapsed().as_secs_f32() / 0.2).min(1.));
            if t < 1. {
                window.request_animation_frame();
            }
            let eased = crate::theme::bezier(crate::theme::OUT, t);
            THIN_DROP * if shown { 1. - eased } else { eased }
        } else {
            0.
        };
        let mut column = div()
            .id("action-heads-ups")
            .role(Role::Group)
            .aria_label(tr("Heads-ups"))
            .flex()
            .flex_col()
            .gap(px(5.))
            .mb(flow_margin)
            .w_full()
            .relative()
            .top(px(drop))
            .max_w(width)
            .text_size(self.text_scale.size(TypeRole::Ui))
            .child(gpui::canvas(
                move |bounds, _, _| flow_height.set(bounds.size.height + flow_margin),
                |_, _, _, _| {},
            ).absolute().inset_0())
            .children(pinned);
        if !many {
            return Some(
                column
                    .children(
                        entries.first().and_then(|entry| {
                            self.heads_up_row(entry, session.as_deref(), false, window, cx)
                        }),
                    )
                    .into_any_element(),
            );
        }

        let fresh = self
            .heads_up
            .fresh
            .as_ref()
            .and_then(|key| keys.iter().position(|id| id == key));
        let top = &entries[fresh.unwrap_or(0)];
        let label = top.label();
        let accessible_label = trf("{label}, {n} more heads-ups", &[("label", &label), ("n", &(entries.len() - 1))]);
        let urgent = matches!(top, Entry::Terminal(..))
            || matches!(top, Entry::Notice(notice) if notice.need);
        let dot_color = if urgent { p.accent } else { p.appearance.color("--coral-soft").unwrap_or(p.accent) };
        let draft = top.link_draft_text(p, self.text_scale.size(TypeRole::Meta));
        let wide_draft = draft.is_some();
        let badge_label = draft.unwrap_or_else(|| div().min_w_0().truncate().text_color(p.ink).child(label));
        let badge_label = if motion {
            badge_label.with_animation(
                (gpui::ElementId::from("heads-up-badge-label"), gpui::SharedString::from(top.key())),
                Animation::new(Duration::from_millis(200))
                    .with_easing(|t| crate::theme::bezier(crate::theme::OUT, t)),
                |label, progress| label.relative().top(px(4. * (1. - progress))).opacity(progress),
            ).into_any_element()
        } else {
            badge_label.into_any_element()
        };
        let count = entries.len() - 1;
        let open = self.heads_up.open;
        let stack_trigger = self.heads_up.stack_trigger.get_or_insert_with(|| cx.focus_handle()).clone();
        let ring = window.use_keyed_state(
            (
                gpui::ElementId::from("heads-up-ring"),
                gpui::SharedString::from(session.clone().unwrap_or_default()),
            ),
            cx,
            |_, _| crate::theme::HoverFade::default(),
        );
        let ring_opacity = ring.update(cx, |ring, cx| {
            ring.opacity_over(fresh.is_some(), 0.3, window, cx)
        });
        let detail_button = (top.diff().is_some() || top.claims().is_some()).then(|| {
            let key = top.key();
            self.heads_up_button(
                "heads-up-badge-detail",
                tr(if top.diff().is_some() { "Diff" } else { "Show" }),
                false,
                cx,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                app.heads_up.expanded = Some(key.clone());
                app.heads_up.open = true;
                cx.notify();
            }))
        });
        // The web `.hu-badge` fits its content up to 420px instead of stretching.
        let badge = div()
            .id("heads-up-badge")
            .relative()
            .self_start()
            .flex()
            .items_center()
            .gap(px(5.))
            .max_w(px(if wide_draft { 520. } else { 420. }).min(width))
            .min_h(px(36.))
            .pr(px(5.))
            .when(wide_draft, |badge| badge.py(px(3.)))
            .rounded(px(9.))
            .border_1()
            .border_color(
                if urgent {
                    p.accent.opacity(0.45)
                } else {
                    p.line
                },
            )
            .bg(p.surface)
            .child(
                div()
                    .id("heads-up-stack-status")
                    .flex_shrink_1()
                    .min_w(px(56.))
                    .aria_expanded(open)
                    .child(
                        Button::new("heads-up-stack").cursor_pointer()
                            .track_focus(&stack_trigger)
                            .ghost()
                            .small()
                            .when(wide_draft, |button| button.h_auto())
                            .min_w_0()
                            .max_w_full()
                            .tooltip(tr(if open {
                                "Hide heads-ups"
                            } else {
                                "Show all heads-ups"
                            }))
                            .accessibility_label(accessible_label)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .max_w_full()
                                    .child(
                                        div().size(px(7.)).flex_none().rounded_full().bg(dot_color),
                                    )
                                    .child(badge_label)
                                    .child(
                                        div()
                                            .flex_none()
                                            .px(px(6.))
                                            .rounded(px(6.))
                                            .bg(p.soft)
                                            .text_size(px(12.))
                                            .text_color(p.muted)
                                            .child(format!("+{count}")),
                                    ),
                            )
                            .on_click(cx.listener(|app, _, window, cx| {
                                if let Some(focus) = app.heads_up.stack_trigger.as_ref() {
                                    focus.focus(window, cx);
                                }
                                if app.heads_up.open {
                                    app.close_heads_up_stack(cx);
                                } else {
                                    app.close_chrome_menu(window, cx);
                                    app.close_project_commands();
                                    app.dismiss_composer_overlay(cx);
                                    app.heads_up.open = true;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .children(detail_button)
            .children(self.heads_up_buttons(top, session.as_deref(), true, cx))
            .children((ring_opacity > 0.).then(|| {
                div()
                    .absolute()
                    // Flush against the 1px border, like the web ring on its outside line.
                    .inset(px(-1.5))
                    .rounded(px(11.5))
                    .border(px(1.5))
                    .border_color(p.amber.opacity(ring_opacity))
            }));
        if open {
            let unfolded = self.heads_up.expanded.is_some() || self.plugin_notice_open;
            let rows: Vec<_> = entries
                .iter()
                .filter_map(|entry| self.heads_up_row(entry, session.as_deref(), true, window, cx))
                .enumerate()
                .map(|(index, row)| {
                    // `.hub + .hub` draws its top border inside the 36px row.
                    div()
                        .flex_none()
                        .border_t_1()
                        .border_color(if index > 0 { p.line } else { gpui::transparent_black() })
                        .child(row)
                        .into_any_element()
                })
                .collect();
            let height = (room - px(44.) - if has_pins { pins_height } else { px(0.) }).max(px(0.));
            let row_height = px(36.).max(self.text_scale.size(TypeRole::Ui) * 1.3 + px(9.));
            let scroll = window.use_keyed_state("heads-up-rows-scroll", cx, |_, _| {
                gpui::ScrollHandle::new()
            }).read(cx).clone();
            let panel = div()
                .id("heads-up-list")
                .block_mouse_except_scroll()
                .w_full()
                .flex().flex_col()
                .p(px(4.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.surface)
                .shadow(vec![gpui::BoxShadow {
                    color: gpui::black().opacity(0.3),
                    offset: gpui::point(px(0.), px(12.)),
                    blur_radius: px(28.),
                    spread_radius: px(-16.),
                    inset: false,
                }]);
            let panel = if unfolded {
                panel.max_h(height.max(row_height + px(10.))).overflow_y_scroll().children(rows)
            } else {
                panel.child(crate::conversation::notice_rows("heads-up-rows", rows, height, row_height, scroll))
            };
            let panel = if !motion {
                panel.into_any_element()
            } else {
                panel
                    .with_animation(
                        "heads-up-panel-in",
                        gpui::Animation::new(Duration::from_millis(180)),
                        move |panel, progress| {
                            let eased = crate::dock::css_out(progress);
                            panel.relative().top(px(4. * (1. - eased))).opacity(eased)
                        },
                    )
                    .into_any_element()
            };
            column = column
                .on_mouse_down_out(cx.listener(|app, _: &gpui::MouseDownEvent, window, cx| {
                    if let Some(focus) = app.heads_up.stack_trigger.as_ref() {
                        focus.focus(window, cx);
                    }
                    app.close_heads_up_stack(cx);
                }))
                .on_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        if let Some(focus) = app.heads_up.stack_trigger.as_ref() {
                            focus.focus(window, cx);
                        }
                        app.close_heads_up_stack(cx);
                        cx.stop_propagation();
                    }
                }))
                .child(panel);
        }
        Some(column.child(enter_heads_up(badge, "heads-up-badge-in", cx)).into_any_element())
    }

    fn heads_up_row(
        &mut self,
        entry: &Entry,
        session: Option<&str>,
        in_panel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if matches!(entry, Entry::Plugin) {
            return self
                .render_plugin_notice(in_panel, window, cx)
                .map(IntoElement::into_any_element);
        }
        let label = entry.label();
        let key = entry.key();
        let open = self.heads_up.expanded.as_ref() == Some(&key);
        let detail = entry.diff();
        let claims = entry.claims();
        let toggle = (detail.is_some() || claims.is_some()).then(|| {
            let label = if open {
                "Hide"
            } else if detail.is_some() {
                "Diff"
            } else {
                "Show"
            };
            let key = key.clone();
            div().id("heads-up-disclosure").aria_expanded(open).child(
                self.heads_up_button("toggle-heads-up-detail", tr(label), false, cx)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.heads_up.expanded = (app.heads_up.expanded.as_ref() != Some(&key)).then(|| key.clone());
                        cx.notify();
                    })),
            )
        });
        let command = match entry {
            Entry::Notice(notice) => notice
                .ask
                .as_ref()
                .map(|ask| {
                    (
                        ask.tool.as_str(),
                        ask.command.as_deref().unwrap_or(&ask.summary),
                    )
                })
                // Link cards carry note text in the detail, which may itself contain " · ".
                .or_else(|| (!notice.id.starts_with("link-")).then(|| notice.detail.split_once(" · ")).flatten()),
            Entry::Terminal(_, ask) => Some((
                ask.tool.as_str(),
                ask.command.as_deref().unwrap_or(&ask.summary),
            )),
            Entry::Plugin | Entry::Capture(_) => None,
        };
        let fallback_detail = match entry {
            Entry::Notice(notice) if command.is_none() && !notice.detail.is_empty() => {
                Some(notice.detail.clone())
            }
            _ => None,
        };
        let p = self.palette;
        let need = matches!(entry, Entry::Terminal(..))
            || matches!(entry, Entry::Notice(notice) if notice.need);
        let unfolded = open && (detail.is_some() || claims.is_some());
        let draft = entry.link_draft_text(p, self.text_scale.size(TypeRole::Meta));
        let wide_draft = draft.is_some();
        let text = if let Some(draft) = draft {
            draft
        } else if in_panel && unfolded {
            div()
                .min_w_0()
                .child(div().truncate().text_color(p.ink).child(label.clone()))
                .children(command.map(|(tool, command)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .min_w_0()
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(tool.to_owned()))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(p.muted)
                                .font_family(crate::theme::CODE_FONT)
                                .child(command.to_owned()),
                        )
                }))
                .children(fallback_detail.map(|value| {
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.muted)
                        .text_size(self.text_scale.size(TypeRole::Meta))
                        .truncate()
                        .child(value)
                }))
        } else {
            // `.hub .tx`: one line; the title keeps its width and the detail after it ellipsises first.
            let meta = TypeRole::Meta.scaled(1.);
            let line = div().flex().items_center().min_w_0().overflow_hidden();
            match command {
                // `AskText`: the source as `.tq-w`, then the tool in bold and the command in mono.
                Some((tool, command)) => line
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w_full()
                            .truncate()
                            .mr(px(8.))
                            .text_size(meta)
                            .text_color(p.muted)
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(tool.to_owned()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .ml(px(4.))
                            .text_color(p.ink)
                            .font_family(crate::theme::CODE_FONT)
                            .child(command.to_owned()),
                    ),
                None => line
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w_full()
                            .truncate()
                            .text_color(p.ink)
                            .child(label.clone()),
                    )
                    .children(fallback_detail.map(|value| {
                        div()
                            .min_w_0()
                            .truncate()
                            .ml(px(8.))
                            .font_weight(FontWeight::NORMAL)
                            .text_size(meta)
                            .text_color(p.muted)
                            .child(value)
                    })),
            }
        };
        let buttons = self.heads_up_buttons(entry, session, false, cx);
        let actions = (toggle.is_some() || !buttons.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .children(toggle)
                .children(buttons)
        });
        let row = div()
            .id(key.clone())
            .role(Role::Status)
            .aria_label(label)
            // `.hus > .hub`: content-sized up to 420px, coral edge when it needs the user, 14px (`--fs-ui`) text.
            .when(!in_panel, |row| {
                row.flex()
                    .flex_col()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if need { p.accent.opacity(0.45) } else { p.line })
                    .bg(p.surface)
                    .text_size(TypeRole::Ui.scaled(1.))
                    .when(!unfolded, |row| {
                        row.self_start()
                            .max_w(px(if wide_draft { 520. } else { 420. }))
                            .min_h(px(36.))
                            .justify_center()
                            .pt(px(4.))
                            .pr(px(5.))
                            .pb(px(4.))
                            .pl(px(12.))
                    })
                    // `.hus > .hub:has(> .tq-d)`: an unfolded diff or claim list widens it to 620px.
                    .when(unfolded, |row| row.w_full().max_w(px(620.)).p(px(8.)).gap(px(8.)))
            })
            // `.hu-panel .hub`: no card of its own, 36px tall, 4/5/4/12 padding.
            .when(in_panel, |row| {
                row.min_h(px(35.)).flex().flex_col().justify_center().pt(px(4.)).pr(px(5.)).pb(px(4.)).pl(px(12.)).rounded(px(8.))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .line_height(self.text_scale.size(TypeRole::Ui) * 1.3)
                    .gap(px(10.))
                    .min_w_0()
                    .child(div().size(px(7.)).flex_none().rounded_full().bg(if need {
                        p.accent
                    } else {
                        p.appearance.color("--coral-soft").unwrap_or(p.accent)
                    }))
                    .child(text)
                    .children(actions),
            )
            .children(
                detail
                    .filter(|_| open)
                    .map(|diff| self.render_diff(diff, &key, None, &cx.entity())),
            )
            .children(
                claims
                    .zip(session)
                    .filter(|_| open)
                    .map(|(claim, session)| self.render_claim_details(claim, session, cx)),
            );
        Some(if in_panel { row.into_any_element() } else { enter_heads_up(row, "heads-up-row-in", cx) })
    }

    fn heads_up_buttons(
        &self,
        entry: &Entry,
        session: Option<&str>,
        badge: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        match entry {
            Entry::Terminal(_, ask) => self.terminal_ask_buttons(ask, cx),
            Entry::Plugin | Entry::Capture(_) => Vec::new(),
            Entry::Notice(notice) => {
                let Some(session) = session else {
                    return Vec::new();
                };
                let mut buttons = match &notice.ask {
                    Some(ask) => self.peer_buttons(ask, cx),
                    None => self
                        .local_heads_up_ask(notice)
                        .map(|(id, default_to_no)| {
                            self.permission_buttons(session, id, default_to_no, cx)
                        })
                        .unwrap_or_default(),
                };
                if notice.ask.is_none()
                    && notice.claims.is_none()
                    && let Some(action) = &notice.action
                {
                    let action = action.clone();
                    let session = session.to_owned();
                    // The secrets card opens the expanded chat with its rail; the others open the popover at the newest.
                    let secrets = notice.id.starts_with("link-secrets:");
                    let label = match action.kind {
                        HeadsUpActionKind::Review => Some("Review"),
                        HeadsUpActionKind::Switch => Some("Switch"),
                        HeadsUpActionKind::ForceStop => Some("Force stop"),
                        HeadsUpActionKind::Agent => Some("Open agents"),
                        HeadsUpActionKind::Model => Some("Change model"),
                        HeadsUpActionKind::Link => Some("Open"),
                        HeadsUpActionKind::LinkCopy => Some("Copy"),
                        _ => None,
                    };
                    if let Some(label) = label {
                        buttons.push(
                            self.heads_up_button(label, tr(label), false, cx)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if !app.is_selected(&session) {
                                        return;
                                    }
                                    match action.kind {
                                        HeadsUpActionKind::Review => {
                                            if !app.jump_to_conversation_item(
                                                &action.target,
                                                window,
                                                cx,
                                            ) {
                                                app.store.notice =
                                                    Some(tr("The message could not be opened.").into());
                                            }
                                        }
                                        HeadsUpActionKind::Switch => {
                                            app.open_session(action.target.clone(), window, cx)
                                        }
                                        HeadsUpActionKind::ForceStop if app.can_write() => {
                                            app.request(ClientMessage::ForceStop {
                                                session_id: session.clone(),
                                            });
                                        }
                                        HeadsUpActionKind::ForceStop => {
                                            app.store.notice = Some(tr("Not connected").into());
                                        }
                                        HeadsUpActionKind::Model => {
                                            app.open_composer_model_picker(window, cx)
                                        }
                                        HeadsUpActionKind::Agent => {
                                            app.panel = crate::panels::PanelId::Agents;
                                            app.set_side_panel_hidden(false, window, cx);
                                        }
                                        HeadsUpActionKind::Link if secrets => app.open_link_secrets(window, cx),
                                        HeadsUpActionKind::Link => app.show_link_popover(window, cx),
                                        // Older servers' per-secret card; the value comes from link-reveal.
                                        HeadsUpActionKind::LinkCopy => app.reveal_link_secret(
                                            &session,
                                            &action.target,
                                            crate::dock::LinkReveal::Notice,
                                            cx,
                                        ),
                                        _ => {}
                                    }
                                    app.heads_up.open = false;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                }
                // The agent's draft is answered right on the card: Open, Discard, Send.
                if let Some(draft) = &notice.link_draft {
                    for (send, label) in [(false, "Discard"), (true, "Send")] {
                        let draft = draft.clone();
                        let session = session.to_owned();
                        buttons.push(
                            self.heads_up_button(label, tr(label), send, cx)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if app.is_selected(&session) {
                                        app.link_draft(&session, &draft, send, cx);
                                    }
                                }))
                                .into_any_element(),
                        );
                    }
                }
                if !badge && let Some(ask) = &notice.ask {
                    let destination = notice
                        .action
                        .as_ref()
                        .filter(|action| action.kind == HeadsUpActionKind::Switch)
                        .map(|action| action.target.clone())
                        .unwrap_or_else(|| ask.session_id.clone());
                    buttons.push(
                        self.heads_up_button("switch-heads-up", tr("Switch"), false, cx)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_session(destination.clone(), window, cx);
                            }))
                            .into_any_element(),
                    );
                }
                if !badge && notice.dismissable {
                    let id = notice.id.clone();
                    buttons.push(
                        Button::new("dismiss-heads-up").cursor_pointer()
                            .small()
                            .ghost()
                            .size(px(26.))
                            .rounded(px(6.))
                            .icon(chrome_icon(IconName::Close))
                            .tooltip(tr("Dismiss"))
                            .accessibility_label(tr("Dismiss heads-up"))
                            .disabled(!self.can_write())
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(session_id) = app.store.current.clone()
                                    && app.request(ClientMessage::Dismiss {
                                        session_id: session_id.clone(),
                                        id: id.clone(),
                                    })
                                    && let Some(notices) =
                                        app.store.notifications.get_mut(&session_id)
                                {
                                    notices.heads_ups.retain(|notice| notice.id != id);
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    );
                }
                buttons
            }
        }
    }

    fn render_pinned_ask(&self, pin: &PinnedAsk, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let session = pin.ask.session_id.clone();
        let open = self.heads_up.pin_diffs.contains(&pin.id);
        let project = crate::dock::basename(&pin.cwd);
        let target = pin.ask.command.as_deref().unwrap_or(&pin.ask.summary);
        let context = pin.ask.title.as_ref().map_or_else(
            || project.to_owned(),
            |title| format!("{project} · {title}"),
        );
        div()
            .id(pin.id.clone())
            .role(Role::Group)
            .aria_label(format!("{}: {} {target}", pin.name, pin.ask.tool))
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.))
            .p(px(5.))
            .pl(px(10.))
            .rounded(px(9.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .child(
                div().flex().items_center().gap(px(6.)).min_w_0()
                    .child(div().size(px(7.)).flex_none().rounded_full().bg(p.amber))
                    .child(
                        div().flex_1().min_w_0()
                            .child(
                                div().flex().items_center().min_w_0().gap(px(4.))
                                    .child(div().id("pinned-ask-session")
                                        .role(Role::Button).focusable().tab_stop(true)
                                        .aria_label(trf("Open session {name}", &[("name", &pin.name)]))
                                        .min_w_0().truncate().cursor_pointer().text_color(p.accent_text)
                                        .child(pin.name.clone())
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.open_session(session.clone(), window, cx);
                                        })))
                                    .child(div().min_w_0().truncate().text_color(p.muted).child(context)),
                            )
                            .child(div().flex().items_center().gap(px(5.)).min_w_0()
                                .text_size(self.text_scale.size(TypeRole::Meta))
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(pin.ask.tool.clone()))
                                .child(div().min_w_0().truncate().text_color(p.muted)
                                    .font_family(crate::theme::CODE_FONT).child(target.to_owned()))),
                    )
                    .children(pin.ask.detail.as_ref().map(|_| {
                        let key = pin.id.clone();
                        self.heads_up_button("pinned-ask-diff", tr(if open { "Hide" } else { "Diff" }), false, cx)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if !app.heads_up.pin_diffs.remove(&key) {
                                    app.heads_up.pin_diffs.insert(key.clone());
                                }
                                cx.notify();
                            }))
                    }))
                    .children(self.peer_buttons(&pin.ask, cx)),
            )
            .children(pin.ask.detail.as_ref().filter(|_| open)
                .map(|diff| self.render_diff(diff, &pin.id, None, &cx.entity())))
            .into_any_element()
    }

    fn peer_buttons(&self, ask: &PeerAsk, cx: &Context<Self>) -> Vec<AnyElement> {
        self.permission_buttons(&ask.session_id, &ask.id, false, cx)
    }

    fn permission_buttons(
        &self,
        session: &str,
        id: &str,
        default_to_no: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        [(false, "Deny"), (true, "Allow")]
            .into_iter()
            .map(|(allow, label)| {
                let (session_id, id) = (session.to_owned(), id.to_owned());
                self.heads_up_button(label, tr(label), allow != default_to_no, cx)
                    .disabled(!self.can_write() || self.permission_reply_pending(session, &id))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.send_permission_answer(
                            ClientMessage::PermissionAnswer {
                                session_id: session_id.clone(),
                                id: id.clone(),
                                allow,
                                reply: None,
                            },
                            cx,
                        );
                    }))
                    .into_any_element()
            })
            .collect()
    }
}

fn enter_heads_up<E>(element: E, id: &'static str, cx: &App) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    element
        .with_animation(
            id,
            Animation::new(Duration::from_millis(200))
                .with_easing(|t| crate::theme::bezier(crate::theme::OUT, t)),
            |el, t| el.relative().top(px(6. * (1. - t))).opacity(t),
        )
        .into_any_element()
}
