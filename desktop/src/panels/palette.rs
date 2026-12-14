use crate::i18n::{tr, trf};
use crate::{protocol::ClientMessage, shell::Desktop, theme::dialog as kit};
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, Task, Window, div, px,
};
use gpui_component::{
    WindowExt as _,
    command::{Command, CommandGroup, CommandItem, CommandState},
};
use gpui_kit_assets::IconName;
use std::{cell::Cell, time::Duration};

#[derive(Clone)]
enum Pick {
    HistoryRow(String, i64),
}

struct PaletteRow {
    item: CommandItem,
    pick: Pick,
}

impl PaletteRow {
    fn new(label: impl Into<gpui::SharedString>, icon: IconName, pick: Pick) -> Self {
        Self {
            item: CommandItem::new()
                .label(label)
                .icon(crate::dock::chrome_icon(icon)),
            pick,
        }
    }
}

struct PaletteView {
    desktop: Entity<Desktop>,
    command: Entity<CommandState>,
    query: String,
    searching: Option<Task<()>>,
}

impl Desktop {
    pub(crate) fn reveal_history_match(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self
            .store
            .active
            .transcript
            .rows
            .iter()
            .position(|row| row.id.as_ref() == id)
        else {
            return false;
        };
        self.list.set_follow_mode(gpui::FollowMode::Normal);
        self.list.scroll_to_reveal_item(index);
        self.conversation_focus.focus(window, cx);
        true
    }

    pub(crate) fn open_palette(
        &mut self,
        history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !history {
            self.open_session_switcher(window, cx);
            return;
        }
        if self.store.selected().is_none() {
            return;
        }
        let command = cx.new(|cx| CommandState::new(window, cx));
        let desktop = cx.entity();
        let view = cx.new(|cx: &mut Context<PaletteView>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            PaletteView {
                desktop,
                command: command.clone(),
                query: String::new(),
                searching: None,
            }
        });
        let initial_focus = Cell::new(true);
        let p = self.palette;
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                command.update(cx, |state, cx| state.focus(window, cx));
            }
            kit::compact_frame(dialog, 600., p, window, cx)
                .child(kit::titled_body(tr("Find in conversation"), p).child(view.clone()))
        });
    }
}

impl Render for PaletteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.desktop.read(cx);
        let groups = self.history_rows(app);
        let mut command = Command::new(&self.command)
            .placeholder(tr("Find text…"))
            .max_h(px(445.))
            .filterable(false)
            .empty(|_, _, _| div().p(px(10.)).child(tr("No results")));
        for (title, rows) in &groups {
            command = command.group(
                rows.iter()
                    .fold(CommandGroup::new().label(title.clone()), |group, row| {
                        group.item(row.item.clone())
                    }),
            );
        }
        let desktop = self.desktop.downgrade();
        let view = cx.weak_entity();
        div()
            .id("palette-results")
            .role(Role::Group)
            .aria_label(tr("Search results"))
            .child(
                command
                    .on_query(move |query, window, cx| {
                        let _ = view.update(cx, |view, cx| view.search(query, window, cx));
                    })
                    .on_confirm(move |index, window, cx| {
                        let Some(row) = groups
                            .get(index.section)
                            .and_then(|(_, rows)| rows.get(index.row))
                        else {
                            return;
                        };
                        let pick = row.pick.clone();
                        window.close_dialog(cx);
                        let _ = desktop.update(cx, |app, cx| {
                            match pick {
                                Pick::HistoryRow(id, seq) => {
                                    app.panel_ui.expanded = false;
                                    if !app.reveal_history_match(&id, window, cx) {
                                        if let (Some(session_id), Some(before)) =
                                            (app.store.current.clone(), app.store.active.older)
                                            && !app.store.active.history_loading
                                            && app.request(ClientMessage::HistoryLoad {
                                                session_id,
                                                before,
                                                id: None,
                                                until: Some(seq as f64),
                                            })
                                        {
                                            app.store.active.history_loading = true;
                                            app.panel_ui.history_target = Some(id);
                                        } else {
                                            app.store.notice = Some(
                                                tr("The search result could not be opened.").into(),
                                            );
                                        }
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }),
            )
    }
}

impl PaletteView {
    fn search(&mut self, query: &str, window: &Window, cx: &mut Context<Self>) {
        let query = query.trim().to_owned();
        self.query.clone_from(&query);
        self.searching = None;
        if query.chars().count() >= 2 {
            let app = self.desktop.read(cx);
            let request = app
                .store
                .current
                .clone()
                .map(|session_id| ClientMessage::HistoryFind { session_id, query });
            if let Some(request) = request {
                let desktop = self.desktop.downgrade();
                let timer = cx.background_executor().timer(Duration::from_millis(180));
                self.searching = Some(cx.spawn_in(window, async move |_, cx| {
                    timer.await;
                    let _ = cx.update(|_, cx| {
                        let _ = desktop.update(cx, |app, cx| {
                            if app.store.connected() {
                                app.request(request);
                            }
                            cx.notify();
                        });
                    });
                }));
            }
        }
        cx.notify();
    }

    fn history_rows(&self, app: &Desktop) -> Vec<(String, Vec<PaletteRow>)> {
        let Some((session, query, hits, error)) = &app.panel_ui.found else {
            return Vec::new();
        };
        if query != &self.query || !app.is_selected(session) || error.is_some() {
            return Vec::new();
        }
        let rows = hits
            .iter()
            .map(|hit| {
                let summary = app
                    .store
                    .active
                    .transcript
                    .rows
                    .iter()
                    .find(|row| row.id.as_ref() == hit.id)
                    .map(|row| {
                        row.text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(110)
                            .collect::<String>()
                    })
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| trf("Match at event {seq}", &[("seq", &hit.seq)]));
                PaletteRow::new(
                    summary,
                    IconName::Search,
                    Pick::HistoryRow(hit.id.clone(), hit.seq),
                )
            })
            .collect();
        vec![(tr("Conversation matches").to_owned(), rows)]
    }
}
