use crate::i18n::{tr, trf};
use crate::{
    protocol::{
        ClientMessage, SkillCatalog, SkillDeep, SkillInfo, SkillOriginKind, SkillPick, SkillUse,
    },
    shell::Desktop,
    theme::CODE_FONT,
};
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, EntityInputHandler, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, Input, InputEvent, InputState, Textarea, TextareaState},
};
use gpui_kit_assets::IconName;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum GroupBy {
    #[default]
    Source,
    Author,
    Theme,
}

#[derive(Clone, Default)]
pub(super) struct SkillLocation {
    group_by: GroupBy,
    folder: Option<String>,
    family: Option<String>,
    detail: Option<String>,
    query: String,
}

pub(super) struct SkillSuggestion {
    pub(super) session: String,
    pub(super) step: usize,
    pub(super) result: Option<Result<Vec<SkillPick>, String>>,
    deep: Option<SkillDeep>,
}

struct SkillsView {
    desktop: WeakEntity<Desktop>,
    session: Option<String>,
    search: Entity<InputState>,
    focus: FocusHandle,
    requested: bool,
    load_started: Instant,
    navigation_depth: Option<usize>,
    navigation_motion: Option<(Instant, f32)>,
    deep_note: Entity<TextareaState>,
    deep_open: bool,
    recent_messages: bool,
    session_summary: bool,
    scroll: ScrollHandle,
    index_confirm: bool,
}

#[derive(IntoElement)]
struct IndexProgress {
    done: f64,
    total: f64,
    palette: crate::theme::Palette,
    lite: bool,
}

impl gpui::RenderOnce for IndexProgress {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let ratio = if self.total > 0. { (self.done / self.total).clamp(0., 1.) as f32 } else { 0. };
        let motion = !self.lite && !cx.reduce_motion() && window.is_visible();
        let state = window.use_keyed_state("index-progress-fill", cx, |_, _| {
            Cell::new((0_f32, ratio, Instant::now()))
        });
        let state = state.read(cx);
        let (mut from, mut target, mut started) = state.get();
        let sample = |from: f32, target: f32, at: Instant| {
            let elapsed = (at.elapsed().as_secs_f32() / 0.3).min(1.);
            from + (target - from) * crate::dock::css_out(elapsed)
        };
        if !motion {
            state.set((ratio, ratio, Instant::now()));
        } else if target != ratio {
            from = sample(from, target, started);
            target = ratio;
            started = Instant::now();
            state.set((from, target, started));
        }
        let fill = if motion { sample(from, target, started) } else { ratio };
        if motion && from != target && started.elapsed() < Duration::from_millis(300) {
            window.request_animation_frame();
        }
        let p = self.palette;
        div().id("skills-index-progress").role(Role::ProgressIndicator)
            .aria_label(tr("Index progress")).aria_numeric_value(self.done)
            .aria_min_numeric_value(0.).aria_max_numeric_value(self.total)
            .aria_value(trf("{at} of {total}", &[("at", &self.done), ("total", &self.total)]))
            .h(px(3.)).mx(px(2.)).mt(px(8.)).mb(px(2.)).rounded(px(2.)).overflow_hidden()
            .bg(p.appearance.color("--track").unwrap_or(p.line))
            .child(div().h_full().w(gpui::relative(fill))
                .bg(p.appearance.color("--coral").unwrap_or(p.accent)))
    }
}

impl Desktop {
    pub(crate) fn open_skills_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.store.current.clone();
        self.panel_ui.skills_catalog = None;
        let requested = self.request(ClientMessage::SkillsLoad {
            session_id: session.clone(),
        });
        let desktop = cx.entity();
        let query = self.panel_ui.skill_location.query.clone();
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("Search skills"))
                .default_value(query)
        });
        let deep_note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr("What are you trying to do?"))
                .auto_grow(3, 3)
        });
        let view = cx.new(|cx: &mut Context<SkillsView>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            cx.observe(&deep_note, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(&search, window, |view, input, event, _, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().trim().to_owned();
                    let _ = view.desktop.update(cx, |app, cx| {
                        if app.panel_ui.skill_location.query != query {
                            app.panel_ui.skill_location.query = query;
                            app.panel_ui.skill_location.detail = None;
                            cx.notify();
                        }
                    });
                }
                InputEvent::PressEnter { .. } => {
                    let _ = view.desktop.update(cx, |app, cx| {
                        let location = &mut app.panel_ui.skill_location;
                        if let Some(catalog) = &app.panel_ui.skills_catalog
                            && !location.query.is_empty()
                            && let Some(skill) = matches(catalog, &location.query).first()
                        {
                            location.detail = Some(skill.key.clone());
                            cx.notify();
                        }
                    });
                }
                _ => {}
            })
            .detach();
            if requested {
                cx.spawn(async |view, cx| {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    let _ = view.update(cx, |_, cx| cx.notify());
                }).detach();
            }
            SkillsView {
                desktop: desktop.downgrade(),
                session,
                search,
                focus: cx.focus_handle(),
                requested,
                load_started: Instant::now(),
                navigation_depth: None,
                navigation_motion: None,
                deep_note,
                deep_open: false,
                recent_messages: true,
                session_summary: true,
                scroll: ScrollHandle::new(),
                index_confirm: false,
            }
        });
        if self.show_composer_skills_library(view.clone().into(), window, cx) {
            let view = view.read(cx);
            let focus = if window.viewport_size().width >= px(720.) {
                view.search.focus_handle(cx)
            } else {
                view.focus.clone()
            };
            focus.focus(window, cx);
        }
    }
}

