// Run metrics pane (web: MetricsPane.tsx): per-turn timeline, incidents filed as issues, weekly p50/p95.
use crate::i18n::{tr, trf};
use crate::protocol::{
    ClientMessage, ClientMessageMetricsClearScope as ClearScope, ClientMessageMetricsDismissScope as DismissScope, Incident,
    IncidentDryRun, IncidentKind, MetricRow, ServerMessage, ToolCategory, ToolOutcome, TurnSpan, TurnTimeline,
};
use crate::shell::Desktop;
use crate::theme::dialog as kit;
use gpui::{
    AnyElement, AppContext as _, ClipboardItem, Hsla, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, relative, rgb,
};
use gpui_component::{WindowExt as _, input::TextareaState};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum View {
    #[default]
    Timeline,
    Incidents,
    Weeks,
}

pub(crate) struct Compare {
    weeks: Vec<String>,
    rows: Vec<MetricRow>,
    since: Option<f64>,
    total: f64,
    min_n: f64,
}

// One issue being filed at a time; dry_run is what a CW_INCIDENT_DRY_RUN server would have filed.
pub(crate) struct Filing {
    id: String,
    req: String,
    url: Option<String>,
    error: Option<String>,
    dry_run: Option<IncidentDryRun>,
    done: bool,
}

#[derive(Default)]
pub(crate) struct MetricsState {
    turns: Option<(String, Vec<TurnTimeline>)>,
    incidents: Option<Vec<Incident>>,
    compare: Option<Compare>,
    filing: Option<Filing>,
    // Which history's Clear is armed for its second click.
    clear_armed: Option<View>,
    // The capture hook already acted.
    acted: bool,
    view: View,
    picked_turn: Option<String>,
    picked_incident: Option<String>,
    picked_row: Option<String>,
    filter: Option<IncidentKind>,
    subscribed: bool,
    // The session and connection the open view last loaded for.
    synced: Option<(Option<String>, u64)>,
}

impl MetricsState {
    pub(crate) fn observe(&mut self, message: &ServerMessage) {
        match message {
            ServerMessage::MetricsTurns { session_id, turns } => self.turns = Some((session_id.clone(), turns.clone())),
            ServerMessage::Incidents { items } => self.incidents = Some(items.clone()),
            ServerMessage::MetricsCompare { weeks, rows, since, total, min_n } => {
                self.compare = Some(Compare { weeks: weeks.clone(), rows: rows.clone(), since: *since, total: *total, min_n: *min_n });
            }
            ServerMessage::IncidentFiled { id, req, url, error, dry_run } => {
                if let Some(filing) = self.filing.as_mut().filter(|f| f.id == *id && f.req == *req) {
                    filing.done = true;
                    filing.url.clone_from(url);
                    filing.dry_run.clone_from(dry_run);
                    filing.error = (url.is_none() && dry_run.is_none())
                        .then(|| error.clone().unwrap_or_else(|| tr("Could not create the issue.").to_owned()));
                }
            }
            _ => {}
        }
    }

    // Capture views open a given view with its first row expanded, so a frame shows the detail too.
    pub(crate) fn show(&mut self, view: View) {
        self.view = view;
        self.picked_incident = self.incidents.as_ref().and_then(|items| items.iter().find(|i| i.kind == IncidentKind::Stuck)).map(|i| i.id.clone());
    }

    // The tab's count covers the last day only, so old incidents do not keep it lit.
    pub(crate) fn recent_incidents(&self) -> usize {
        let day_ago = crate::display_time::now() - 86_400_000.;
        self.incidents.as_ref().map_or(0, |items| items.iter().filter(|i| i.open || i.at > day_ago).count())
    }
}

// Timeline colors: the five kinds of work the owner asked about, the rest together, waiting for the user, and the model.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Browser,
    Build,
    Devserver,
    Capture,
    Agent,
    Other,
    User,
    Model,
}

const GROUPS: [Group; 7] = [Group::Browser, Group::Build, Group::Devserver, Group::Capture, Group::Agent, Group::Other, Group::User];

fn group_of(c: &ToolCategory) -> Group {
    match c {
        ToolCategory::Browser => Group::Browser,
        ToolCategory::Build => Group::Build,
        ToolCategory::Devserver => Group::Devserver,
        ToolCategory::Capture => Group::Capture,
        ToolCategory::Agent => Group::Agent,
        ToolCategory::User => Group::User,
        _ => Group::Other,
    }
}

fn group_name(g: Group) -> &'static str {
    tr(match g {
        Group::Browser => "Browser",
        Group::Build => "Builds",
        Group::Devserver => "Dev servers",
        Group::Capture => "Captures",
        Group::Agent => "Subagents",
        Group::Other => "Other tools",
        Group::User => "Waiting for you",
        Group::Model => "Model",
    })
}

fn category_name(c: &ToolCategory) -> &'static str {
    tr(match c {
        ToolCategory::Browser => "Browser",
        ToolCategory::Build => "Builds",
        ToolCategory::Devserver => "Dev servers",
        ToolCategory::Capture => "Captures",
        ToolCategory::Agent => "Subagents",
        ToolCategory::Shell => "Shell",
        ToolCategory::File => "Files",
        ToolCategory::Web => "Web",
        ToolCategory::Mcp => "MCP",
        ToolCategory::User => "Waiting for you",
        ToolCategory::Code => "Code programs",
        _ => "Other",
    })
}

