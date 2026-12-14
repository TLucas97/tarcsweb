use crate::i18n::{tr, trf};
use super::pickers::{Picker, SkillRef};
use crate::{
    protocol::{
        ClientMessage, ContextBreakdown, ContextCategory, ContextCategoryKind, ContextDetail,
        LimitKey, McpGroup, McpPhase, McpRow, McpRowState, McpRowStateCase1, McpRowStateCase2, ServerMessage,
    },
    shell::Desktop,
    theme::{Palette, TypeRole},
};
use gpui::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, point,
    prelude::FluentBuilder as _, px, relative, rgb,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    switch::Switch,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Widgets {
    mcp: Vec<McpRow>,
    staged: BTreeMap<String, bool>,
    mcp_loading: bool,
    mcp_live: bool,
    mcp_phase: Option<McpPhase>,
    mcp_error: Option<String>,
    mcp_applying: BTreeMap<String, bool>,
    mcp_applied: bool,
    mcp_scroll: gpui::ScrollHandle,
    mcp_auth: BTreeMap<String, AuthState>,
    // When each Opening or Checking began, so a missing answer times out.
    mcp_auth_at: BTreeMap<String, std::time::Instant>,
    // Short marks after a change lands, by row key: the English key and when it started.
    mcp_flash: BTreeMap<String, (&'static str, std::time::Instant)>,
    usage_open: BTreeSet<String>,
    usage_nested: BTreeSet<String>,
    usage_details: VecDeque<(String, f64, UsageDetail)>,
    usage_hover: Option<gpui::Task<()>>,
    usage_peek: bool,
}

// Checking keeps the sign-in link, so a check that finds no sign-in can still offer Reopen and Check.
enum AuthState {
    Opening,
    Ready { url: String, manual: bool, error: Option<String> },
    Checking { url: String, manual: bool },
    Error(String),
}

const MCP_AUTH_TIMEOUT: Duration = Duration::from_secs(15);
// How long a row shows "Signed in" or "Applied", as on the web.
const MCP_FLASH: Duration = Duration::from_millis(2400);

enum UsageDetail {
    Loading,
    Ready(Option<Vec<ContextDetail>>),
}

#[derive(gpui::IntoElement)]
struct SkillOverflow {
    rows: Vec<(String, Option<String>, bool)>,
    p: Palette,
    lite: bool,
}

#[derive(gpui::IntoElement)]
struct McpHoverRow {
    row: gpui::Stateful<gpui::Div>,
    index: usize,
    fill: Hsla,
    lite: bool,
}

impl gpui::RenderOnce for McpHoverRow {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl gpui::IntoElement {
        let state = window.use_keyed_state(("mcp-hover", self.index), cx, |_, _| {
            std::cell::Cell::new((false, None::<std::time::Instant>))
        });
        let (hovered, changed) = state.read(cx).get();
        let elapsed = changed.map_or(1., |at| (at.elapsed().as_secs_f32() / 0.12).min(1.));
        let animate = !self.lite && !cx.reduce_motion() && window.is_visible() && elapsed < 1.;
        let progress = if animate { crate::dock::css_ease(elapsed) } else { 1. };
        self.row
            .bg(self.fill.opacity(if hovered { progress } else { 1. - progress }))
            .on_hover(move |hovered, window, cx| {
                state.read(cx).set((*hovered, Some(std::time::Instant::now())));
                window.refresh();
            })
            .children(animate.then(|| gpui::canvas(|_, _, _| (), |bounds, _, window, _| {
                if bounds.intersects(&window.content_mask().bounds) {
                    window.request_animation_frame();
                }
            }).absolute().inset_0()))
    }
}

impl gpui::RenderOnce for SkillOverflow {
    fn render(mut self, window: &mut Window, cx: &mut gpui::App) -> impl gpui::IntoElement {
        use gpui::AnimationExt as _;
        let p = self.p;
        let focus = window.use_keyed_state("skill-overflow-focus", cx, |_, cx| cx.focus_handle().tab_stop(true))
            .read(cx).clone();
        let bounds = window.use_keyed_state("skill-overflow-bounds", cx, |_, _| {
            std::rc::Rc::new(std::cell::Cell::new(None::<gpui::Bounds<gpui::Pixels>>))
        }).read(cx).clone();
        let open = focus.is_focused(window) && window.last_input_was_keyboard()
            || bounds.get().is_some_and(|b| b.contains(&window.mouse_position()));
        let record = bounds.clone();
        let count = self.rows.len();
        let tip = bounds.get().filter(|_| open).map(|bounds| {
            self.rows.sort_by_key(|(_, _, lost)| *lost);
            let width = px(300.).min((window.viewport_size().width - px(16.)).max(px(0.)));
            let card = div().id("skill-overflow-tip").role(gpui::Role::Tooltip)
                .w(width).px(px(12.)).py(px(10.)).rounded(px(10.))
                .border_1().border_color(p.line).bg(p.surface).shadow_md()
                .flex().flex_col().gap(px(6.)).text_size(px(12.))
                .children(self.rows.into_iter().map(|(name, desc, lost)| {
                    div().flex().flex_col()
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD)
                            .when(lost, |line| line.text_color(p.faint).line_through())
                            .child(name))
                        .children(if lost { Some("Dropped by the last compaction.".to_owned()) } else { desc }.map(|text| {
                            div().line_clamp(2).text_ellipsis().text_color(p.muted).child(text)
                        }))
                }));
            let card = if self.lite || cx.reduce_motion() {
                card.into_any_element()
            } else {
                card.with_animation("skill-overflow-in", gpui::Animation::new(Duration::from_millis(120)), |card, t| {
                    card.relative().top(px(4. * (1. - crate::dock::css_out(t)))).opacity(t)
                }).into_any_element()
            };
            gpui::deferred(gpui::anchored().anchor(gpui::Anchor::BottomRight)
                .attach(bounds, gpui::Anchor::TopRight).offset(point(px(0.), px(-8.)))
                .child(card)).with_priority(2)
        });
        div().id("composer-skill-overflow")
            .track_focus(&focus)
            .aria_label(trf("{count} more skills", &[("count", &count)]))
            .relative().flex().items_center().h(px(22.)).px(px(7.))
            .rounded(px(6.)).border_1().border_color(p.line)
            .focus_visible(|badge| badge.border_color(p.accent))
            .text_size(px(11.)).text_color(if open { p.ink } else { p.muted })
            .on_hover(|_, window, _| window.refresh())
            .child(gpui::canvas(move |bounds, _, _| record.set(Some(bounds)), |_, _, _, _| {})
                .absolute().inset_0())
            .child(format!("+{count}"))
            .children(tip)
    }
}