impl SkillsView {
    fn desktop(&self) -> Entity<Desktop> {
        self.desktop.upgrade().expect("Skills library is owned by the desktop")
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
        let _ = self.desktop.update(cx, |app, cx| {
            app.panel_ui.skill_location.query.clear();
            app.panel_ui.skill_location.detail = None;
            cx.notify();
        });
    }
}

impl Render for SkillsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::display_time::render(window, cx, |window, cx| self.render_content(window, cx))
    }
}

impl SkillsView {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = self.desktop().read(cx);
        let p = app.palette;
        let location = app.panel_ui.skill_location.clone();
        let search_focused = self.search.read(cx).focus_handle(cx).is_focused(window);
        let mut root = div()
            .id("skills-library")
            .role(Role::Region)
            .aria_label(tr("Skills library"))
            .track_focus(&self.focus)
            .size_full()
            .p(px(8.))
            .flex()
            .flex_col()
            .text_size(px(13.))
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "backspace"
                    && view.search.read(cx).focus_handle(cx).is_focused(window)
                    && view.search.read(cx).value().is_empty()
                {
                    let _ = view.desktop.update(cx, |app, cx| {
                        let state = &mut app.panel_ui.skill_location;
                        if state.detail.take().is_none() && state.family.take().is_none() {
                            state.folder = None;
                        }
                        cx.notify();
                    });
                }
            }))
            .capture_action(cx.listener(|view, _: &Escape, window, cx| {
                let search = view.search.read(cx);
                let in_search = search.focus_handle(cx).is_focused(window);
                let has_query = !search.value().is_empty();
                if in_search && view.search.update(cx, |search, cx| {
                    search.marked_text_range(window, cx).is_some()
                }) {
                    return;
                }
                if in_search && has_query {
                    view.clear_search(window, cx);
                } else {
                    let _ = view.desktop.update(cx, |app, cx| {
                        app.dismiss_composer_menu(window, cx);
                    });
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pb(px(8.))
                    .border_b_1()
                    .border_color(p.soft)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(36.))
                            .pl(px(10.))
                            .pr(px(6.))
                            .rounded(px(8.))
                            .bg(p.soft)
                            .border_1()
                            .border_color(if search_focused { p.line2 } else { gpui::transparent_black() })
                            .child(
                                Input::new(&self.search)
                                    .cleanable(true)
                                    .aria_label(tr("Search skills"))
                                    .prefix(gpui_component::Icon::new(IconName::Search))
                                    .h_full()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    ),
            );
        if !self.requested {
            return root.children(self.index_status(app, 0., cx))
                .child(div().p(px(8.)).text_color(p.muted).child(tr("Not connected to the server")));
        }
        if self.session != app.store.current {
            return root;
        }
        let suggestion = app
            .panel_ui
            .skill_suggestion
            .as_ref()
            .filter(|suggestion| Some(&suggestion.session) == self.session.as_ref());
        let busy = suggestion.is_some_and(|suggestion| suggestion.result.is_none());
        root = root.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .pt(px(8.))
                .child(
                    Button::new("suggest-skills").cursor_pointer()
                        .outline()
                        .small()
                        .h(px(30.))
                        .rounded(px(8.))
                        .icon(crate::dock::chrome_icon(IconName::Sparkles).text_color(p.accent_text))
                        .label(
                            if busy
                                && !suggestion.is_some_and(|suggestion| suggestion.deep.is_some())
                            {
                                tr("Suggesting…")
                            } else {
                                tr("Suggest skills")
                            },
                        )
                        .disabled(busy || self.session.is_none())
                        .on_click(cx.listener(|view, _, _, cx| view.suggest(None, cx))),
                )
                .child(
                    Button::new("deep-skills").cursor_pointer()
                        .outline()
                        .small()
                        .h(px(30.))
                        .rounded(px(8.))
                        .icon(gpui_component::Icon::empty()
                            .data(br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M2.5 4h11M2.5 8h6M2.5 12h4"/><circle cx="11.75" cy="10.75" r="2.25"/><path d="m13.4 12.4 1.35 1.35"/></svg>"#)
                            .text_color(p.accent_text))
                        .label(tr("Describe and search deeper"))
                        .selected(self.deep_open)
                        .disabled(self.session.is_none())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.deep_open = !view.deep_open;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(if self.session.is_some() {
                            tr("Reads your draft and this chat")
                        } else {
                            tr("Open a session to get suggestions")
                        }),
                ),
        );
        if self.deep_open {
            let can_search = !busy && !self.deep_note.read(cx).value().trim().is_empty();
            let note_focused = self.deep_note.read(cx).focus_handle(cx).is_focused(window);
            root = root.child(
                div()
                    .py(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .min_h(px(62.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(if note_focused {
                                p.appearance.color("--decor").unwrap_or(p.line2)
                            } else {
                                p.line2
                            })
                            .child(Textarea::new(&self.deep_note).appearance(false).bordered(false)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                Button::new("skill-recent-switch").cursor_pointer()
                                    .ghost()
                                    .small()
                                    .label(tr("Recent messages"))
                                    .selected(self.recent_messages)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.recent_messages = !view.recent_messages;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("skill-summary-switch").cursor_pointer()
                                    .ghost()
                                    .small()
                                    .label(tr("Session summary"))
                                    .selected(self.session_summary)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.session_summary = !view.session_summary;
                                        cx.notify();
                                    })),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("run-deep-skills").cursor_pointer()
                                    .primary()
                                    .small()
                                    .label(tr("Search deeper"))
                                    .disabled(!can_search)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        let note =
                                            view.deep_note.read(cx).value().trim().to_owned();
                                        let deep = SkillDeep {
                                            note,
                                            recent: view.recent_messages,
                                            summary: view.session_summary,
                                        };
                                        view.suggest(Some(deep), cx);
                                    })),
                            ),
                    ),
            );
        }
        let pending = app.panel_ui.skills_catalog.as_ref()
            .map_or(0., |catalog| catalog.authors_pending + catalog.themes_pending);
        let index_status = self.index_status(app, pending, cx);
        let Some(catalog) = app.panel_ui.skills_catalog.clone() else {
            return root.children(index_status).child(div().id("skills-catalog-loading").role(Role::Status)
                .aria_label(tr("Loading skills")).flex_1().min_h_0().overflow_hidden()
                .when(self.load_started.elapsed() >= Duration::from_millis(150), |body| {
                    body.children([112., 86., 132., 104., 121., 91.].into_iter().map(|width| {
                        div().flex().items_center().gap(px(8.)).px(px(8.)).h(px(44.)).flex_none()
                            .child(div().size(px(16.)).rounded(px(4.)).bg(p.soft))
                            .child(div().flex_1().flex().flex_col().gap(px(5.))
                                .child(div().w(px(width)).h(px(10.)).rounded(px(4.)).bg(p.soft))
                                .child(div().w(px(width + 22.)).h(px(8.)).rounded(px(4.)).bg(p.soft)))
                            .child(div().w(px(16.)).h(px(10.)).rounded(px(4.)).bg(p.soft))
                    }))
                }));
        };
        let depth = usize::from(location.folder.is_some())
            + usize::from(location.family.is_some()) + usize::from(location.detail.is_some());
        if let Some(previous) = self.navigation_depth.replace(depth)
            && previous != depth
        {
            self.navigation_motion = Some((Instant::now(), if depth > previous { 12. } else { -12. }));
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        let (offset, opacity) = self.navigation_motion
            .filter(|_| !app.lite_mode() && !cx.reduce_motion() && window.is_visible())
            .map_or((px(0.), 1.), |(at, direction)| {
                let progress = (at.elapsed().as_secs_f32() / 0.16).min(1.);
                if progress < 1. {
                    window.request_animation_frame();
                }
                let eased = crate::dock::css_out(progress);
                (px(direction * (1. - eased)), eased)
            });
        let detail = location
            .detail
            .as_ref()
            .and_then(|key| catalog.skills.iter().find(|skill| &skill.key == key));
        let mut body = div()
            .id("skills-rows")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .gap(px(2.))
            .children(index_status);
        if location.query.is_empty() {
            if let Some(suggestion) = suggestion {
                body = body.child(self.suggestions(suggestion, &catalog, cx));
            }
            if location.folder.is_none() && detail.is_none() {
                body = body.children(self.recents(&catalog, &app.panel_ui.skill_usage, cx));
            }
        }
        if location.query.is_empty() && location.folder.is_none() && detail.is_none() {
            body = body.child(
                div()
                    .flex()
                    .gap(px(3.))
                    .items_center()
                    .px(px(6.))
                    .py(px(4.))
                    .child(div().flex_1().child(tr("All skills")))
                    .child(
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(9.))
                            .bg(p.soft)
                            .border_1()
                            .border_color(p.line)
                            .children(
                                [
                                    (GroupBy::Source, "Source"),
                                    (GroupBy::Author, "Author"),
                                    (GroupBy::Theme, "Theme"),
                                ]
                                .map(|(group, label)| {
                                    Button::new(label).cursor_pointer()
                                        .ghost()
                                        .small()
                                        .accessibility_label(tr(label))
                                        .child(div().text_size(px(13.)).child(tr(label)))
                                        .text_color(if group == location.group_by {
                                            p.ink
                                        } else {
                                            p.muted
                                        })
                                        .rounded(px(7.))
                                        .when(group == location.group_by, |button| {
                                            button
                                                .bg(p.surface)
                                                .border_1()
                                                .border_color(p.line)
                                                .shadow_sm()
                                        })
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            let _ = view.desktop.update(cx, |app, cx| {
                                                app.panel_ui.skill_location.group_by = group;
                                                cx.notify();
                                            });
                                        }))
                                }),
                            ),
                    ),
            );
        }
        if detail.is_some() || location.folder.is_some() {
            let search = self.search.clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .py(px(4.))
                    .text_color(p.muted)
                    .child(
                        Button::new("skills-back").cursor_pointer()
                            .ghost()
                            .small()
                            .icon(IconName::ChevronLeft)
                            .tooltip(tr("Back"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                let _ = view.desktop.update(cx, |app, cx| {
                                    let location = &mut app.panel_ui.skill_location;
                                    if location.detail.take().is_none()
                                        && location.family.take().is_none()
                                    {
                                        app.panel_ui.skill_location.folder = None;
                                    }
                                    cx.notify();
                                });
                            })),
                    )
                    .child(
                        Button::new("skills-all").cursor_pointer()
                            .ghost()
                            .small()
                            .label(tr("All skills"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                search.update(cx, |search, cx| search.set_value("", window, cx));
                                let _ = view.desktop.update(cx, |app, cx| {
                                    let group_by = app.panel_ui.skill_location.group_by;
                                    app.panel_ui.skill_location = SkillLocation {
                                        group_by,
                                        ..SkillLocation::default()
                                    };
                                    cx.notify();
                                });
                            })),
                    )
                    .children(location.folder.as_ref().map(|key| {
                        format!("› {}", folder_label(&catalog, location.group_by, key).0)
                    }))
                    .children(location.family.as_ref().map(|prefix| format!("› {prefix}")))
                    .children(detail.map(|skill| format!("› {}", skill.name))),
            );
        }
        if let Some(skill) = detail {
            return root.child(self.scroll_area(
                body.child(self.detail(skill, &catalog, cx)).relative().left(offset).opacity(opacity),
                p.surface,
            ));
        }
        if !location.query.is_empty() {
            let skills = matches(&catalog, &location.query);
            body = if skills.is_empty() {
                body.child(
                    div()
                        .p(px(8.))
                        .text_color(p.muted)
                        .child(trf("No skill matches “{query}”", &[("query", &location.query)])),
                )
            } else {
                body.child(
                    div()
                        .p(px(8.))
                        .text_color(p.muted)
                        .text_size(px(12.))
                        .child(trf("Results for “{query}”", &[("query", &location.query)])),
                )
                .children(
                    skills
                        .into_iter()
                        .map(|skill| self.skill_row(skill, &catalog, cx)),
                )
            };
        } else if catalog.skills.is_empty() {
            body = body.child(
                div()
                    .p(px(8.))
                    .text_color(p.muted)
                    .child(tr("No skills found in ~/.claude/skills, plugins or ~/.codex/skills")),
            );
        } else if let Some(folder) = &location.folder {
            let mut skills: Vec<_> = catalog
                .skills
                .iter()
                .filter(|skill| {
                    skill.parent.is_none() && group_key(skill, location.group_by) == folder
                })
                .collect();
            skills.sort_by_key(|skill| skill.name.to_lowercase());
            if let Some(prefix) = &location.family {
                body = body.children(
                    skills
                        .into_iter()
                        .filter(|skill| family_prefix(skill) == *prefix)
                        .map(|skill| self.skill_row(skill, &catalog, cx)),
                );
            } else {
                let mut families = BTreeMap::<String, usize>::new();
                for skill in &skills {
                    *families.entry(family_prefix(skill)).or_default() += 1;
                }
                families.retain(|_, count| *count >= 2 && *count < skills.len());
                body = body
                    .children(families.iter().map(|(prefix, &count)| {
                        self.folder_row(prefix.clone(), prefix, None, count, true, cx)
                    }))
                    .children(
                        skills
                            .into_iter()
                            .filter(|skill| !families.contains_key(&family_prefix(skill)))
                            .map(|skill| self.skill_row(skill, &catalog, cx)),
                    );
            }
        } else {
            let mut groups = BTreeMap::<&str, usize>::new();
            for skill in catalog.skills.iter().filter(|skill| skill.parent.is_none()) {
                *groups
                    .entry(group_key(skill, location.group_by))
                    .or_default() += 1;
            }
            let mut folders = if location.group_by == GroupBy::Source {
                catalog
                    .origins
                    .iter()
                    .map(|origin| {
                        (
                            origin.key.as_str(),
                            groups.remove(origin.key.as_str()).unwrap_or_default(),
                        )
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            let mut rest = groups.into_iter().collect::<Vec<_>>();
            match location.group_by {
                GroupBy::Author => rest.sort_by_key(|(name, count)| {
                    (name.is_empty(), std::cmp::Reverse(*count), *name)
                }),
                GroupBy::Theme => rest.sort_by_key(|(name, _)| {
                    (
                        name.is_empty(),
                        SKILL_THEMES.iter().position(|theme| theme == name),
                        *name,
                    )
                }),
                GroupBy::Source => {}
            }
            folders.extend(rest);
            body = body.children(folders.into_iter().map(|(key, count)| {
                let (label, sub) = folder_label(&catalog, location.group_by, key);
                self.folder_row(key.to_owned(), label, sub, count, false, cx)
            }));
            if pending > 0. && !self.index_confirm && app.panel_ui.skills_organize_progress.is_none()
                && app.panel_ui.skills_organize_result.is_none()
            {
                body = body.child(div().flex_none().flex().items_center().gap(px(10.))
                    .mt(px(8.)).pt(px(10.)).pb(px(2.)).px(px(8.)).border_t_1().border_color(p.soft)
                    .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(tr("Index")))
                    .child(Button::new("skills-index-agent").cursor_pointer().ghost().small()
                        .icon(crate::dock::chrome_icon(IconName::Sparkles))
                        .label(tr("Run agent")).accessibility_label(tr("Run the skills indexing agent"))
                        .disabled(!self.can_index(app))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.index_confirm = true;
                            view.scroll.set_offset(gpui::point(px(0.), px(0.)));
                            cx.notify();
                        }))));
            }
        }
        root.child(self.scroll_area(body.relative().left(offset).opacity(opacity), p.surface))
    }
}