// The web's validated categorical steps, light or dark by the surface.
fn color(g: Group, p: &crate::theme::Palette) -> Hsla {
    let dark = p.bg.l < 0.5;
    let hex = match (g, dark) {
        (Group::Browser, false) => 0x257de0,
        (Group::Browser, true) => 0x338ced,
        (Group::Build, false) => 0xf47230,
        (Group::Build, true) => 0xe76624,
        (Group::Devserver, false) => 0x00b894,
        (Group::Devserver, true) => 0x00a888,
        (Group::Capture, false) => 0xf2a600,
        (Group::Capture, true) => 0xd28e05,
        (Group::Agent, false) => 0xee7fac,
        (Group::Agent, true) => 0xe24d8b,
        (Group::Other, _) => return p.appearance.color("--decor").unwrap_or(p.muted),
        (Group::User, _) => return p.line2,
        (Group::Model, _) => return p.appearance.color("--track").unwrap_or(p.soft),
    };
    rgb(hex).into()
}

// One decimal in the interface language's notation (0,4 in pt-BR).
fn decimal(x: f64) -> String {
    let text = format!("{x:.1}");
    let text = text.strip_suffix(".0").unwrap_or(&text).to_owned();
    if crate::i18n::pt_br() { text.replace('.', ",") } else { text }
}

// 0,4 s, 48 s, 2 min 10 s, 23 min, 1 h 5 min (web: metrics/state.ts span).
fn span(ms: f64) -> String {
    if ms < 10_000. {
        return trf("{n} s", &[("n", &decimal(ms / 1000.))]);
    }
    let s = (ms / 1000.).round() as i64;
    if s < 60 {
        return trf("{n} s", &[("n", &s)]);
    }
    let m = s / 60;
    if m < 10 && s % 60 != 0 {
        return trf("{m} min {s} s", &[("m", &m), ("s", &(s % 60))]);
    }
    if m < 60 {
        return trf("{n} min", &[("n", &m)]);
    }
    trf("{h} h {m} min", &[("h", &(m / 60)), ("m", &(m % 60))])
}

fn clock(ms: f64) -> String {
    crate::conversation::local_time::clock(ms).unwrap_or_default()
}

fn outcome_name(o: &ToolOutcome) -> &'static str {
    tr(match o {
        ToolOutcome::Ok => "ok",
        ToolOutcome::Error => "error",
        ToolOutcome::Timeout => "timed out",
        _ => "interrupted",
    })
}

impl Desktop {
    pub(crate) fn metrics_sync(&mut self) {
        if self.panel != super::PanelId::Metrics || self.panel_ui.hidden || !self.store.connected() {
            return;
        }
        let key = (self.store.current.clone(), self.store.connection_generation);
        if self.panel_ui.metrics.synced.as_ref() != Some(&key) {
            self.load_metrics();
        }
        self.metrics_capture_act();
    }

    // Capture hook: TARCSWEB_GPUI_METRICS_ACT acts once through the buttons' own requests, so a frame shows the result.
    fn metrics_capture_act(&mut self) {
        let m = &self.panel_ui.metrics;
        let Ok(act) = std::env::var("TARCSWEB_GPUI_METRICS_ACT") else { return };
        let first = m.incidents.as_ref().and_then(|items| items.first()).map(|i| i.id.clone());
        let row = m.compare.as_ref().and_then(|c| c.rows.iter().find(|r| !r.key.starts_with("category:"))).map(|r| r.key.clone());
        let ready = match act.as_str() {
            "dismiss" | "clear" => first.is_some(),
            "dismiss-row" | "clear-weeks" => row.is_some(),
            "clear-turns" => m.turns.is_some(),
            _ => false,
        };
        if m.acted || !ready {
            return;
        }
        self.panel_ui.metrics.acted = true;
        let session_id = self.store.current.clone();
        let message = match act.as_str() {
            "dismiss" => ClientMessage::MetricsDismiss { scope: DismissScope::Incident, id: first.unwrap_or_default(), session_id: None, weeks: None },
            "clear" => ClientMessage::MetricsClear { scope: ClearScope::Incidents, session_id: None, weeks: None },
            "dismiss-row" => ClientMessage::MetricsDismiss { scope: DismissScope::Week, id: row.unwrap_or_default(), session_id: None, weeks: None },
            "clear-weeks" => ClientMessage::MetricsClear { scope: ClearScope::Weeks, session_id: None, weeks: None },
            _ => ClientMessage::MetricsClear { scope: ClearScope::Turns, session_id, weeks: None },
        };
        self.request(message);
    }