fn mcp_source(group: &McpGroup) -> &str {
    match group {
        McpGroup::Pack => "Optional",
        McpGroup::User => "Your servers",
        McpGroup::Project => "Project",
        McpGroup::Claudeai => "claude.ai",
        McpGroup::Plugin => "Plugins",
        McpGroup::Builtin => "Built-in",
        _ => "Other",
    }
}

fn reset_note(at: Option<f64>) -> String {
    let Some(at) = at else {
        return tr("No data yet").into();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as f64;
    let mins = ((at - now) / 60_000.).round().max(0.) as u64;
    if mins < 60 {
        trf("Resets in {m}m", &[("m", &mins)])
    } else if mins < 1440 {
        trf("Resets in {h}h {m}m", &[("h", &(mins / 60)), ("m", &(mins % 60))])
    } else {
        crate::conversation::local_time::weekday_time(at)
            .map_or_else(|| tr("No data yet").into(), |time| trf("Resets {time}", &[("time", &time)]))
    }
}

fn token_count(n: f64) -> String {
    if n >= 1_000_000. {
        let millions = format!("{:.1}", (n / 100_000.).round() / 10.);
        format!("{}M", millions.trim_end_matches(".0"))
    } else if n >= 1000. {
        format!("{:.0}k", (n / 1000.).round())
    } else {
        format!("{n:.0}")
    }
}

fn cost(n: Option<f64>) -> String {
    match n {
        Some(n) if n > 0. && n < 0.005 => "<$0.01".into(),
        Some(n) => format!("${n:.2}"),
        None => "—".into(),
    }
}

impl Desktop {
    pub(super) fn observe_composer_widgets(&mut self, message: &ServerMessage, cx: &mut Context<Self>) {
        match message {
            ServerMessage::ContextDetail {
                session_id,
                category,
                at,
                items,
            } if self.is_selected(session_id) => {
                self.composer_ui.widgets.cache_usage_detail(
                    category.clone(),
                    *at,
                    UsageDetail::Ready(items.clone()),
                );
            }
            ServerMessage::Map { session_id, usage, .. } if self.is_selected(session_id) => {
                if let Some(ContextBreakdown::Case1 { at, categories, .. }) =
                    usage.ctx.as_ref().and_then(|context| context.breakdown.as_ref())
                {
                    for id in categories.iter().filter_map(|category| category.id.as_deref()) {
                        if self.composer_ui.widgets.usage_open.contains(id) {
                            self.load_usage_detail(id, *at);
                        }
                    }
                }
            }
            ServerMessage::McpAuth {
                session_id,
                server,
                url,
                manual,
                checked,
                error,
            } if self.is_selected(session_id) => {
                let widgets = &mut self.composer_ui.widgets;
                widgets.mcp_auth_at.remove(server);
                let auth = &mut widgets.mcp_auth;
                if checked.is_some() {
                    // A check keeps the link it had, so Reopen and Check stay next to the message.
                    match (error, auth.remove(server)) {
                        (None, _) => {}
                        (Some(error), Some(AuthState::Checking { url, manual } | AuthState::Ready { url, manual, .. })) => {
                            auth.insert(server.clone(), AuthState::Ready { url, manual, error: Some(error.clone()) });
                        }
                        (Some(error), _) => {
                            auth.insert(server.clone(), AuthState::Error(error.clone()));
                        }
                    }
                } else if let Some(error) = error {
                    auth.insert(server.clone(), AuthState::Error(error.clone()));
                } else if let Some(url) = url
                    .as_ref()
                    .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                {
                    // Opened at once, like the web client; Reopen stays on the row.
                    cx.open_url(url);
                    auth.insert(
                        server.clone(),
                        AuthState::Ready { url: url.clone(), manual: manual.is_some(), error: None },
                    );
                } else {
                    // Nothing to open: the server already refreshed the row.
                    auth.remove(server);
                }
            }
            _ => {}
        }
        if let ServerMessage::Mcp {
            session_id,
            servers,
            live,
            phase,
            error,
        } = message
            && self.is_selected(session_id)
        {
            let widgets = &mut self.composer_ui.widgets;
            let now = std::time::Instant::now();
            let mut flashed = false;
            for row in servers.iter().filter(|row| matches!(row.state, Some(McpRowState::Case1(McpRowStateCase1::Connected)))) {
                let was = widgets.mcp.iter().find(|old| old.key == row.key);
                if was.is_some_and(|old| matches!(old.state, Some(McpRowState::Case1(McpRowStateCase1::NeedsAuth)))) {
                    widgets.mcp_flash.insert(row.key.clone(), ("Signed in", now));
                    flashed = true;
                }
            }
            widgets.mcp.clone_from(servers);
            widgets.mcp_loading = false;
            widgets.mcp_live = *live;
            widgets.mcp_phase.clone_from(phase);
            widgets.mcp_error.clone_from(error);
            if !widgets.mcp_applying.is_empty() {
                if error.is_some() {
                    widgets.staged.append(&mut widgets.mcp_applying);
                } else if phase.is_none() {
                    let before: Vec<String> = widgets.mcp_applying.keys().cloned().collect();
                    widgets.mcp_applying.retain(|key, enabled| servers.iter()
                        .any(|row| row.key == *key && (row.pending.is_some() || row.on != *enabled)));
                    widgets.mcp_applied = widgets.mcp_applying.is_empty();
                    for key in before.into_iter().filter(|key| !widgets.mcp_applying.contains_key(key)) {
                        widgets.mcp_flash.insert(key, ("Applied", now));
                        flashed = true;
                    }
                }
            }
            if flashed {
                // One re-render after the marks expire clears them.
                cx.spawn(async move |weak, cx| {
                    cx.background_executor().timer(MCP_FLASH + Duration::from_millis(100)).await;
                    let _ = weak.update(cx, |app, cx| {
                        app.composer_ui.widgets.mcp_flash.retain(|_, (_, at)| at.elapsed() < MCP_FLASH);
                        cx.notify();
                    });
                })
                .detach();
            }
            widgets.mcp_auth.retain(|name, _| {
                servers.iter().any(|row| {
                    row.key == *name
                        && matches!(
                            row.state,
                            Some(McpRowState::Case1(McpRowStateCase1::NeedsAuth))
                        )
                })
            });
            widgets
                .staged
                .retain(|key, on| servers.iter().any(|row| row.key == *key && row.on != *on));
        }
    }

    pub(super) fn open_composer_mcp(&mut self) {
        if let Some(session_id) = self.store.current.clone() {
            self.composer_ui.widgets.staged.clear();
            self.composer_ui.widgets.mcp_applied = false;
            self.composer_ui.widgets.mcp_loading =
                self.request(ClientMessage::McpStatus { session_id });
        }
    }

    // Boots this session's Claude Code without a message, so connectors, plugins and live states show up.
    fn start_composer_mcp(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        if self.request(ClientMessage::Warm { session_id, style: None, spare: None }) {
            let widgets = &mut self.composer_ui.widgets;
            widgets.mcp_phase = Some(McpPhase::Starting);
            widgets.mcp_error = None;
            cx.notify();
        }
    }

    // Opening or Checking; becomes an error if the server never answers.
    fn start_mcp_wait(&mut self, key: String, state: AuthState, cx: &mut Context<Self>) {
        let widgets = &mut self.composer_ui.widgets;
        widgets.mcp_auth.insert(key.clone(), state);
        widgets.mcp_auth_at.insert(key.clone(), std::time::Instant::now());
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(MCP_AUTH_TIMEOUT).await;
            let _ = weak.update(cx, |app, cx| {
                let widgets = &mut app.composer_ui.widgets;
                if !widgets.mcp_auth_at.get(&key).is_some_and(|at| at.elapsed() >= MCP_AUTH_TIMEOUT) {
                    return;
                }
                widgets.mcp_auth_at.remove(&key);
                let error = tr("No answer from the server. Try again.").to_string();
                let next = match widgets.mcp_auth.get(&key) {
                    Some(AuthState::Checking { url, manual }) => {
                        AuthState::Ready { url: url.clone(), manual: *manual, error: Some(error) }
                    }
                    Some(AuthState::Opening) => AuthState::Error(error),
                    _ => return,
                };
                widgets.mcp_auth.insert(key, next);
                cx.notify();
            });
        })
        .detach();
    }

    // Coming back to the app checks claude.ai sign-ins, as the web client does on focus.
    pub(super) fn check_mcp_sign_ins(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.composer_ui.widgets.mcp_auth.iter()
            .filter(|(_, auth)| matches!(auth, AuthState::Ready { manual: true, .. }))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.check_mcp_sign_in(key, cx);
        }
    }

    fn check_mcp_sign_in(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        let state = match self.composer_ui.widgets.mcp_auth.get(&key) {
            Some(AuthState::Ready { url, manual, .. }) => AuthState::Checking { url: url.clone(), manual: *manual },
            _ => return,
        };
        if self.request(ClientMessage::McpReconnect { session_id, server: key.clone() }) {
            self.start_mcp_wait(key, state, cx);
            cx.notify();
        }
    }

    fn apply_composer_mcp(&mut self, keep_default: bool, cx: &mut Context<Self>) {
        let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) else {
            return;
        };
        let widgets = &mut self.composer_ui.widgets;
        let mut keys = Vec::new();
        let mut servers = BTreeMap::new();
        for row in &widgets.mcp {
            let on = widgets.staged.get(&row.key).copied().unwrap_or(row.on);
            if row.group == McpGroup::Pack {
                if on {
                    keys.push(row.key.clone());
                }
            } else if row.group != McpGroup::Builtin && row.locked != Some(true) {
                servers.insert(row.key.clone(), on);
            }
        }
        if self.request(ClientMessage::SetMcp {
            session_id,
            keys,
            servers: Some(servers),
            keep_default: Some(keep_default),
        }) {
            let widgets = &mut self.composer_ui.widgets;
            widgets.mcp_applying = std::mem::take(&mut widgets.staged);
            widgets.mcp_applied = false;
        }
        cx.notify();
    }

    pub(super) fn render_composer_mcp(&self, query: &str, window: &Window, cx: &Context<Self>) -> AnyElement {
        let widgets = &self.composer_ui.widgets;
        let p = self.palette;
        let scroll = widgets.mcp_scroll.clone();
        let query = query.trim().to_lowercase();
        let disabled = widgets.mcp_phase.is_some() || !widgets.mcp_applying.is_empty() || !self.can_write();
        let list = div()
            .id("composer-mcp-rows")
            .max_h(px(380.).min(window.viewport_size().height * 0.5))
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col();
        let mut count = 0_usize;
        let mut groups = [Vec::new(), Vec::new()];
        for row in &widgets.mcp {
            let source = mcp_source(&row.group);
            if row.group == McpGroup::Builtin
                || !row.key.to_lowercase().contains(&query)
                    && !source.to_lowercase().contains(&query)
            {
                continue;
            }
            count += 1;
            let name = row.key.strip_prefix("claude.ai ").unwrap_or(&row.key);
            let name = name
                .strip_prefix("plugin:")
                .map_or_else(|| name.to_owned(), |name| name.replace(':', " · "));
            let checked = widgets.staged.get(&row.key).or_else(|| widgets.mcp_applying.get(&row.key))
                .copied().unwrap_or(row.on);
            let staged = checked != row.on;
            let flash = widgets.mcp_flash.get(&row.key).filter(|(_, at)| at.elapsed() < MCP_FLASH).map(|(word, _)| *word);
            let off_in_cli = matches!(row.state, Some(McpRowState::Case2(McpRowStateCase2::Disabled)));
            let state = if staged || row.pending.is_some() {
                tr("Pending").into()
            } else if let Some(word) = flash {
                if word == "Applied" { tr("Applied").into() } else { tr("Signed in").into() }
            } else {
                match &row.state {
                    Some(McpRowState::Case1(McpRowStateCase1::Connected)) => row
                        .tools
                        .map_or_else(|| tr("Connected").into(), |n| trf("{n} tools", &[("n", &format_args!("{n:.0}"))])),
                    Some(McpRowState::Case2(McpRowStateCase2::Disabled)) => tr("Off in /mcp").into(),
                    Some(McpRowState::Case1(McpRowStateCase1::Failed)) => tr("Failed").into(),
                    Some(McpRowState::Case1(McpRowStateCase1::NeedsAuth)) => tr("Needs sign-in").into(),
                    Some(McpRowState::Case1(McpRowStateCase1::Pending)) => tr("Connecting").into(),
                    _ if checked => tr("Not loaded").into(),
                    _ => tr("Off").into(),
                }
            };
            let key = row.key.clone();
            let original = row.on;
            let active = if widgets.mcp_live {
                row.active.unwrap_or(row.pending.is_none() && matches!(
                    row.state, Some(McpRowState::Case1(McpRowStateCase1::Connected))
                ))
            } else {
                row.on
            };
            let editable = !(disabled || row.locked == Some(true));
            let needs_auth = matches!(
                row.state,
                Some(McpRowState::Case1(McpRowStateCase1::NeedsAuth))
            );
            let (note, auth) = (needs_auth && checked && original && row.pending.is_none())
                .then(|| self.render_mcp_auth(&key, disabled, cx))
                .map_or((None, None), |(note, actions)| (note, Some(actions)));
            let busy = matches!(widgets.mcp_auth.get(&row.key), Some(AuthState::Opening | AuthState::Checking { .. }))
                && note.is_some();
            let shown = flash.is_some() && !staged && row.pending.is_none();
            // The sign-in line sits under the name, so its actions never squeeze the name.
            let status_line = div().id(("mcp-status-line", count)).flex().flex_wrap().items_center().gap_x(px(6.)).min_w_0()
                .text_size(px(12.))
                .children(busy.then(|| crate::dock::led::Led::new(
                    format!("mcp-auth-led-{}", row.key), crate::dock::led::LedPattern::Calm,
                    p.accent, p.line, !self.lite_mode() && self.window_visible,
                ).in_slot(8.)))
                .child(match note {
                    Some((text, true)) => div().text_color(p.red).child(text),
                    Some((text, false)) => div().min_w_0().truncate().text_color(p.muted).child(text),
                    None => div().min_w_0().truncate()
                        .text_color(if shown { p.appearance.color("--green").unwrap_or(p.muted) } else { p.muted })
                        .child(state),
                })
                .children(auth)
                .when(busy, |line| line.role(gpui::Role::Status));
            let off_note = off_in_cli.then(|| div().text_size(px(12.)).text_color(p.faint)
                .child(tr("Turned off in Claude Code for this folder")));
            let full_name = name.clone();
            let toggle = move |app: &mut Desktop, on: bool, cx: &mut Context<Desktop>| {
                let widgets = &mut app.composer_ui.widgets;
                let staged = &mut widgets.staged;
                widgets.mcp_applied = false;
                if on == original {
                    staged.remove(&key);
                } else {
                    staged.insert(key.clone(), on);
                }
                cx.notify();
            };
            let switch = toggle.clone();
            let element = div()
                    .id(("mcp-server", count))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pr(px(8.))
                    .rounded(px(8.))
                    .when(editable, |row| row.cursor_pointer().on_click(cx.listener(
                        move |app, _, _, cx| toggle(app, !checked, cx)
                    )))
                    .child(
                        div()
                            .id("mcp-name")
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .pl(px(10.)).py(px(6.))
                            .child(div().flex().items_center().gap(px(6.)).min_w_0()
                                .child(div().id(("mcp-name-text", count)).min_w_0().truncate().child(name.clone())
                                    .tooltip(move |window, cx| {
                                        crate::theme::Tip::new(full_name.clone()).build(window, cx)
                                    }))
                                .child(div().flex_none().rounded(px(4.)).px(px(5.)).bg(p.soft)
                                    .text_size(px(11.)).text_color(p.muted).child(source.to_owned())))
                            .child(status_line)
                            .children(off_note)
                            .children(row.error.as_ref().map(|err| {
                                div()
                                    .text_size(px(12.))
                                    .text_color(self.palette.red)
                                    .child(err.clone())
                            })),
                    )
                    .child(
                        Switch::new(("mcp-toggle", count))
                            .color(self.palette.accent)
                            .accessibility_label(trf("Enable {name}", &[("name", &name)]))
                            .checked(checked)
                            .disabled(!editable)
                            .when(editable, |el| el.cursor_pointer())
                            .small()
                            .on_change(cx.listener(move |app, on: &bool, _, cx| {
                                switch(app, *on, cx);
                            })),
                    );
            groups[usize::from(!active)].push(if editable {
                McpHoverRow { row: element, index: count, fill: p.soft, lite: self.lite_mode() }.into_any_element()
            } else {
                element.into_any_element()
            });
        }
        let list = list.children(groups.into_iter().enumerate().filter(|(_, rows)| !rows.is_empty())
            .flat_map(|(index, rows)| {
                let label = match (index == 0, widgets.mcp_live) {
                    (true, true) => "Active in this session",
                    (true, false) => "Selected for this session",
                    (false, true) => "Not active",
                    (false, false) => "Available",
                };
                std::iter::once(div().px(px(10.)).pt(px(if index == 0 { 4. } else { 9. })).pb(px(3.))
                    .text_color(p.faint).text_size(px(11.)).child(tr(label)).into_any_element())
                    .chain(rows)
            }));
        let status = if widgets.mcp_loading {
            Some(tr("Loading MCP servers…"))
        } else {
            match widgets.mcp_phase {
                Some(McpPhase::Waiting) => {
                    Some(tr("Waiting for this reply to end"))
                }
                Some(McpPhase::Restarting) => Some(tr("Restarting Claude Code…")),
                Some(McpPhase::Starting) => Some(tr("Starting Claude Code…")),
                _ if !widgets.mcp_applying.is_empty() => Some(tr("Applying…")),
                _ if count == 0 && query.is_empty() => Some(tr("No servers")),
                _ if count == 0 => Some(tr("No server matches")),
                _ if widgets.mcp_applied => Some(tr("Applied")),
                _ if !widgets.mcp_live => Some(tr("Claude Code isn’t running here yet.")),
                _ => None,
            }
        };
        let pending = widgets.staged.len();
        div()
            .flex()
            .flex_col()
            .child(div().relative().child(list)
                .child(crate::dock::menu_bottom_fade(scroll.clone(), p.surface, 22.))
                .child(gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                    let opacity = (-f32::from(scroll.offset().y) / 22.).clamp(0., 1.);
                    if opacity > 0. {
                        window.paint_quad(gpui::fill(bounds, gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(p.surface.opacity(opacity), 0.),
                            gpui::linear_color_stop(p.surface.opacity(0.), 1.),
                        )));
                    }
                }).absolute().top_0().left_0().right_0().h(px(22.))))
            .child(div().mx(px(4.)).mt(px(6.)).pt(px(10.)).px(px(6.))
                .border_t_1().border_color(p.line2).flex().flex_col().gap(px(8.))
                .child(div()
                    .id("mcp-pending")
                    .role(gpui::Role::Status)
                    .text_size(px(12.))
                    .text_color(p.muted)
                    // Empty with nothing staged, so it never reads as the status of a sign-in above it.
                    .children((pending > 0).then(|| {
                        let noun = if pending == 1 { "change" } else { "changes" };
                        trf("{pending} {noun} ready to apply", &[("pending", &pending), ("noun", &tr(noun))])
                    })))
                .child(
                div().flex().flex_wrap().gap(px(4.)).children(
                    [
                        (false, tr("Apply to this session")),
                        (true, tr("Apply and keep as default")),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (keep, label))| {
                        Button::new(("mcp-apply", index)).cursor_pointer()
                            .small()
                            .ghost()
                            .rounded(px(8.))
                            .bg(if keep { p.soft } else { p.appearance.color("--coral-wash").unwrap_or(p.accent.opacity(0.12)) })
                            .text_color(if keep { p.ink } else { p.accent_text })
                            .label(label)
                            .disabled(disabled || pending == 0)
                            .on_click(
                                cx.listener(move |app, _, _, cx| app.apply_composer_mcp(keep, cx)),
                            )
                    }),
                )))
            .children(widgets.mcp_error.as_deref().or(status).map(|message| {
                // Same actions as the web footer: boot Claude Code to see live states, or retry after a failure.
                let idle = !widgets.mcp_loading && widgets.mcp_phase.is_none() && widgets.mcp_applying.is_empty();
                let start = if widgets.mcp_error.is_some() {
                    Some(tr("Check connection"))
                } else if idle && !widgets.mcp_live && !widgets.mcp_applied && self.can_write() {
                    Some(tr("Check now"))
                } else {
                    None
                };
                div().id("mcp-status").role(gpui::Role::Status)
                    .mx(px(4.)).mt(px(4.)).pt(px(8.)).px(px(6.))
                    .border_t_1().border_color(p.soft).text_size(px(12.))
                    .flex().items_center().gap(px(8.))
                    .text_color(if widgets.mcp_error.is_some() { p.red } else if widgets.mcp_applied {
                        p.appearance.color("--green").unwrap_or(p.muted)
                    } else { p.muted })
                    .child(div().flex_1().min_w_0().child(message.to_owned()))
                    .children(start.map(|label| {
                        Button::new("mcp-start").cursor_pointer().small().ghost().flex_none()
                            .label(label)
                            .on_click(cx.listener(|app, _, _, cx| app.start_composer_mcp(cx)))
                    }))
            }))
            .into_any_element()
    }

    // The note that replaces the row's status line (true: an error) and the actions beside it.
    fn render_mcp_auth(&self, server: &str, disabled: bool, cx: &Context<Self>) -> (Option<(String, bool)>, AnyElement) {
        let key = server.to_owned();
        let sign_in = |label: &str| {
            Button::new(ElementId::Name(format!("mcp-auth-{key}").into())).cursor_pointer()
                .small()
                .ghost()
                .label(label.to_owned())
                .accessibility_label(trf("{label} to {server}", &[("label", &label), ("server", &key)]))
                .disabled(disabled)
                .on_click(cx.listener({
                    let key = key.clone();
                    move |app, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(session_id) = app.store.current.clone()
                            && app.can_write()
                            && app.request(ClientMessage::McpAuth {
                                session_id,
                                server: key.clone(),
                            })
                        {
                            app.start_mcp_wait(key.clone(), AuthState::Opening, cx);
                            cx.notify();
                        }
                    }
                }))
        };
        let check = |key: String| {
            Button::new(ElementId::Name(format!("mcp-check-{key}").into())).cursor_pointer()
                .small()
                .ghost()
                .label(tr("Check"))
                .accessibility_label(trf("Check sign-in for {key}", &[("key", &key)]))
                .disabled(disabled)
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.check_mcp_sign_in(key.clone(), cx);
                }))
        };
        let reopen = |url: String| {
            Button::new(ElementId::Name(format!("mcp-open-{key}").into())).cursor_pointer()
                .small()
                .ghost()
                .label(tr("Reopen"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&url);
                })
        };
        match self.composer_ui.widgets.mcp_auth.get(server) {
            Some(AuthState::Opening) => (Some((tr("Opening…").to_string(), false)), div().into_any_element()),
            Some(AuthState::Checking { .. }) => (Some((tr("Checking…").to_string(), false)), div().into_any_element()),
            Some(AuthState::Error(error)) => (Some((error.clone(), true)), sign_in(tr("Try again")).into_any_element()),
            Some(AuthState::Ready { url, manual, error }) => {
                let note = error.clone().map(|error| (error, true)).unwrap_or_else(|| {
                    let hint = if *manual { "Finish in the new tab, then come back" } else { "Finish in the new tab; this updates itself" };
                    (tr(hint).to_string(), false)
                });
                let actions = div().flex().items_center().gap(px(2.))
                    .children(manual.then(|| check(key.clone())))
                    .child(reopen(url.clone()));
                (Some(note), actions.into_any_element())
            }
            None => (None, sign_in(tr("Sign in")).into_any_element()),
        }
    }

    pub(super) fn composer_active_skills(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let skills = &self.composer_ui.active_skills;
        let skill = skills
            .iter()
            .rev()
            .find(|s| s.lost.is_none())
            .or_else(|| skills.last())?;
        let tooltip = skill
            .desc
            .as_ref()
            .or(skill.path.as_ref())
            .cloned()
            .unwrap_or_else(|| tr("No description").into());
        let tooltip = if skill.lost.is_some() {
            format!("{tooltip}\n{}", tr("Dropped by the last compaction."))
        } else {
            tooltip
        };
        let to_attach = skill
            .lost
            .and_then(|_| skill.path.as_ref())
            .map(|path| SkillRef {
                name: skill.name.clone(),
                path: path.clone(),
            });
        let p = self.palette;
        Some(div().flex().items_center().gap(px(4.)).min_w_0().child(
            Button::new("composer-active-skill").cursor_pointer()
                .track_focus(&self.composer_triggers.skills)
                .small()
                .ghost()
                .max_w(px(130.))
                .child(div().min_w_0().truncate()
                    .text_size(self.text_scale.reading_size(TypeRole::Caption))
                    .when(skill.lost.is_some(), |name| name.text_color(p.faint).line_through())
                    .child(skill.name.clone()))
                .accessibility_label(trf("Active skills, {name}", &[("name", &skill.name)]))
                .tooltip(tooltip)
                .on_click(cx.listener(move |app, _, window, cx| {
                    if let Some(skill) = to_attach.clone() {
                        app.add_composer_skill(skill.name, skill.path, window, cx);
                    } else {
                        app.toggle_composer_trigger(Picker::Skills, window, cx);
                    }
                }))
            ).children((skills.len() > 1).then(|| SkillOverflow {
                rows: skills.iter().rev().filter(|other| !std::ptr::eq(*other, skill)).map(|other| {
                    (other.name.clone(), other.desc.clone(), other.lost.is_some())
                }).collect(),
                p,
                lite: self.lite_mode(),
            })).into_any_element())
    }

    pub(super) fn composer_usage_label(&self) -> String {
        let ctx = self
            .panel_ui
            .usage
            .as_ref()
            .filter(|(id, _)| self.is_selected(id))
            .and_then(|(_, usage)| usage.ctx.as_ref())
            .map(|ctx| ctx.pct);
        let limits = self.current_limits().map(|limits| &limits.windows);
        let rate = limits.and_then(|windows| {
            windows
                .get(&LimitKey::FiveHour)
                .and_then(|w| w.pct)
                .map(|pct| ("5-hour", pct))
                .or_else(|| {
                    windows
                        .get(&LimitKey::SevenDay)
                        .and_then(|w| w.pct)
                        .map(|pct| ("week", pct))
                })
        });
        let context = ctx.map_or_else(
            || tr("context unknown").to_owned(),
            |pct| trf("context {pct}%", &[("pct", &format_args!("{pct:.0}"))]),
        );
        rate.map_or_else(
            || context.clone(),
            |(name, pct)| format!("{context}, {} {pct:.0}%", tr(name)),
        )
    }

    pub(super) fn composer_usage_button(&self, cx: &Context<Self>) -> Button {
        let ctx = self
            .panel_ui
            .usage
            .as_ref()
            .filter(|(id, _)| self.is_selected(id))
            .and_then(|(_, usage)| usage.ctx.as_ref())
            .map_or(0., |ctx| ctx.pct);
        let lit = ((ctx * 9. / 100.).round() as usize).clamp(usize::from(ctx > 0.), 9);
        let dots = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .children((0..3).map(|row| {
                div().flex().gap(px(2.)).children((0..3).map(|col| {
                    let color = if row * 3 + col < lit {
                        self.palette.accent
                    } else {
                        self.palette.ink.opacity(0.15)
                    };
                    div().size(px(2.)).rounded_full().bg(color)
                }))
            }));
        Button::new("composer-usage").cursor_pointer()
            .track_focus(&self.composer_triggers.usage)
            .small()
            .ghost()
            .compact()
            .w(px(29.))
            .accessibility_label(trf("Usage: {summary}", &[("summary", &self.composer_usage_label())]))
            .child(dots)
            .on_hover(cx.listener(|app, inside, window, cx| {
                app.hover_composer_usage(*inside, window, cx);
            }))
            .on_click(cx.listener(|app, _, window, cx| {
                app.click_composer_usage(window, cx);
            }))
    }

    pub(super) fn click_composer_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let widgets = &mut self.composer_ui.widgets;
        widgets.usage_hover = None;
        if self.composer_ui.picker.usage_is_open() && widgets.usage_peek {
            widgets.usage_peek = false;
            self.composer_triggers.usage.focus(window, cx);
            self.composer_ui.restore_trigger = Some(self.composer_triggers.usage.clone());
            cx.notify();
        } else {
            self.toggle_composer_trigger(Picker::Usage, window, cx);
        }
    }

    pub(super) fn clear_usage_expansions(&mut self) {
        let widgets = &mut self.composer_ui.widgets;
        widgets.usage_open.clear();
        widgets.usage_nested.clear();
        widgets.usage_peek = false;
        widgets.usage_hover = None;
    }

    pub(crate) fn dismiss_usage_on_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.composer_ui.picker.usage_is_open() {
            return false;
        }
        if self.composer_ui.widgets.usage_peek {
            self.close_composer_picker(cx);
        } else {
            self.dismiss_composer_menu(window, cx);
        }
        true
    }

    pub(super) fn hover_composer_usage(
        &mut self,
        inside: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.composer_ui.widgets.usage_hover = None;
        let picker = &self.composer_ui.picker;
        if inside && (!picker.is_closed() || self.dock_motion.has_open_menu())
            || !inside && (!picker.usage_is_open() || !self.composer_ui.widgets.usage_peek)
        {
            return;
        }
        let delay = Duration::from_millis(if inside { 250 } else { 120 });
        self.composer_ui.widgets.usage_hover = Some(cx.spawn_in(window, async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |app, cx| {
                if inside && app.composer_ui.picker.is_closed() && !app.dock_motion.has_open_menu()
                {
                    app.clear_usage_expansions();
                    app.composer_ui.widgets.usage_peek = true;
                    app.composer_ui.picker.peek_usage();
                    cx.notify();
                } else if !inside
                    && app.composer_ui.widgets.usage_peek
                    && app.composer_ui.picker.usage_is_open()
                {
                    app.close_composer_picker(cx);
                }
            });
        }));
    }

    pub(super) fn render_composer_usage(&self, cx: &Context<Self>) -> AnyElement {
        let usage = self
            .panel_ui
            .usage
            .as_ref()
            .filter(|(id, _)| self.is_selected(id))
            .map(|(_, usage)| usage);
        let context = usage.and_then(|usage| usage.ctx.as_ref());
        let mut card = div()
            .flex()
            .flex_col()
            .child(self.usage_context(context, cx));
        let windows = self.current_limits().map(|limits| &limits.windows);
        for (key, label) in [
            (LimitKey::FiveHour, tr("5-hour session")),
            (LimitKey::SevenDay, tr("Week")),
            (LimitKey::SevenDayOpus, tr("Week · Opus")),
            (LimitKey::SevenDaySonnet, tr("Week · Sonnet")),
            (LimitKey::SevenDayOverageIncluded, tr("Week · Fable")),
        ] {
            let limit = windows.and_then(|windows| windows.get(&key));
            let visible = match key {
                LimitKey::FiveHour => {
                    limit.is_some() || windows.is_none_or(|windows| windows.is_empty())
                }
                LimitKey::SevenDay => true,
                _ => limit.is_some(),
            };
            if visible {
                let pct = limit.and_then(|window| window.pct);
                card = card.child(
                    self.usage_section(label, usage_percent(pct), self.usage_level(pct), true)
                        .child(self.usage_meter(pct, None, []))
                        .child(
                            self.usage_note(label, reset_note(limit.and_then(|window| window.resets_at))),
                        ),
                );
            }
        }
        let estimate = tr("An estimate for this session; not billed on your subscription");
        let note = usage
            .and_then(|usage| usage.tokens)
            .filter(|&tokens| tokens > 0.)
            .map_or_else(
                || estimate.to_owned(),
                |tokens| trf("{n} tokens · {estimate}", &[("n", &token_count(tokens)), ("estimate", &estimate)]),
            );
        card = card.child(
            self.usage_section(
                tr("API-equivalent cost"),
                cost(usage.and_then(|u| u.cost)),
                self.palette.ink,
                true,
            )
            .child(self.usage_note("usage-cost-caption", note)),
        );
        if let Some(advisor) = usage.and_then(|u| u.advisor.as_ref()) {
            let reviews = if advisor.calls == 1. {
                "{n} review · {tokens} tokens · included in the cost above"
            } else {
                "{n} reviews · {tokens} tokens · included in the cost above"
            };
            card = card.child(
                self.usage_section(
                    tr("Fable advisor"),
                    cost(Some(advisor.cost)),
                    self.palette.ink,
                    true,
                )
                .child(self.usage_note("usage-advisor-caption", trf(reviews, &[
                    ("n", &format_args!("{:.0}", advisor.calls)),
                    ("tokens", &token_count(advisor.tokens)),
                ]))),
            );
        }
        card.into_any_element()
    }

    fn usage_context(
        &self,
        context: Option<&crate::protocol::ContextUsage>,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let pct = context.map(|context| context.pct);
        let empty =
            || self.usage_section(tr("Context"), usage_percent(pct), self.usage_level(pct), false);
        let Some(context) = context else {
            return empty()
                .child(self.usage_meter(None, None, []))
                .child(self.usage_note("usage-context-note", tr("Shows after the first reply").into()));
        };
        let note = trf(
            "{used} of {max} tokens",
            &[("used", &token_count(context.used)),
              ("max", &token_count(context.max))],
        );
        let note = context.handoff_at.filter(|&at| at > 0.).map_or_else(
            || note.clone(),
            |at| {
                trf(
                    "{note} · handoff at {at}, {remaining} to go",
                    &[("note", &note), ("at", &token_count(at)),
                      ("remaining", &token_count((at - context.used).max(0.)))],
                )
            },
        );
        let handoff = context.handoff_at.filter(|&at| at > 0.).map(|at| {
            (
                at / context.max * 100.,
                usage_color(self.palette, "--coral-deep", 0x94590c),
            )
        });
        let compact = context
            .compact_at
            .filter(|&at| at > 0.)
            .map(|at| (at, usage_color(self.palette, "--decor", 0xa9a59a)));
        let marks = [handoff, compact].into_iter().flatten();
        let categories;
        let (rows, revision, caption) = match &context.breakdown {
            Some(ContextBreakdown::Case1 { categories, at, .. }) if !categories.is_empty() => (
                categories.as_slice(),
                *at,
                tr("Estimated usage by category").to_owned(),
            ),
            Some(ContextBreakdown::Case2 {
                input,
                cached_input,
                output,
                reasoning,
                cache_write_input,
                ..
            }) => {
                categories = [
                    ("input", tr("Input (uncached)"), input - cached_input),
                    ("cached_input", tr("Cached input"), *cached_input),
                    ("output", tr("Output (non-reasoning)"), output - reasoning),
                    ("reasoning", tr("Reasoning"), *reasoning),
                ]
                .map(|(id, name, tokens)| ContextCategory {
                    id: Some(id.into()),
                    name: name.into(),
                    tokens,
                    kind: ContextCategoryKind::Used,
                    more: None,
                });
                let mut caption = tr("By token type, from the latest response").to_owned();
                if let Some(count) = cache_write_input.filter(|&count| count > 0.) {
                    caption.push_str(&trf(" · {n} cache writes", &[("n", &token_count(count))]));
                }
                (&categories[..], 0., caption)
            }
            _ => {
                return empty()
                    .child(self.usage_meter(pct, None, marks))
                    .child(self.usage_note("usage-context-note", note));
            }
        };
        empty()
            .child(self.usage_meter(pct, Some((rows, context.max)), marks))
            .child(self.usage_note("usage-context-note", note))
            .child(
                div().my(px(7.)).children(
                    rows.iter()
                        .filter(|category| category.tokens > 0.)
                        .map(|category| self.usage_category(category, revision, cx)),
                ),
            )
            .child(self.usage_note("usage-context-caption", caption))
    }

    fn usage_section(&self, name: &str, value: String, color: Hsla, separator: bool) -> gpui::Div {
        let font = self.text_scale.reading_size(TypeRole::Ui);
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(8.))
            .when(separator, |row| {
                row.border_t_1().border_color(self.palette.soft)
            })
            .child(
                div()
                    .id(ElementId::Name(format!("usage-heading-{name}").into()))
                    .role(gpui::Role::Label)
                    .aria_value(format!("{name} {value}"))
                    .flex()
                    .justify_between()
                    .gap(px(12.))
                    .text_size(font)
                    .line_height(font * 1.5)
                    .child(name.to_owned())
                    .child(div().flex_none().text_color(color).child(value)),
            )
    }

    fn usage_note(&self, id: impl Into<ElementId>, note: String) -> gpui::Stateful<gpui::Div> {
        let font = self.text_scale.reading_size(TypeRole::Meta);
        div()
            .id(id)
            .role(gpui::Role::Label)
            .aria_value(note.clone())
            .text_color(self.palette.muted)
            .text_size(font)
            .line_height(font * 1.5)
            .child(note)
    }

    fn usage_level(&self, pct: Option<f64>) -> Hsla {
        match pct.unwrap_or_default() {
            n if n >= 95. => self.palette.red,
            n if n >= 80. => self.palette.accent_text,
            _ => self.palette.ink,
        }
    }

    fn usage_meter(
        &self,
        pct: Option<f64>,
        breakdown: Option<(&[ContextCategory], f64)>,
        marks: impl IntoIterator<Item = (f64, Hsla)>,
    ) -> gpui::Div {
        let p = self.palette;
        let gold = usage_color(p, "--coral", 0xb7841f);
        let fill = match pct.unwrap_or_default() {
            n if n >= 95. => p.red,
            n if n >= 80. => usage_color(p, "--coral-deep", 0x94590c),
            _ => gold,
        };
        let track = div()
            .flex()
            .w_full()
            .h_full()
            .rounded_full()
            .bg(usage_color(p, "--coral-wash", 0xf4ecda))
            .overflow_hidden();
        let track = if let Some((categories, max)) = breakdown {
            track.children(
                categories
                    .iter()
                    .filter(|category| {
                        category.tokens > 0. && category.kind != ContextCategoryKind::Deferred
                    })
                    .map(|category| {
                        usage_swatch(category, p)
                            .rounded_none()
                            .w(relative((category.tokens / max).clamp(0., 1.) as f32))
                            .h_full()
                    }),
            )
        } else {
            track.child(div().h_full().rounded_full().bg(fill).w(relative(
                (pct.unwrap_or_default() / 100.).clamp(0., 1.) as f32,
            )))
        };
        div()
            .relative()
            .h(px(5.))
            .mt(px(4.))
            .mb(px(2.))
            .child(track)
            .children(marks.into_iter().map(|(at, color)| {
                div()
                    .absolute()
                    .top(px(-3.))
                    .h(px(11.))
                    .left(relative((at / 100.).clamp(0., 1.) as f32))
                    .ml(px(-1.))
                    .w(px(2.))
                    .rounded(px(1.))
                    .bg(color)
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(0.), p.surface).spread_radius(px(1.5)),
                    ])
            }))
    }

    fn usage_category(
        &self,
        category: &ContextCategory,
        revision: f64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let font = self.text_scale.reading_size(TypeRole::Meta);
        let tokens = token_count(category.tokens);
        let expandable = category.id.as_ref().filter(|_| category.more.is_some());
        let open = expandable.is_some_and(|id| self.composer_ui.widgets.usage_open.contains(id));
        let row = div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(7.))
            .py(px(4.))
            .text_size(font)
            .line_height(font * 1.5)
            .when(category.kind == ContextCategoryKind::Deferred, |row| {
                row.text_color(p.muted)
            })
            .child(usage_swatch(category, p).size(px(7.)))
            .child(div().flex_1().min_w_0().child(category.name.clone()).when(
                expandable.is_some(),
                |label| {
                    label
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(usage_chevron(open, p))
                },
            ))
            .child(div().flex_none().child(tokens.clone()));
        let Some(id) = expandable else {
            return row
                .id(ElementId::Name(format!("context-label-{}", category.name).into()))
                .role(gpui::Role::Label)
                .aria_value(category.name.clone())
                .aria_description(trf("{n} tokens", &[("n", &tokens)]))
                .into_any_element();
        };
        let detail = self
            .composer_ui
            .widgets
            .usage_details
            .iter()
            .find(|(key, _, _)| key == id);
        let category_id = id.clone();
        div()
            .child(
                row.id(ElementId::Name(format!("context-{id}").into()))
                    .role(gpui::Role::Button)
                    .aria_label(category.name.clone())
                    .aria_description(trf("{n} tokens", &[("n", &tokens)]))
                    .aria_expanded(open)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(|row| row.text_color(p.accent_text))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !app.composer_ui.widgets.usage_open.remove(&category_id) {
                            app.composer_ui
                                .widgets
                                .usage_open
                                .insert(category_id.clone());
                            app.load_usage_detail(&category_id, revision);
                        }
                        app.composer_ui
                            .widgets
                            .usage_nested
                            .retain(|key| !key.starts_with(&format!("{category_id}/")));
                        cx.notify();
                    })),
            )
            .when(open, |wrap| {
                wrap.child(match detail {
                    Some((_, _, UsageDetail::Ready(Some(items)))) => {
                        self.render_context_items(items, id, cx).into_any_element()
                    }
                    Some((_, _, UsageDetail::Ready(None))) => self
                        .usage_note(ElementId::Name(format!("context-detail-{id}").into()), tr("No details available").into())
                        .ml(px(14.))
                        .mt(px(2.))
                        .mb(px(5.))
                        .into_any_element(),
                    _ => self
                        .usage_note(ElementId::Name(format!("context-detail-{id}").into()), tr("Loading…").into())
                        .ml(px(14.))
                        .mt(px(2.))
                        .mb(px(5.))
                        .into_any_element(),
                })
            })
            .into_any_element()
    }

    fn render_context_items(
        &self,
        items: &[ContextDetail],
        parent: &str,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let p = self.palette;
        let font = self.text_scale.reading_size(TypeRole::Meta);
        div()
            .ml(px(14.))
            .mt(px(2.))
            .mb(px(5.))
            .text_size(font)
            .line_height(font * 1.5)
            .text_color(p.muted)
            .children(items.iter().enumerate().map(|(index, item)| {
                let key = format!("{parent}/{index}");
                let tokens = token_count(item.tokens);
                let children = item
                    .children
                    .as_deref()
                    .filter(|children| !children.is_empty());
                let open = self.composer_ui.widgets.usage_nested.contains(&key);
                let row = div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(px(10.))
                    .py(px(3.))
                    .child(div().min_w_0().flex_1().child(item.name.clone()).when(
                        children.is_some(),
                        |label| {
                            label
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(usage_chevron(open, p))
                        },
                    ))
                    .child(div().flex_none().child(tokens.clone()));
                let Some(children) = children else {
                    return row
                        .id(ElementId::Name(format!("context-item-{key}").into()))
                        .role(gpui::Role::Label)
                        .aria_value(item.name.clone())
                        .aria_description(trf("{n} tokens", &[("n", &tokens)]))
                        .into_any_element();
                };
                let nested = open.then(|| self.render_context_items(children, &key, cx));
                div()
                    .child(
                        row.id(ElementId::Name(format!("context-item-{key}").into()))
                            .role(gpui::Role::Button)
                            .aria_label(item.name.clone())
                            .aria_description(trf("{n} tokens", &[("n", &tokens)]))
                            .aria_expanded(open)
                            .focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .hover(|row| row.text_color(p.accent_text))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let expanded = &mut app.composer_ui.widgets.usage_nested;
                                if !expanded.remove(&key) {
                                    expanded.insert(key.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .children(nested)
                    .into_any_element()
            }))
    }

    fn load_usage_detail(&mut self, id: &str, revision: f64) {
        if !self
            .composer_ui
            .widgets
            .usage_details
            .iter()
            .any(|(key, at, _)| key == id && *at == revision)
            && let Some(session_id) = self.store.current.clone()
            && self.request(ClientMessage::ContextLoad {
                session_id,
                category: id.to_owned(),
            })
        {
            self.composer_ui.widgets.cache_usage_detail(
                id.to_owned(),
                revision,
                UsageDetail::Loading,
            );
        }
    }
}

fn usage_percent(pct: Option<f64>) -> String {
    pct.map_or_else(|| "—".into(), |pct| format!("{:.0}%", pct.round()))
}

fn usage_chevron(open: bool, palette: Palette) -> gpui_component::Icon {
    crate::dock::path_icon(
        12,
        if open {
            "M3 4.5 6 7.5l3-3"
        } else {
            "M4.5 3 7.5 6l-3 3"
        },
    )
    .size(px(10.))
    .text_color(palette.faint)
}

fn usage_color(palette: Palette, token: &str, fallback: u32) -> Hsla {
    palette
        .appearance
        .color(token)
        .unwrap_or_else(|| rgb(fallback).into())
}

fn usage_swatch(category: &ContextCategory, palette: Palette) -> gpui::Div {
    let p = palette;
    let decor = usage_color(p, "--decor", 0xa9a59a);
    let track = usage_color(p, "--track", 0xe9e5da);
    let swatch = div().relative().flex_none().rounded(px(2.));
    let color = match category.kind {
        ContextCategoryKind::Deferred => return swatch.border_1().border_color(decor),
        ContextCategoryKind::Free => track,
        ContextCategoryKind::Buffer => {
            return swatch.bg(track).overflow_hidden().child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            let mut offset = -bounds.size.height;
                            let mut path = gpui::PathBuilder::stroke(px(1.5));
                            while offset < bounds.size.width {
                                let start = bounds.origin + point(offset, bounds.size.height);
                                path.move_to(start);
                                path.line_to(
                                    start + point(bounds.size.height, -bounds.size.height),
                                );
                                offset += px(3.5 * std::f32::consts::SQRT_2);
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, decor);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        _ => match category.id.as_deref() {
            Some("system_prompt") => p.muted,
            Some("system_tools") => decor,
            Some("mcp_tools" | "input") => usage_color(p, "--c1", 0x2f74c0),
            Some("mcp_instructions") => p
                .surface
                .blend(usage_color(p, "--c1", 0x2f74c0).opacity(0.6)),
            Some("custom_agents" | "reasoning") => usage_color(p, "--c3", 0xb0469a),
            Some("memory_files") => usage_color(p, "--c2", 0xd4693f),
            Some("skills" | "cached_input") => usage_color(p, "--c4", 0x1f9a6c),
            Some("messages" | "output") => usage_color(p, "--coral", 0xb7841f),
            _ => usage_color(p, "--dot", 0xcfcabd),
        },
    };
    swatch.bg(color)
}

impl Widgets {
    fn cache_usage_detail(&mut self, id: String, at: f64, detail: UsageDetail) {
        self.usage_details.retain(|(key, _, _)| key != &id);
        self.usage_details.push_front((id, at, detail));
        self.usage_details.truncate(24);
    }
}