impl SkillsView {
    fn can_index(&self, app: &Desktop) -> bool {
        app.can_write() || (self.session.is_none() && app.store.connected() && app.stress.is_none())
    }

    fn start_index(&mut self, pending: f64, cx: &mut Context<Self>) {
        self.index_confirm = false;
        let session_id = self.session.clone();
        let _ = self.desktop.update(cx, |app, cx| {
            if app.store.current != session_id || !self.can_index(app)
                || app.panel_ui.skills_organize_progress.is_some()
            {
                return;
            }
            if app.request(ClientMessage::SkillsOrganize { session_id }) {
                app.panel_ui.skills_organize_progress = Some((0., pending));
                app.panel_ui.skills_organize_result = None;
            } else {
                app.panel_ui.skills_organize_result = Some(Err(tr("Not connected to the server").to_owned()));
            }
            cx.notify();
        });
        cx.notify();
    }

    fn index_status(&self, app: &Desktop, pending: f64, cx: &Context<Self>) -> Option<AnyElement> {
        let p = app.palette;
        let block = div().flex_none().flex().flex_col().my(px(4.)).p(px(8.))
            .rounded(px(10.)).bg(p.soft).text_size(app.text_scale.size(crate::theme::TypeRole::Meta));
        let row = || div().flex().items_center().gap(px(8.));
        let start = |id, label| Button::new(id).cursor_pointer().ghost().small().label(label)
            .disabled(!self.can_index(app)).on_click(cx.listener(move |view, _, _, cx| view.start_index(pending, cx)));
        if let Some((done, total)) = app.panel_ui.skills_organize_progress {
            let done = done.min(total);
            return Some(block.child(row()
                .child(div().id("skills-index-running").role(Role::Status).flex_1()
                    .child(trf("Indexing {done} of {total}…", &[("done", &done), ("total", &total)])))
                .child(Button::new("stop-skills-index").cursor_pointer().ghost().small().label(tr("Stop"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        let _ = view.desktop.update(cx, |app, cx| {
                            if !app.request(ClientMessage::SkillsOrganizeStop) {
                                app.panel_ui.skills_organize_result = Some(Err(tr("Not connected to the server").to_owned()));
                            }
                            app.panel_ui.skills_organize_progress = None;
                            cx.notify();
                        });
                    }))))
                .child(IndexProgress { done, total, palette: p, lite: app.lite_mode() }).into_any_element());
        }
        if let Some(result) = &app.panel_ui.skills_organize_result {
            let dismiss = Button::new("dismiss-skills-index").cursor_pointer().ghost().small()
                .icon(IconName::Close).accessibility_label(tr("Dismiss index result"))
                .on_click(cx.listener(|view, _, _, cx| {
                    let _ = view.desktop.update(cx, |app, cx| {
                        app.panel_ui.skills_organize_result = None;
                        cx.notify();
                    });
                }));
            let message = match result {
                Ok(report) => {
                    let plural = |n: f64| super::github::plural(n as u64, "skill");
                    let mut summary = Vec::new();
                    if report.checked > 0. {
                        summary.push(if report.found > 0. {
                            trf("Found authors for {skills}", &[("skills", &plural(report.found))])
                        } else {
                            trf("No authors named in the {skills} read", &[("skills", &plural(report.checked))])
                        });
                    }
                    if let Some(sorted) = report.sorted.filter(|&n| n > 0.) {
                        summary.push(trf("Sorted {skills} by theme", &[("skills", &plural(sorted))]));
                    }
                    if summary.is_empty() { tr("Nothing left to index").into() } else { summary.join(" · ") }
                }
                Err(error) => error.clone(),
            };
            return Some(block.child(row()
                .child(div().id("skills-index-result").flex_1().min_w_0()
                    .role(if result.is_err() { Role::Alert } else { Role::Status })
                    .when(result.is_err(), |text| text.text_color(p.red)).child(message))
                .when(result.is_err(), |row| row.child(start("retry-skills-index", tr("Try again"))))
                .child(dismiss)).into_any_element());
        }
        self.index_confirm.then(|| block.child(row()
            .child(div().flex_1().child(tr("Index skills with an agent?")))
            .child(Button::new("cancel-skills-index").cursor_pointer().ghost().small().label(tr("Cancel"))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.index_confirm = false;
                    cx.notify();
                })))
            .child(start("start-skills-index", tr("Index")))).into_any_element())
    }

    // Web .sk-scroll shows a soft cut at the bottom edge while more rows remain.
    fn scroll_area(&self, body: gpui::Stateful<gpui::Div>, surface: gpui::Hsla) -> gpui::Div {
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(body)
            .child(crate::dock::menu_bottom_fade(self.scroll.clone(), surface, 28.))
    }

    fn suggest(&mut self, deep: Option<SkillDeep>, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let _ = self.desktop.update(cx, |app, cx| {
            if !app.is_selected(&session)
                || app
                    .panel_ui
                    .skill_suggestion
                    .as_ref()
                    .is_some_and(|state| state.session == session && state.result.is_none())
            {
                return;
            }
            let draft = app.composer.read(cx).value().to_string();
            let started = app.request(ClientMessage::SkillsSuggest {
                session_id: session.clone(),
                draft,
                deep: deep.clone(),
            });
            app.panel_ui.skill_suggestion = Some(SkillSuggestion {
                session,
                step: 0,
                deep,
                result: (!started).then(|| Err(tr("Not connected to the server").to_owned())),
            });
            cx.notify();
        });
    }

    fn suggestions(
        &self,
        suggestion: &SkillSuggestion,
        catalog: &SkillCatalog,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.desktop().read(cx).palette;
        let title = if suggestion.deep.is_some() {
            tr("Best fits for what you described")
        } else {
            tr("Suggested for this chat")
        };
        let running = suggestion.result.is_none();
        let block = div()
            .flex()
            .flex_col()
            .p(px(6.))
            .border_b_1()
            .border_color(p.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(title),
                    )
                    .child(
                        Button::new("dismiss-skill-suggestions").cursor_pointer()
                            .ghost()
                            .small()
                            .label(if running { tr("Stop") } else { tr("Dismiss") })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let _ = view.desktop.update(cx, |app, cx| {
                                    if running {
                                        app.request(ClientMessage::SkillsSuggestStop);
                                    }
                                    app.panel_ui.skill_suggestion = None;
                                    cx.notify();
                                });
                            })),
                    ),
            );
        match &suggestion.result {
            None if suggestion.deep.is_some() => block.children(
                [
                    tr("Reading this chat").to_owned(),
                    trf("Shortlisting from {n} skills", &[("n", &catalog.skills.len())]),
                    tr("Opening the best candidates").to_owned(),
                    tr("Ranking the best fits").to_owned(),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, stage)| {
                    div().p(px(4.)).text_color(p.muted).child(format!(
                        "{} {stage}",
                        if index < suggestion.step {
                            "✓"
                        } else if index == suggestion.step {
                            "…"
                        } else {
                            "·"
                        }
                    ))
                }),
            ),
            None => block.child(div().p(px(4.)).text_color(p.muted).child(tr("Suggesting…"))),
            Some(Err(error)) => {
                let deep = suggestion.deep.clone();
                block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().text_color(p.red).child(error.clone()))
                        .child(
                            Button::new("retry-skill-suggestions").cursor_pointer()
                                .ghost()
                                .small()
                                .label(tr("Try again"))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.suggest(deep.clone(), cx)
                                })),
                        ),
                )
            }
            Some(Ok(picks)) => {
                let picks: Vec<_> = picks
                    .iter()
                    .filter_map(|pick| {
                        catalog
                            .skills
                            .iter()
                            .find(|skill| skill.key == pick.key)
                            .map(|skill| (skill, &pick.why))
                    })
                    .collect();
                let used = suggestion.deep.as_ref().map(|deep| {
                    let mut parts = vec![tr("your note")];
                    if deep.recent {
                        parts.push(tr("recent messages"));
                    }
                    if deep.summary {
                        parts.push(tr("session summary"));
                    }
                    trf("Used: {parts}", &[("parts", &parts.join(" · "))])
                });
                block
                    .children(used.map(|used| div().p(px(4.)).text_color(p.muted).child(used)))
                    .when(picks.is_empty(), |block| {
                        block.child(div().p(px(4.)).text_color(p.muted).child(
                            if suggestion.deep.is_some() {
                                tr("No skill fits what you described.")
                            } else {
                                tr("No skill stands out for this chat.")
                            },
                        ))
                    })
                    .children(picks.into_iter().map(|(skill, why)| {
                        div().child(self.skill_row(skill, catalog, cx)).child(
                            div()
                                .px(px(8.))
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(why.clone()),
                        )
                    }))
            }
        }
        .into_any_element()
    }

    fn recents(
        &self,
        catalog: &SkillCatalog,
        usage: &[SkillUse],
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.desktop().read(cx).palette;
        let mut seen = BTreeSet::new();
        let recent = usage
            .iter()
            .filter_map(|entry| {
                let skill = recent_skill(catalog, entry)?;
                seen.insert(&skill.key).then_some((entry, skill))
            })
            .take(5)
            .collect::<Vec<_>>();
        if recent.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .pb(px(4.))
                .border_b_1()
                .border_color(p.line)
                .child(
                    div()
                        .px(px(8.))
                        .min_h(px(28.))
                        .pt(px(6.))
                        .pb(px(2.))
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(tr("Recent")),
                )
                .children(recent.into_iter().map(|(entry, skill)| {
                    let remove = usage
                        .iter()
                        .filter(|entry| {
                            recent_skill(catalog, entry).is_some_and(|s| s.key == skill.key)
                        })
                        .map(|entry| entry.id.clone())
                        .collect::<Vec<_>>();
                    let key = skill.key.clone();
                    div()
                        .id(format!("skill-recent-group-{}", entry.id))
                        .group("skill-recent-group")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("skill-recent-{key}")))
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(8.))
                                .px(px(8.))
                                .h(px(53.))
                                .rounded(px(7.))
                                .role(Role::Button)
                                .aria_label(skill.name.clone())
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .hover(|row| row.bg(p.soft))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().child(skill.name.clone()))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.))
                                                .text_color(p.muted)
                                                .child(if skill.desc.is_empty() {
                                                    tr("No description").to_owned()
                                                } else {
                                                    skill
                                                        .desc
                                                        .lines()
                                                        .next()
                                                        .unwrap_or_default()
                                                        .to_owned()
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .child(relative_time(entry.last)),
                                )
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let _ = view.desktop.update(cx, |app, cx| {
                                        app.panel_ui.skill_location.detail = Some(key.clone());
                                        cx.notify();
                                    });
                                })),
                        )
                        .child(
                            div()
                                .id(format!("skill-recent-remove-{}", entry.id))
                                .role(Role::Button)
                                .aria_label(trf("Remove {name} from Recent", &[("name", &skill.name)]))
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .size(px(24.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .text_color(p.muted)
                                .opacity(0.)
                                .group_hover("skill-recent-group", |row| row.opacity(1.))
                                .focus_visible(|row| row.opacity(1.).bg(p.soft))
                                .hover(|row| row.bg(p.soft))
                                .child(crate::dock::chrome_icon(IconName::Close).size(px(13.)))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let _ = view.desktop.update(cx, |app, cx| {
                                        for id in &remove {
                                            if app.request(ClientMessage::SkillsForget {
                                                id: id.clone(),
                                            }) {
                                                app.panel_ui
                                                    .skill_usage
                                                    .retain(|entry| &entry.id != id);
                                            }
                                        }
                                        cx.notify();
                                    });
                                })),
                        )
                }))
                .into_any_element(),
        )
    }

    fn folder_row(
        &self,
        key: String,
        label: &str,
        sub: Option<&str>,
        count: usize,
        family: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.desktop().read(cx).palette;
        div()
            .id(gpui::SharedString::from(format!("skill-folder-{key}")))
            .role(Role::Button)
            .aria_label(trf("{label}, {count} skills", &[("label", &label), ("count", &count)]))
            .focusable()
            .tab_stop(true)
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .hover(|row| row.bg(p.hover))
            .cursor_pointer()
            .child(
                gpui_component::Icon::new(IconName::Folder)
                    .size(px(16.))
                    .text_color(p.muted),
            )
            .child(
                div()
                    .flex_1()
                    .child(label.to_owned())
                    .children(sub.map(|sub| {
                        div()
                            .text_color(p.muted)
                            .text_size(px(12.))
                            .child(sub.to_owned())
                    })),
            )
            .child(div().text_color(p.muted).child(count.to_string()))
            .child(gpui_component::Icon::new(IconName::ChevronRight).size(px(14.)))
            .on_click(cx.listener(move |view, _, _, cx| {
                let _ = view.desktop.update(cx, |app, cx| {
                    if family {
                        app.panel_ui.skill_location.family = Some(key.clone());
                    } else {
                        app.panel_ui.skill_location.folder = Some(key.clone());
                    }
                    cx.notify();
                });
            }))
            .into_any_element()
    }

    fn skill_row(
        &self,
        skill: &SkillInfo,
        catalog: &SkillCatalog,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.desktop().read(cx).palette;
        let key = skill.key.clone();
        let subskills = catalog
            .skills
            .iter()
            .filter(|candidate| candidate.parent.as_ref() == Some(&key))
            .count();
        div()
            .id(gpui::SharedString::from(key.clone()))
            .role(Role::Button)
            .aria_label(skill.name.clone())
            .focusable()
            .tab_stop(true)
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(7.))
            .rounded(px(8.))
            .hover(|row| row.bg(p.hover))
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(skill.name.clone()),
                    )
                    .when(!skill.desc.is_empty(), |label| {
                        label.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .truncate()
                                .child(skill.desc.clone()),
                        )
                    }),
            )
            .when(subskills > 0, |row| {
                row.child(div().text_color(p.muted).child(subskills.to_string()))
            })
            .child(gpui_component::Icon::new(IconName::ChevronRight).size(px(14.)))
            .on_click(cx.listener(move |view, _, _, cx| {
                let _ = view.desktop.update(cx, |app, cx| {
                    app.panel_ui.skill_location.detail = Some(key.clone());
                    cx.notify();
                });
            }))
            .into_any_element()
    }

    fn detail(
        &self,
        skill: &SkillInfo,
        catalog: &Arc<SkillCatalog>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = self.desktop().read(cx);
        let p = app.palette;
        let skill_name = skill.name.clone();
        let skill_path = skill.path.clone();
        let path = skill.path.clone();
        let origin = catalog
            .origins
            .iter()
            .find(|origin| origin.key == skill.origin);
        let source = origin.map_or(skill.origin.as_str(), |item| item.label.as_str());
        let parent = skill
            .parent
            .as_ref()
            .and_then(|key| catalog.skills.iter().find(|parent| &parent.key == key));
        let source = parent.map_or_else(
            || source.to_owned(),
            |parent| trf("{source} · inside {parent}", &[("source", &source), ("parent", &parent.name)]),
        );
        let author = format!(
            "{}{}",
            skill.author.as_deref().unwrap_or(tr("Unknown author")),
            if skill.author_inferred.is_some() {
                tr(" · inferred")
            } else {
                ""
            }
        );
        let field = |label, value: String| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(70.))
                        .flex_none()
                        .text_color(p.muted)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(value))
        };
        let children = catalog
            .skills
            .iter()
            .filter(|candidate| candidate.parent.as_ref() == Some(&skill.key))
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(17.))
                            .child(skill.name.clone()),
                    )
                    .child(
                        Button::new("skill-attach").cursor_pointer()
                            .primary()
                            .small()
                            .label(tr("Add to message"))
                            .disabled(app.store.selected().is_none())
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let _ = view.desktop.update(cx, |app, cx| {
                                    app.dismiss_composer_overlay(cx);
                                    app.add_composer_skill(
                                        skill_name.clone(),
                                        skill_path.clone(),
                                        window,
                                        cx,
                                    );
                                    app.focus_composer(window, cx);
                                });
                            })),
                    ),
            )
            .child(div().text_color(p.muted).child(if skill.desc.is_empty() {
                tr("This skill has no description.").to_owned()
            } else {
                skill.desc.clone()
            }))
            .child(field(tr("From"), source))
            .child(field(tr("Author"), author))
            .children(
                skill
                    .theme
                    .as_ref()
                    .map(|theme| field(tr("Theme"), theme.clone())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(70.))
                            .flex_none()
                            .text_color(p.muted)
                            .child(tr("File")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_family(CODE_FONT)
                            .child(path.clone()),
                    )
                    .child(
                        Button::new("copy-skill-path").cursor_pointer()
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .accessibility_label(tr("Copy skill file path"))
                            .tooltip(tr("Copy path"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
                            }),
                    ),
            )
            .children(
                skill
                    .cmd
                    .as_ref()
                    .map(|command| field(tr("Command"), format!("/{command}"))),
            )
            .children(
                skill
                    .link
                    .as_ref()
                    .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                    .map(|url| {
                        let url = url.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w(px(70.))
                                    .flex_none()
                                    .text_color(p.muted)
                                    .child(tr("Source")),
                            )
                            .child(
                                Button::new("skill-source").cursor_pointer()
                                    .link()
                                    .small()
                                    .label(url.clone())
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                    }),
            )
            .when(!children.is_empty(), |detail| {
                detail
                    .child(div().font_weight(FontWeight::MEDIUM).child(tr("Sub-skills")))
                    .children(
                        children
                            .into_iter()
                            .map(|skill| self.skill_row(skill, catalog, cx)),
                    )
            })
            .into_any_element()
    }
}