    fn confirm_incident_issue(&self, id: String, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        if self.panel_ui.metrics.filing.as_ref().is_some_and(|f| !f.done) {
            return;
        }
        let app = cx.weak_entity();
        let p = self.palette;
        let note = tr("Anything to add (optional)");
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(note).rows(3));
        let cancel = cx.focus_handle();
        let first = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                cancel.focus(window, cx);
            }
            let (app, id, input) = (app.clone(), id.clone(), input.clone());
            kit::compact_frame(dialog, 460., p, window, cx)
                .on_ok(|_, _, _| false)
                .child(kit::compact_body(tr("File issue"), None, p)
                    .child(kit::text_area(&input, note, false, p, window, cx))
                    .child(kit::actions()
                        .child(kit::secondary_button("mx-file-cancel", tr("Cancel"), p)
                            .track_focus(&cancel)
                            .on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(kit::primary_button("mx-file-confirm", tr("File issue"), p, cx)
                            .on_click(move |_, window, cx| {
                                let value = input.read(cx).value();
                                let mut units = 0;
                                let context: String = value.trim().chars().take_while(|c| {
                                    units += c.len_utf16();
                                    units <= 4000
                                }).collect();
                                let _ = app.update(cx, |app, cx| {
                                    let req = format!("{:x}", crate::display_time::now() as u64);
                                    let context = (!context.is_empty()).then_some(context);
                                    if app.request(ClientMessage::IncidentFile { id: id.clone(), req: req.clone(), context }) {
                                        app.panel_ui.metrics.filing = Some(Filing { id: id.clone(), req, url: None, error: None, dry_run: None, done: false });
                                        cx.notify();
                                    }
                                });
                                window.close_dialog(cx);
                            }))))
        });
    }

    // Asks for whatever the shown view needs; the incidents list stays live for the socket after the first load.
    pub(crate) fn load_metrics(&mut self) {
        let session = self.store.current.clone();
        let generation = self.store.connection_generation;
        // A new socket starts without the incidents subscription.
        if self.panel_ui.metrics.synced.as_ref().is_some_and(|(_, g)| *g != generation) {
            self.panel_ui.metrics.subscribed = false;
        }
        self.panel_ui.metrics.synced = Some((session.clone(), generation));
        if !self.panel_ui.metrics.subscribed && self.request(ClientMessage::IncidentsLoad) {
            self.panel_ui.metrics.subscribed = true;
        }
        match self.panel_ui.metrics.view {
            View::Timeline => {
                if let Some(session_id) = session {
                    self.request(ClientMessage::MetricsLoad { session_id });
                }
            }
            View::Weeks => {
                self.request(ClientMessage::MetricsCompareLoad { weeks: None });
            }
            View::Incidents => {}
        }
    }

    pub(super) fn render_metrics(&self, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = &self.panel_ui.metrics;
        let size = |role| self.text_scale.size(role);
        let meta = size(crate::theme::TypeRole::Meta);
        let ui = size(crate::theme::TypeRole::Ui);
        let recent = m.recent_incidents();
        let tab = |view: View, label: String| {
            let on = m.view == view;
            div().id(SharedString::from(format!("mx-tab-{label}"))).role(Role::Tab).aria_selected(on).aria_label(label.clone())
                .relative().h(px(40.)).px(px(8.)).flex().items_center().gap(px(6.)).cursor_pointer()
                .text_color(if on { p.ink } else { p.muted }).hover(|t| t.text_color(p.ink))
                .child(label)
                .when(view == View::Incidents && recent > 0, |t| t.child(div().text_size(meta).text_color(p.amber).child(recent.to_string())))
                .when(on, |t| t.child(div().absolute().bottom(px(-1.)).left(px(8.)).right(px(8.)).h(px(2.)).rounded(px(2.)).bg(p.ink)))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.panel_ui.metrics.view = view;
                    app.load_metrics();
                    cx.notify();
                }))
        };
        let refresh = div().id("mx-refresh").ml_auto().px(px(8.)).h(px(24.)).rounded(px(6.)).flex().items_center().cursor_pointer()
            .text_size(meta).text_color(p.muted).hover(|b| b.bg(p.soft).text_color(p.ink))
            .tooltip(|window, cx| crate::theme::Tip::new(tr("Refresh")).build(window, cx))
            .child(gpui_component::Icon::new(gpui_kit_assets::IconName::RefreshCw).size(px(13.)))
            .on_click(cx.listener(|app, _, _, cx| {
                app.load_metrics();
                cx.notify();
            }));
        let body = match m.view {
            View::Timeline => self.render_metrics_timeline(meta, ui, cx),
            View::Incidents => self.render_metrics_incidents(meta, ui, cx),
            View::Weeks => self.render_metrics_weeks(meta, ui, cx),
        };
        div().id("metrics-pane").role(Role::TabPanel).aria_label(tr("Metrics")).flex().flex_col().size_full().min_h_0().text_size(ui)
            .child(div().id("mx-tabs").role(Role::TabList).flex_none().flex().items_center().gap(px(2.)).h(px(40.)).px(px(8.)).border_b_1().border_color(p.line)
                .child(tab(View::Timeline, tr("Timeline").to_owned()))
                .child(tab(View::Incidents, tr("Incidents").to_owned()))
                .child(tab(View::Weeks, tr("Weeks").to_owned()))
                .child(refresh))
            .child(div().id("metrics-body").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).pt(px(10.)).pb(px(16.)).child(body))
            .into_any_element()
    }

    fn metrics_wait(&self, text: &str) -> AnyElement {
        div().py(px(10.)).px(px(4.)).text_color(self.palette.muted).child(text.to_owned()).into_any_element()
    }

    fn legend(&self, meta: gpui::Pixels) -> AnyElement {
        let p = self.palette;
        div().flex().flex_wrap().gap_x(px(10.)).gap_y(px(4.)).mb(px(10.)).text_size(meta).text_color(p.muted)
            .children(GROUPS.iter().copied().chain([Group::Model]).map(|g| div().flex().items_center().gap(px(5.))
                .child(div().size(px(9.)).rounded(px(2.)).bg(color(g, &p))).child(group_name(g))))
            .into_any_element()
    }

    fn render_metrics_timeline(&self, meta: gpui::Pixels, ui: gpui::Pixels, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = &self.panel_ui.metrics;
        let current = self.store.current.as_deref();
        let Some((_, turns)) = m.turns.as_ref().filter(|(s, _)| Some(s.as_str()) == current) else {
            return self.metrics_wait(tr("Loading…"));
        };
        if turns.is_empty() {
            return self.metrics_wait(tr("No tool calls in this session yet."));
        }
        let shown = m.picked_turn.clone().unwrap_or_else(|| turns[0].turn.clone());
        let now = crate::display_time::now();
        let session = current.unwrap_or_default().to_owned();
        div().flex().flex_col().gap(px(8.))
            .child(div().flex().items_start().gap(px(8.)).child(div().flex_1().child(self.legend(meta)))
                .child(self.clear_button(View::Timeline, ClearScope::Turns, meta, cx)))
            .children(turns.iter().map(|t| {
                let open = t.turn == shown;
                let dur = (t.end.unwrap_or(now) - t.start).max(1.);
                let stuck = t.spans.iter().filter(|s| s.stuck.is_some()).count();
                let mut by: Vec<(Group, f64)> = GROUPS.iter().map(|g| (*g, 0.)).collect();
                for (c, ms) in &t.totals {
                    if let Some(slot) = by.iter_mut().find(|(g, _)| *g == group_of(c)) {
                        slot.1 += ms;
                    }
                }
                by.push((Group::Model, t.model));
                by.retain(|(_, ms)| *ms > 0.);
                let sum: f64 = by.iter().map(|(_, ms)| ms).sum::<f64>().max(1.);
                let id = t.turn.clone();
                let (dismissed, session) = (t.turn.clone(), session.clone());
                let prompt = if t.prompt.is_empty() { tr("Turn without a prompt").to_owned() } else { t.prompt.clone() };
                div().id(SharedString::from(format!("mx-turn-{}", t.turn))).flex().flex_col().px(px(10.)).py(px(8.)).rounded(px(10.))
                    .border_1().border_color(if open { p.line2 } else { p.line }).bg(p.appearance.color("--surface2").unwrap_or(p.surface))
                    .child(div().id(SharedString::from(format!("mx-th-{}", t.turn))).flex().items_center().gap(px(8.)).cursor_pointer()
                        .aria_label(format!("{prompt}, {}", span(dur)))
                        .child(div().flex_1().min_w_0().truncate().text_color(p.ink).child(prompt))
                        .when(stuck > 0, |h| h.child(badge(p, meta, true, if stuck == 1 { trf("{n} stuck##one", &[("n", &stuck)]) } else { trf("{n} stuck", &[("n", &stuck)]) })))
                        .when(t.end.is_none(), |h| h.child(badge(p, meta, false, tr("now").to_owned())))
                        .child(div().flex_none().text_size(meta).text_color(p.muted).child(span(dur)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let m = &mut app.panel_ui.metrics;
                            m.picked_turn = Some(if m.picked_turn.as_deref() == Some(id.as_str()) { String::new() } else { id.clone() });
                            cx.notify();
                        })))
                    .child(div().flex().gap(px(2.)).h(px(10.)).mt(px(7.)).w_full()
                        .children(by.iter().map(|(g, ms)| div().h_full().min_w(px(2.)).w(relative((*ms / sum) as f32)).rounded(px(2.)).bg(color(*g, &p)))))
                    .when(open, |card| card.child(self.lanes(t, dur, now, meta, ui)))
                    .when(open && t.end.is_some(), |card| card.child(div().flex().justify_end().mt(px(8.))
                        .child(action_button(p, meta, format!("mx-dismiss-turn-{}", t.turn), tr("Dismiss this turn").to_owned())
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.request(ClientMessage::MetricsDismiss { scope: DismissScope::Turn, id: dismissed.clone(), session_id: Some(session.clone()), weeks: None });
                                cx.notify();
                            })))))
            }))
            .into_any_element()
    }

    fn lanes(&self, t: &TurnTimeline, dur: f64, now: f64, meta: gpui::Pixels, _ui: gpui::Pixels) -> AnyElement {
        let p = self.palette;
        let pos = |at: f64| (((at - t.start) / dur).clamp(0., 1.)) as f32;
        let lane = |g: Group, spans: Vec<&TurnSpan>| {
            div().flex().items_center().gap(px(8.)).h(px(19.))
                .child(div().w(px(88.)).flex_none().truncate().text_size(meta).text_color(p.muted).child(group_name(g)))
                .child(div().relative().flex_1().h(px(14.)).rounded(px(3.)).bg(p.soft)
                    .children(spans.into_iter().map(|s| {
                        let end = s.end.unwrap_or(now);
                        let bad = matches!(s.outcome, Some(ToolOutcome::Timeout | ToolOutcome::Error));
                        let label = format!("{} · {}{}{}", s.label, span(end - s.start),
                            if s.stuck.is_some() { format!(" · {}", tr("stuck")) } else { String::new() },
                            s.outcome.as_ref().filter(|o| **o != ToolOutcome::Ok).map(|o| format!(" · {}", outcome_name(o))).unwrap_or_default());
                        let tip = format!("{label}\n{} → {}", clock(s.start), s.end.map(clock).unwrap_or_else(|| tr("running").to_owned()));
                        div().id(SharedString::from(format!("mx-span-{}", s.id))).absolute().top(px(2.)).bottom(px(2.))
                            .left(relative(pos(s.start))).w(relative((pos(end) - pos(s.start)).max(0.004))).min_w(px(2.)).rounded(px(2.))
                            .bg(color(g, &p))
                            .when(s.stuck.is_some(), |d| d.border_1().border_color(p.amber).opacity(0.85))
                            .when(bad && s.stuck.is_none(), |d| d.border_1().border_color(p.red))
                            .aria_label(label)
                            .tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx))
                    })))
        };
        let mut rows: Vec<(Group, Vec<&TurnSpan>)> = Vec::new();
        for s in &t.spans {
            let g = group_of(&s.category);
            match rows.iter_mut().find(|(k, _)| *k == g) {
                Some((_, list)) => list.push(s),
                None => rows.push((g, vec![s])),
            }
        }
        rows.sort_by_key(|(g, _)| GROUPS.iter().position(|x| x == g));
        div().flex().flex_col().gap(px(5.)).mt(px(10.))
            .children(rows.into_iter().map(|(g, spans)| lane(g, spans)))
            .when(t.more > 0., |d| d.child(div().text_size(meta).text_color(p.faint).child(trf("{n} more calls not drawn", &[("n", &(t.more as i64))]))))
            .into_any_element()
    }

    fn render_metrics_incidents(&self, meta: gpui::Pixels, ui: gpui::Pixels, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = &self.panel_ui.metrics;
        let Some(items) = m.incidents.as_ref() else { return self.metrics_wait(tr("Loading…")) };
        if items.is_empty() {
            return self.metrics_wait(tr("No stuck calls, timeouts or early exits yet."));
        }
        let count = |k: Option<&IncidentKind>| items.iter().filter(|i| k.is_none_or(|k| i.kind == *k)).count();
        let kinds = [None, Some(IncidentKind::Stuck), Some(IncidentKind::Timeout), Some(IncidentKind::EarlyExit)];
        let chips = div().flex().flex_wrap().gap(px(6.)).mb(px(8.)).children(kinds.into_iter().filter(|k| k.is_none() || count(k.as_ref()) > 0).map(|k| {
            let n = count(k.as_ref());
            let on = m.filter == k;
            let label = trf(match &k {
                None => "All {n}",
                Some(IncidentKind::Stuck) => "Stuck {n}",
                Some(IncidentKind::Timeout) => "Timeouts {n}",
                _ => "Exited early {n}",
            }, &[("n", &n)]);
            let pick = k.clone();
            div().id(SharedString::from(format!("mx-chip-{label}"))).px(px(10.)).py(px(2.)).rounded(px(999.)).border_1().cursor_pointer()
                .text_size(meta).border_color(if on { p.fill } else { p.line2 }).bg(if on { p.fill } else { gpui::transparent_black() })
                .text_color(if on { p.on_fill } else { p.muted }).child(label)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.panel_ui.metrics.filter = pick.clone();
                    cx.notify();
                }))
        }));
        div().flex().flex_col()
            .child(div().flex().items_start().gap(px(8.)).child(div().flex_1().child(chips))
                .child(self.clear_button(View::Incidents, ClearScope::Incidents, meta, cx)))
            .children(items.iter().filter(|i| m.filter.as_ref().is_none_or(|k| i.kind == *k)).map(|i| self.incident_row(i, meta, ui, cx)))
            .into_any_element()
    }

    fn incident_row(&self, i: &Incident, meta: gpui::Pixels, _ui: gpui::Pixels, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = &self.panel_ui.metrics;
        let open = m.picked_incident.as_deref() == Some(i.id.as_str());
        let stuck = i.kind == IncidentKind::Stuck;
        let ms = i.ms.or_else(|| i.open.then(|| crate::display_time::now() - i.at));
        let kind = tr(match i.kind { IncidentKind::Stuck => "Stuck", IncidentKind::Timeout => "Timeout", _ => "Exited early" });
        let provider = match i.provider { crate::protocol::Provider::Codex => "Codex", crate::protocol::Provider::Opencode => "OpenCode", _ => "Claude" };
        let mut meta_line = format!("{kind} · {} · {provider} · {}", i.session_name, clock(i.at));
        if i.open {
            meta_line.push_str(&format!(" · {}", tr("still running")));
        } else if i.outcome == Some(ToolOutcome::Interrupted) {
            meta_line.push_str(&format!(" · {}", tr("interrupted")));
        }
        let id = i.id.clone();
        let icon = if stuck { gpui_kit_assets::IconName::TriangleAlert } else { gpui_kit_assets::IconName::CircleX };
        div().id(SharedString::from(format!("mx-inc-{}", i.id))).flex().flex_col().border_t_1().border_color(p.line)
            .when(open, |d| d.bg(p.appearance.color("--surface2").unwrap_or(p.surface)).mx(px(-12.)).px(px(12.)))
            .child(div().id(SharedString::from(format!("mx-ih-{}", i.id))).flex().gap(px(8.)).py(px(8.)).cursor_pointer()
                .child(div().w(px(18.)).flex_none().pt(px(2.)).child(gpui_component::Icon::new(icon).size(px(14.)).text_color(if stuck { p.amber } else { p.red })))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                    .child(div().flex().gap(px(8.))
                        .child(div().flex_1().min_w_0().truncate().font_family(crate::theme::CODE_FONT).text_color(p.ink).child(i.label.clone()))
                        .child(div().flex_none().text_size(meta).text_color(p.muted).child(ms.map(span).unwrap_or_default())))
                    .child(div().text_size(meta).text_color(p.muted).child(meta_line)))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let m = &mut app.panel_ui.metrics;
                    m.picked_incident = if m.picked_incident.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                    cx.notify();
                })))
            .when(open, |d| d.child(self.incident_more(i, meta, cx)))
            .into_any_element()
    }

    fn incident_more(&self, i: &Incident, meta: gpui::Pixels, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let filing = self.panel_ui.metrics.filing.as_ref().filter(|f| f.id == i.id);
        let busy = filing.is_some_and(|f| !f.done);
        let button = |id: String, label: String| action_button(p, meta, id, label);
        let session = i.session_id.clone();
        let incident = i.id.clone();
        let dismissed = i.id.clone();
        div().flex().flex_col().gap(px(6.)).pl(px(26.)).pb(px(10.))
            .children(i.logs.iter().map(|l| {
                let path = l.path.clone();
                div().id(SharedString::from(format!("mx-log-{}", l.path))).flex().items_center().gap(px(6.)).px(px(8.)).py(px(4.)).rounded(px(7.))
                    .border_1().border_color(p.line).bg(p.surface).cursor_pointer().text_size(meta)
                    .child(div().flex_1().min_w_0().truncate().font_family(crate::theme::CODE_FONT).child(l.path.rsplit('/').next().unwrap_or(&l.path).to_owned()))
                    .child(div().flex_none().text_color(p.muted).child(l.label.clone()))
                    .tooltip({
                        let tip = trf("{path} · click to copy", &[("path", &l.path)]);
                        move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if !app.open_file_view(&path, None, window, cx) {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                        }
                    }))
            }))
            .child(div().flex().flex_wrap().gap(px(6.))
                .child(button(format!("mx-open-{}", i.id), tr("Open session").to_owned()).on_click(cx.listener(move |app, _, window, cx| {
                    app.open_session(session.clone(), window, cx);
                })))
                .when_some(i.issue.as_ref(), |row, issue| {
                    let url = issue.url.clone();
                    row.child(button(format!("mx-issue-{}", i.id), trf("Issue #{n}", &[("n", &(issue.number as i64))])).on_click(move |_, _, cx| cx.open_url(&url)))
                })
                .when(i.issue.is_none() && filing.is_none_or(|f| f.dry_run.is_none()), |row| row.child(
                    div().id(SharedString::from(format!("mx-file-{}", i.id))).flex().items_center().h(px(32.)).px(px(14.)).rounded(px(8.))
                        .bg(p.fill).text_color(p.on_fill).text_size(meta)
                        .when(busy, |b| b.opacity(0.45)).when(!busy, |b| b.cursor_pointer())
                        .child(if busy { tr("Filing…") } else { tr("File issue") })
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.confirm_incident_issue(incident.clone(), window, cx);
                        }))))
                .child(div().ml_auto().child(button(format!("mx-dismiss-{}", i.id), tr("Dismiss").to_owned())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.request(ClientMessage::MetricsDismiss { scope: DismissScope::Incident, id: dismissed.clone(), session_id: None, weeks: None });
                        cx.notify();
                    })))))
            .when_some(filing.and_then(|f| f.error.clone()), |d, e| d.child(div().text_size(meta).text_color(p.red).child(e)))
            .when_some(filing.and_then(|f| f.dry_run.as_ref()), |d, run| d.child(dry_run_sheet(p, meta, run)))
            .into_any_element()
    }

    // Clearing a whole history asks for a second click.
    fn clear_button(&self, view: View, scope: ClearScope, meta: gpui::Pixels, cx: &gpui::Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        let armed = self.panel_ui.metrics.clear_armed == Some(view);
        let session = self.store.current.clone();
        action_button(p, meta, format!("mx-clear-{}", view as u8), if armed { tr("Click again to clear") } else { tr("Clear history") }.to_owned())
            .when(armed, |b| b.border_color(p.red).text_color(p.red))
            .on_click(cx.listener(move |app, _, _, cx| {
                let m = &mut app.panel_ui.metrics;
                if m.clear_armed != Some(view) {
                    m.clear_armed = Some(view);
                } else {
                    m.clear_armed = None;
                    let session_id = matches!(scope, ClearScope::Turns).then(|| session.clone()).flatten();
                    app.request(ClientMessage::MetricsClear { scope: scope.clone(), session_id, weeks: None });
                }
                cx.notify();
            }))
    }

    fn render_metrics_weeks(&self, meta: gpui::Pixels, _ui: gpui::Pixels, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = &self.panel_ui.metrics;
        let Some(data) = m.compare.as_ref() else { return self.metrics_wait(tr("Loading…")) };
        if data.total == 0. {
            return self.metrics_wait(tr("No tool calls measured yet."));
        }
        let newest = |r: &MetricRow| r.weeks.iter().rev().flatten().next().cloned();
        let with_data = (0..data.weeks.len()).filter(|i| data.rows.iter().any(|r| r.weeks[*i].is_some())).count();
        let full = (0..data.weeks.len()).filter(|i| data.rows.iter().any(|r| r.key.starts_with("category:") && r.weeks[*i].as_ref().is_some_and(|w| w.n >= data.min_n))).count();
        let regressions = data.rows.iter().filter(|r| r.regression.is_some()).count();
        let stat = |value: String, label: &str, warn: bool| div().flex().flex_col()
            .child(div().text_size(px(18.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(if warn { p.amber } else { p.ink }).child(value))
            .child(div().text_size(meta).text_color(p.faint).child(label.to_owned()));
        let mut cats: Vec<&MetricRow> = data.rows.iter().filter(|r| r.key.starts_with("category:") && r.weeks.iter().any(Option::is_some)).collect();
        cats.sort_by(|a, b| newest(b).map_or(0., |w| w.n).total_cmp(&newest(a).map_or(0., |w| w.n)));
        let tools = |c: &ToolCategory| {
            let mut list: Vec<&MetricRow> = data.rows.iter().filter(|r| !r.key.starts_with("category:") && r.category == *c && r.weeks.iter().any(Option::is_some)).collect();
            list.sort_by(|a, b| b.regression.is_some().cmp(&a.regression.is_some()).then(newest(b).map_or(0., |w| w.n).total_cmp(&newest(a).map_or(0., |w| w.n))));
            list.truncate(6);
            list
        };
        let header = div().flex().items_center().gap(px(6.)).py(px(4.)).border_b_1().border_color(p.line).text_size(meta).text_color(p.faint)
            .child(div().flex_1().child(tr("Tool")))
            .child(div().w(px(84.)).text_right().child(if full < 2 { tr("This week").to_owned() } else { trf("p95 · {n} wk", &[("n", &data.weeks.len())]) }))
            .child(div().w(px(70.)).text_right().child(tr("Median")))
            .child(div().w(px(70.)).text_right().child("p95"))
            .child(div().w(px(36.)).text_right().child("n"));
        div().flex().flex_col()
            .child(div().flex().gap(px(18.)).mb(px(10.))
                .child(stat(with_data.to_string(), if with_data == 1 { tr("week##one") } else { tr("weeks") }, false))
                .child(stat((data.total as i64).to_string(), tr("calls"), false))
                .child(stat(if full < 2 { "—".into() } else { regressions.to_string() }, if regressions == 1 { tr("regression") } else { tr("regressions") }, regressions > 0 && full >= 2)))
            .when(full < 2, |d| d.child(div().mb(px(10.)).px(px(10.)).py(px(8.)).rounded(px(9.)).border_1().border_color(p.line2).text_size(meta).text_color(p.muted)
                .child(trf("Comparisons start once two weeks have {n} or more calls. Measuring since {date}.", &[
                    ("n", &(data.min_n as i64)), ("date", &data.since.and_then(crate::conversation::local_time::month_day).unwrap_or_else(|| "—".into())),
                ]))))
            .child(div().flex().justify_end().mb(px(8.)).child(self.clear_button(View::Weeks, ClearScope::Weeks, meta, cx)))
            .child(header)
            .children(cats.into_iter().flat_map(|c| std::iter::once(c).chain(tools(&c.category))).map(|r| self.week_row(r, data, meta, cx)))
            .into_any_element()
    }

    fn week_row(&self, r: &MetricRow, data: &Compare, meta: gpui::Pixels, cx: &gpui::Context<Self>) -> AnyElement {
        let p = self.palette;
        let cat = r.key.starts_with("category:");
        let w = r.weeks.iter().rev().flatten().next();
        let few = w.is_none_or(|w| w.n < data.min_n);
        let open = self.panel_ui.metrics.picked_row.as_deref() == Some(r.key.as_str());
        let name = if cat { category_name(&r.category).to_owned() } else { r.label.split("__").last().unwrap_or(&r.label).to_owned() };
        let g = group_of(&r.category);
        let max = r.weeks.iter().flatten().map(|w| w.p95).fold(1., f64::max);
        let spark = div().w(px(84.)).h(px(18.)).flex().items_end().justify_end().gap(px(2.))
            .children(r.weeks.iter().enumerate().map(|(i, wk)| {
                let last = i + 1 == r.weeks.len();
                match wk {
                    Some(wk) => div().w(px(7.)).min_h(px(2.)).h(px((2. + 14. * wk.p95 / max) as f32)).rounded(px(1.))
                        .bg(if last && r.regression.is_some() { p.amber } else { color(g, &p) }),
                    None => div().w(px(7.)).h(px(1.)).bg(p.line2),
                }
            }));
        let text = if few { p.faint } else { p.ink };
        let key = r.key.clone();
        let dismissed = r.key.clone();
        let regression = r.regression.as_ref().map(|reg| trf("{x}× slower", &[("x", &decimal(reg.ratio))]));
        div().flex().flex_col().border_b_1().border_color(p.line).when(cat, |d| d.bg(p.appearance.color("--surface2").unwrap_or(p.surface)))
            .child(div().id(SharedString::from(format!("mx-row-{}", r.key))).flex().items_center().gap(px(6.)).py(px(5.)).cursor_pointer().text_size(meta)
                .child(div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(6.)).when(!cat, |d| d.pl(px(14.)))
                    .when(cat, |d| d.child(div().size(px(8.)).rounded(px(2.)).bg(color(g, &p))))
                    .child(div().min_w_0().truncate().text_color(text).when(cat, |d| d.font_weight(gpui::FontWeight::SEMIBOLD)).when(!cat, |d| d.font_family(crate::theme::CODE_FONT)).child(name))
                    .when(few, |d| d.child(badge(p, meta, false, tr("few").to_owned())))
                    .when_some(regression, |d, text| d.child(badge(p, meta, true, text))))
                .child(spark)
                .child(div().w(px(70.)).text_right().text_color(text).child(w.map(|w| span(w.p50)).unwrap_or_else(|| "—".into())))
                .child(div().w(px(70.)).text_right().text_color(if r.regression.is_some() { p.amber } else { text }).child(w.map(|w| span(w.p95)).unwrap_or_else(|| "—".into())))
                .child(div().w(px(36.)).text_right().text_color(text).child(w.map_or(0, |w| w.n as i64).to_string()))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let m = &mut app.panel_ui.metrics;
                    m.picked_row = if m.picked_row.as_deref() == Some(key.as_str()) { None } else { Some(key.clone()) };
                    cx.notify();
                })))
            .when(open, |d| d.child(div().flex().flex_col().pl(px(18.)).pb(px(8.)).text_size(meta)
                .child(div().flex().text_color(p.faint).child(div().flex_1().child(tr("Week of"))).child(div().w(px(50.)).text_right().child("n"))
                    .child(div().w(px(70.)).text_right().child(tr("Median"))).child(div().w(px(70.)).text_right().child("p95")))
                .children(data.weeks.iter().zip(&r.weeks).filter_map(|(week, wk)| wk.as_ref().map(|wk| div().flex().py(px(2.)).text_color(p.ink)
                    .child(div().flex_1().child(week.clone()))
                    .child(div().w(px(50.)).text_right().child((wk.n as i64).to_string()))
                    .child(div().w(px(70.)).text_right().child(span(wk.p50)))
                    .child(div().w(px(70.)).text_right().child(span(wk.p95))))))
                .child(div().flex().justify_end().mt(px(6.)).child(action_button(p, meta, format!("mx-dismiss-row-{}", r.key), tr("Dismiss this row").to_owned())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.request(ClientMessage::MetricsDismiss { scope: DismissScope::Week, id: dismissed.clone(), session_id: None, weeks: None });
                        cx.notify();
                    }))))))
            .into_any_element()
    }
}

