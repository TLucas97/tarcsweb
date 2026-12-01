use crate::{
    protocol::{ClientMessage, LogSource, LogSourceInfo, ProcRow, ProcState, ServerMessage},
    shell::Desktop,
    theme::CODE_FONT,
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, list,
    prelude::FluentBuilder, px,
};
use std::rc::Rc;
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;

pub(super) struct ProcessLog {
    session: String,
    task: String,
    text: String,
    sources: Vec<LogSourceInfo>,
    shown: String,
    source: Option<LogSource>,
    path: Option<String>,
    truncated: bool,
    // The source the user picked; replies for the previous one are dropped until it lands.
    wanted: Option<String>,
    // Shown in the full-screen detail column instead of a dialog.
    inline: bool,
    // The inline log renders only the visible lines.
    lines: Rc<Vec<SharedString>>,
    list: ListState,
}

impl ProcessLog {
    fn new(session: String, task: String, inline: bool) -> Self {
        Self {
            session,
            task,
            text: String::new(),
            sources: Vec::new(),
            shown: String::new(),
            source: None,
            path: None,
            truncated: false,
            wanted: None,
            inline,
            lines: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
        }
    }

    fn set_text(&mut self, text: &str) {
        let line = |line: &str| -> SharedString { if line.is_empty() { " ".into() } else { line.to_owned().into() } };
        let old = self.lines.len();
        let top = self.list.logical_scroll_top();
        if old > 0 && !self.text.is_empty() && text.starts_with(self.text.as_str()) {
            // Streaming: only the tail is parsed; an unfinished last line is replaced, earlier rows stay.
            let (keep, from) = if self.text.ends_with('\n') {
                (old, self.text.len())
            } else {
                (old - 1, self.text.rfind('\n').map_or(0, |at| at + 1))
            };
            let lines = Rc::make_mut(&mut self.lines);
            lines.truncate(keep);
            lines.extend(text[from..].lines().map(line));
            self.list.splice(keep..old, lines.len() - keep);
            // A splice over the row the reader is inside would drop the offset within it.
            if top.item_ix >= keep {
                self.list.scroll_to(top);
            }
        } else {
            self.lines = Rc::new(text.lines().map(line).collect());
            self.list.reset(self.lines.len());
            self.list.scroll_to(top);
        }
        self.text.clear();
        self.text.push_str(text);
    }

    pub(super) fn observe(&mut self, message: &ServerMessage) {
        let ServerMessage::ProcLog {
            session_id,
            task_id,
            sources,
            shown,
            source,
            path,
            text,
            truncated,
            ..
        } = message
        else {
            return;
        };
        if self.session != *session_id
            || self.task != *task_id
            || self.wanted.as_ref().is_some_and(|wanted| wanted != shown)
        {
            return;
        }
        self.wanted = None;
        self.sources.clone_from(sources);
        self.shown.clone_from(shown);
        self.source = Some(source.clone());
        self.path.clone_from(path);
        if let Some(text) = text {
            self.set_text(text);
        }
        if let Some(truncated) = truncated {
            self.truncated = *truncated;
        }
    }

    fn watch(&self, source: Option<String>) -> ClientMessage {
        ClientMessage::WatchLog {
            session_id: self.session.clone(),
            task_id: Some(self.task.clone()),
            source,
        }
    }
}