const SKILL_THEMES: &[&str] = &[
    "Animation & motion",
    "UI & design",
    "Frontend & mobile",
    "Video & media",
    "Illustration & 3D",
    "Writing & voice",
    "Review & verify",
    "Planning & workflow",
    "APIs & integrations",
    "Auth",
    "Docs & office files",
    "Browser & automation",
    "Other",
];

fn group_key(skill: &SkillInfo, group: GroupBy) -> &str {
    match group {
        GroupBy::Author => skill.author.as_deref().unwrap_or_default(),
        GroupBy::Theme => skill.theme.as_deref().unwrap_or_default(),
        GroupBy::Source => &skill.origin,
    }
}

fn folder_label<'a>(
    catalog: &'a SkillCatalog,
    group: GroupBy,
    key: &'a str,
) -> (&'a str, Option<&'a str>) {
    match group {
        GroupBy::Author if key.is_empty() => (
            tr("Unknown author"),
            (catalog.authors_pending > 0.).then_some(tr("Organize can look for more")),
        ),
        GroupBy::Theme if key.is_empty() => {
            (tr("Not sorted yet"), Some(tr("Organize sorts them by theme")))
        }
        GroupBy::Theme => (SKILL_THEMES.iter().find(|&&theme| theme == key).map_or(key, |theme| tr(theme)), None),
        GroupBy::Source => catalog
            .origins
            .iter()
            .find(|origin| origin.key == key)
            .map_or((key, None), |origin| {
                let sub = match origin.kind {
                    SkillOriginKind::User => Some("~/.claude/skills"),
                    SkillOriginKind::Project => Some(tr(".claude/skills in this folder")),
                    SkillOriginKind::Plugin => Some(tr("Claude Code plugin")),
                    SkillOriginKind::Synced => Some(tr("Synced from claude.ai")),
                    SkillOriginKind::Codex => Some("~/.codex/skills"),
                    SkillOriginKind::CodexPlugin => Some(tr("Codex plugin")),
                    _ => None,
                };
                (origin.label.as_str(), sub)
            }),
        _ => (key, None),
    }
}