// The pane's outlined action, at the app's comfortable height (web: `.mx-acts .btnx`).
fn action_button(p: crate::theme::Palette, meta: gpui::Pixels, id: String, label: String) -> gpui::Stateful<gpui::Div> {
    div().id(SharedString::from(id)).flex().items_center().h(px(32.)).px(px(12.)).rounded(px(8.)).border_1().border_color(p.line2)
        .cursor_pointer().text_size(meta).text_color(p.muted).hover(|b| b.bg(p.soft).text_color(p.ink)).child(label)
}

// A test server (CW_INCIDENT_DRY_RUN=1) answers with what it would have filed instead of filing it.
fn dry_run_sheet(p: crate::theme::Palette, meta: gpui::Pixels, run: &IncidentDryRun) -> gpui::Div {
    let block = |text: String| div().px(px(10.)).py(px(8.)).rounded(px(8.)).bg(p.surface).text_size(meta * 0.92)
        .font_family(crate::theme::CODE_FONT).max_h(px(220.)).overflow_hidden().child(text);
    div().flex().flex_col().gap(px(7.)).px(px(12.)).py(px(10.)).rounded(px(12.)).border_1().border_color(p.line2).bg(p.bg).text_size(meta)
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(tr("Dry run: nothing was filed")))
        .child(div().font_family(crate::theme::CODE_FONT).child(run.repo.clone()))
        .child(block(run.command.clone()))
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(run.title.clone()))
        .child(block(run.body.clone()))
}

fn badge(p: crate::theme::Palette, meta: gpui::Pixels, warn: bool, text: String) -> gpui::Div {
    div().flex_none().flex().items_center().gap(px(4.)).px(px(6.)).rounded(px(6.)).text_size(meta * 0.92)
        .bg(if warn { p.amber_bg } else { p.soft }).text_color(if warn { p.amber } else { p.muted })
        .when(warn, |b| b.child(gpui_component::Icon::new(gpui_kit_assets::IconName::TriangleAlert).size(px(11.))))
        .child(text)
}