impl Desktop {
    pub(super) fn render_processes(
        &self,
        session: &str,
        query: &str,
        now: f64,
        cleared: Option<&std::collections::HashMap<String, f64>>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.store.panels.get(session)?;
        let matches_query = |proc: &&ProcRow| {
            (proc.state == ProcState::Running
                || cleared.and_then(|ids| ids.get(&proc.id)) != Some(&proc.started_at))
                && (query.is_empty()
                || proc.command.to_lowercase().contains(query)
                || proc
                    .label
                    .as_ref()
                    .is_some_and(|label| label.to_lowercase().contains(query)))
        };
        let rows = panel.procs.iter().filter(matches_query);
        if rows.clone().next().is_none() {
            return None;
        }
        let running = panel
            .procs
            .iter()
            .filter(|proc| proc.state == ProcState::Running)
            .count();
        let p = self.palette;
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(2.))
                .mt(px(8.))
                .pt(px(7.))
                .border_t_1()
                .border_color(p.line)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(7.))
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(div().font_weight(FontWeight::MEDIUM).child("Processes"))
                        .child(
                            div()
                                .font_family(CODE_FONT)
                                .child(format!("{running} running")),
                        ),
                )
                .child(
                    div()
                        .id("process-rows")
                        .children(rows.map(|proc| {
                            let (icon, color, note) = match proc.state {
                                ProcState::Running => (IconName::Circle, p.accent, None),
                                ProcState::Done => (
                                    IconName::Check,
                                    p.appearance.color("--green").unwrap_or(p.muted),
                                    None,
                                ),
                                ProcState::Failed => (
                                    IconName::Close,
                                    p.red,
                                    Some(proc.exit.filter(|exit| *exit != 0.).map_or_else(
                                        || "failed".into(),
                                        |exit| format!("exit {exit}"),
                                    )),
                                ),
                                _ => (IconName::Minus, p.muted, Some("stopped".into())),
                            };
                            let name = process_name(proc).to_owned();
                            let is_running = proc.state == ProcState::Running;
                            let seconds = ((proc.ended_at.unwrap_or(now) - proc.started_at)
                                / 1_000.)
                                .max(0.) as u64;
                            let elapsed = super::duration(seconds as f64 * 1_000.);
                            let session = session.to_owned();
                            let stop_session = session.clone();
                            let task = proc.id.clone();
                            let stop_task = task.clone();
                            let title = name.clone();
                            div()
                                .id(format!("process-row-{}", proc.id))
                                .group("process-row")
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child(
                                    Button::new(format!("process-{}", proc.id)).cursor_pointer()
                                        .ghost()
                                        .small()
                                        .flex_1()
                                        .min_w_0()
                                        .justify_start()
                                        .tooltip(proc.command.clone())
                                        .accessibility_label(format!(
                                            "{name}, {}",
                                            note.as_deref().unwrap_or(if is_running {
                                                "running"
                                            } else {
                                                "done"
                                            })
                                        ))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(7.))
                                                .w_full()
                                                .min_w_0()
                                                .child(div().flex_none().text_color(color).child(
                                                    if is_running {
                                                        div()
                                                            .size(px(7.))
                                                            .rounded_full()
                                                            .bg(p.accent)
                                                            .into_any_element()
                                                    } else {
                                                        crate::dock::chrome_icon(icon)
                                                            .size(px(11.))
                                                            .into_any_element()
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(13.))
                                                        .when(
                                                            proc.label
                                                                .as_deref()
                                                                .is_none_or(str::is_empty),
                                                            |label| label.font_family(CODE_FONT),
                                                        )
                                                        .child(name.clone()),
                                                )
                                                .children(note.map(|note| {
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(12.))
                                                        .text_color(color)
                                                        .child(note)
                                                }))
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(12.))
                                                        .text_color(p.muted)
                                                        .child(elapsed),
                                                ),
                                        )
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.open_process_log(
                                                session.clone(),
                                                task.clone(),
                                                title.clone(),
                                                window,
                                                cx,
                                            )
                                        })),
                                )
                                .when(is_running, |row| {
                                    row.child(
                                        div()
                                            .id("process-stop")
                                            .opacity(0.)
                                            .group_hover("process-row", |style| style.opacity(1.))
                                            .in_focus(|style| style.opacity(1.))
                                            .child(
                                                Button::new(format!("stop-process-{}", proc.id)).cursor_pointer()
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::Square)
                                                    .tooltip("Stop")
                                                    .accessibility_label(format!("Stop {name}"))
                                                    .disabled(!self.can_write())
                                                    .on_click(cx.listener(move |app, _, _, _| {
                                                        app.request(ClientMessage::StopTask {
                                                            session_id: stop_session.clone(),
                                                            task_id: stop_task.clone(),
                                                        });
                                                    })),
                                            ),
                                    )
                                })
                        })),
                )
                .into_any_element(),
        )
    }

    pub(super) fn open_process_log(
        &mut self,
        session: String,
        task: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let log = ProcessLog::new(session, task, false);
        if !self.request(log.watch(None)) {
            return;
        }
        self.panel_ui.process_log = Some(log);
        let desktop = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let Some(app) = desktop.upgrade() else {
                return dialog;
            };
            let close = desktop.clone();
            let app = app.read(cx);
            let p = app.palette;
            let Some(log) = &app.panel_ui.process_log else {
                return dialog;
            };
            let text = log.text.clone();
            let info = match log.source.as_ref() {
                Some(LogSource::Live) => "Live output from the CLI, last 8 KB".into(),
                Some(LogSource::File) => "Read from the output file the SDK reported".into(),
                Some(LogSource::Summary) => "Task summary from the SDK".into(),
                Some(LogSource::Redirect) => format!(
                    "Read from {}",
                    log.path.as_deref().unwrap_or("the output file")
                ),
                _ => "Loading output…".into(),
            };
            dialog
                .title(title.clone())
                .width(px(760.).min(window.viewport_size().width - px(30.)))
                .on_close(move |_, _, cx| {
                    let _ = close.update(cx, |app, cx| {
                        if let Some(log) = app.panel_ui.process_log.take() {
                            app.request(ClientMessage::WatchLog {
                                session_id: log.session,
                                task_id: None,
                                source: None,
                            });
                            cx.notify();
                        }
                    });
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .when(log.sources.len() > 1, |body| {
                            body.child(div().flex().flex_wrap().gap(px(4.)).children(
                                log.sources.iter().map(|source| {
                                    let choice = desktop.clone();
                                    let key = source.key.clone();
                                    let command = log.watch(Some(source.key.clone()));
                                    Button::new(source.key.clone()).cursor_pointer()
                                        .small()
                                        .ghost()
                                        .label(source.label.clone())
                                        .selected(source.key == log.shown)
                                        .on_click(move |_, _, cx| {
                                            let _ = choice.update(cx, |app, cx| {
                                                if let Some(log) = app.panel_ui.process_log.as_mut() {
                                                    log.wanted = Some(key.clone());
                                                    log.text.clear();
                                                }
                                                app.request(command.clone());
                                                cx.notify();
                                            });
                                        })
                                }),
                            ))
                        })
                        .child(
                            div()
                                .id("process-output")
                                .role(Role::Log)
                                .aria_label("Process output")
                                .max_h(px(500.))
                                .overflow_y_scroll()
                                .whitespace_normal()
                                .font_family(CODE_FONT)
                                .text_size(px(12.))
                                .child(text),
                        )
                        .child(div().text_size(px(12.)).text_color(p.muted).child(
                            if log.truncated {
                                format!("{info} · older output cut")
                            } else {
                                info
                            },
                        )),
                )
        });
        cx.notify();
    }

    // Full screen shows a process log in the detail column, never as a dialog (web `pickProc`).
    pub(super) fn open_process_log_inline(&mut self, session: String, task: String, cx: &mut Context<Self>) {
        let log = ProcessLog::new(session, task, true);
        if !self.request(log.watch(None)) {
            return;
        }
        self.panel_ui.process_log = Some(log);
        self.panel_ui.agent_pane = None;
        self.panel_ui.agent_detail = None;
        cx.notify();
    }

    pub(super) fn inline_log_open(&self) -> bool {
        self.panel_ui.process_log.as_ref().is_some_and(|log| log.inline)
    }

    pub(super) fn inline_log_task(&self) -> Option<&str> {
        self.panel_ui.process_log.as_ref().filter(|log| log.inline).map(|log| log.task.as_str())
    }

    // Stops the inline log's stream; a dialog log closes through its own dialog.
    pub(super) fn close_process_log(&mut self) {
        if self.inline_log_open()
            && let Some(log) = self.panel_ui.process_log.take()
        {
            self.request(ClientMessage::WatchLog { session_id: log.session, task_id: None, source: None });
        }
    }

    // Web `LogBody` in `.adet.ilog`: header, source tabs, the streaming output and its source line.
    pub(super) fn render_inline_log(&self, now: f64, cx: &Context<Self>) -> Option<AnyElement> {
        let log = self.panel_ui.process_log.as_ref().filter(|log| log.inline)?;
        let p = self.palette;
        let meta = self.text_scale.size(crate::theme::TypeRole::Meta);
        let caption = self.text_scale.size(crate::theme::TypeRole::Caption);
        let ui = self.text_scale.size(crate::theme::TypeRole::Ui);
        let faint = p.appearance.color("--faint").unwrap_or(p.muted);
        let surface2 = p.appearance.color("--surface2").unwrap_or(p.soft);
        let proc = self.store.panels.get(&log.session).and_then(|panel| panel.procs.iter().find(|proc| proc.id == log.task));
        let name = proc.map_or_else(|| log.task.clone(), |proc| process_name(proc).to_owned());
        let info = match log.source.as_ref() {
            Some(LogSource::Live) => "Live output from the CLI, last 8 KB · keeps streaming while it runs".to_owned(),
            Some(LogSource::File) => "Read from the output file the SDK reported".to_owned(),
            Some(LogSource::Summary) => "No output to read; this is the task summary from the SDK".to_owned(),
            Some(LogSource::Redirect) => format!(
                "Read from {}, where the command writes its output · keeps updating while it runs",
                log.path.as_deref().unwrap_or("the file")
            ),
            _ => String::new(),
        };
        let state = proc.map(|proc| match proc.state {
            ProcState::Running => "running",
            ProcState::Done => "done",
            ProcState::Failed => "failed",
            _ => "stopped",
        });
        Some(
            div()
                .flex()
                .flex_col()
                .size_full()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(7.))
                        .text_size(meta)
                        .text_color(p.muted)
                        .bg(surface2)
                        .border_b_1()
                        .border_color(p.line)
                        .when(log.sources.len() > 1, |head| {
                            head.child(div().flex().flex_none().p(px(2.)).rounded(px(8.)).bg(p.soft).children(
                                log.sources.iter().map(|source| {
                                    let key = source.key.clone();
                                    let command = log.watch(Some(source.key.clone()));
                                    let on = source.key == log.shown;
                                    div()
                                        .id(gpui::SharedString::from(format!("ilog-src-{}", source.key)))
                                        .role(Role::Button)
                                        .aria_selected(on)
                                        .h(px(22.))
                                        .px(px(9.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .text_color(if on { p.ink } else { p.muted })
                                        .when(on, |tab| tab.bg(p.surface))
                                        .child(source.label.clone())
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if let Some(log) = app.panel_ui.process_log.as_mut() {
                                                log.wanted = Some(key.clone());
                                                log.text.clear();
                                            }
                                            app.request(command.clone());
                                            cx.notify();
                                        }))
                                }),
                            ))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(p.ink)
                                .when(proc.is_none_or(|proc| proc.label.as_deref().is_none_or(str::is_empty)), |n| n.font_family(CODE_FONT))
                                .child(name),
                        )
                        .children(state.map(|state| {
                            div().flex_none().when(state == "failed", |s| s.text_color(p.red)).child(state)
                        }))
                        .children(proc.map(|proc| {
                            div()
                                .ml_auto()
                                .flex_none()
                                .child(super::duration(proc.ended_at.unwrap_or(now) - proc.started_at))
                        })),
                )
                .child(
                    div()
                        .id("inline-process-output")
                        .role(Role::Log)
                        .aria_label("Process output")
                        .flex_1()
                        .min_h_0()
                        .font_family(CODE_FONT)
                        .text_size(ui)
                        .line_height(gpui::relative(1.6))
                        .text_color(p.muted)
                        .whitespace_normal()
                        .map(|body| {
                            if log.text.is_empty() {
                                body.px(px(16.)).py(px(14.)).text_color(faint).child(if log.source.is_none() { "Loading output…" } else { "No output yet" })
                            } else {
                                let lines = log.lines.clone();
                                body.child(
                                    list(log.list.clone(), move |ix, _, _| div().child(lines[ix].clone()).into_any_element())
                                        .size_full()
                                        .px(px(16.))
                                        .py(px(14.)),
                                )
                            }
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .px(px(12.))
                        .py(px(7.))
                        .border_t_1()
                        .border_color(p.soft)
                        .text_size(caption)
                        .text_color(faint)
                        .child(if log.truncated { format!("{info} · older output cut") } else { info }),
                )
                .into_any_element(),
        )
    }
}

pub(super) fn process_name(proc: &ProcRow) -> &str {
    proc.label
        .as_deref()
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| {
            proc.command
                .strip_prefix("cd ")
                .and_then(|command| command.split_once(" && ").map(|(_, rest)| rest))
                .unwrap_or(&proc.command)
        })
}