fn family_prefix(skill: &SkillInfo) -> String {
    skill
        .name
        .split(['-', '_', ':'])
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

fn recent_skill<'a>(catalog: &'a SkillCatalog, entry: &SkillUse) -> Option<&'a SkillInfo> {
    if let Some(path) = &entry.path
        && let Some(skill) = catalog.skills.iter().find(|skill| &skill.path == path)
    {
        return Some(skill);
    }
    let mut matches = catalog
        .skills
        .iter()
        .filter(|skill| skill.name == entry.name || skill.cmd.as_ref() == Some(&entry.name));
    let skill = matches.next()?;
    matches.next().is_none().then_some(skill)
}

fn relative_time(at: f64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.;
    let minutes = ((now - at).max(0.) / 60_000.).round() as u64;
    let hours = (minutes + 30) / 60;
    let days = (hours + 12) / 24;
    let next_minute = if minutes < 60 {
        minutes + 1
    } else if hours < 24 {
        (hours + 1) * 60 - 30
    } else {
        let next_day = match days {
            0..=6 => days + 1,
            7..=13 => 14,
            _ => ((days + 3) / 7 + 1) * 7 - 3,
        };
        ((next_day * 24 - 12) * 60) - 30
    };
    crate::display_time::change_at(at + (next_minute as f64 - 0.5) * 60_000.);
    match (minutes, hours, days) {
        (0, _, _) => tr("just now").to_owned(),
        (1..=59, _, _) => trf("{n}m ago", &[("n", &minutes)]),
        (_, 1..=23, _) => trf("{n}h ago", &[("n", &hours)]),
        (_, _, 1) => tr("yesterday").to_owned(),
        (_, _, 2..=6) => trf("{n} days ago", &[("n", &days)]),
        (_, _, 7..=13) => tr("last week").to_owned(),
        _ => trf("{n} weeks ago", &[("n", &((days + 3) / 7))]),
    }
}

fn matches<'a>(catalog: &'a SkillCatalog, query: &str) -> Vec<&'a SkillInfo> {
    let query = query.to_lowercase();
    let words = query.split_whitespace().collect::<Vec<_>>();
    let Some(first) = words.first() else {
        return Vec::new();
    };
    let mut ranked = catalog
        .skills
        .iter()
        .filter_map(|skill| {
            let name = skill.name.to_lowercase();
            let haystack = format!(
                "{} {} {} {}",
                name,
                skill.key,
                skill.author.as_deref().unwrap_or(""),
                skill.desc
            )
            .to_lowercase();
            if !words.iter().all(|word| haystack.contains(word)) {
                return None;
            }
            let rank = if name == query {
                0
            } else if name.starts_with(first) {
                1
            } else if words.iter().all(|word| name.contains(word)) {
                2
            } else {
                3
            };
            Some((rank, name, skill))
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    ranked.into_iter().map(|(_, _, skill)| skill).collect()
}
