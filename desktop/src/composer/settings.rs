use crate::i18n::{tr, trf};
use super::pickers::Picker;
use crate::{
    protocol::{ClientMessage, CodexSpeed, Effort, Mode, Provider, ServerMessage},
    shell::Desktop,
    theme::{CODE_FONT, TypeRole},
};
use gpui::{
    AnyElement, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div,
    point, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputState},
};
use std::{cell::Cell, collections::BTreeMap, time::{Duration, Instant}};

#[derive(Clone, Copy)]
struct EffortFill {
    from: gpui::Hsla,
    to: gpui::Hsla,
    started: Instant,
}

impl EffortFill {
    fn sample(self, now: Instant) -> gpui::Hsla {
        let progress = (now.duration_since(self.started).as_secs_f32() / 0.12).min(1.);
        self.from.blend(self.to.opacity(crate::dock::css_ease(progress)))
    }
}

#[derive(Clone, Copy)]
pub(super) struct RowHighlight {
    index: usize,
    from: gpui::Bounds<gpui::Pixels>,
    target: gpui::Bounds<gpui::Pixels>,
    started: Instant,
}

impl RowHighlight {
    fn sample(self, now: Instant) -> gpui::Bounds<gpui::Pixels> {
        let t = (now.duration_since(self.started).as_secs_f32() / 0.2).min(1.);
        let t = crate::theme::bezier(crate::theme::OUT, t);
        gpui::Bounds::new(
            self.from.origin + (self.target.origin - self.from.origin) * t,
            gpui::size(
                self.from.size.width + (self.target.size.width - self.from.size.width) * t,
                self.from.size.height + (self.target.size.height - self.from.size.height) * t,
            ),
        )
    }
}

// Stroked icon from one SVG path, like the web's inline icons.
pub(super) fn menu_icon(view_box: u8, path: &str, stroke: f32) -> Icon {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {view_box} {view_box}"><path d="{path}" fill="none" stroke="currentColor" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    Icon::empty().data(svg.as_bytes())
}

pub(super) const MODES: [(Mode, &str, &str); 5] = [
    (Mode::Default, "Ask", "Asks before edits and commands"),
    (
        Mode::AcceptEdits,
        "Accept edits",
        "Edits go through, commands ask",
    ),
    (Mode::Plan, "Plan", "Reads and plans, changes nothing"),
    (Mode::Auto, "Auto", "A classifier decides each call"),
    (
        Mode::BypassPermissions,
        "Bypass",
        "Runs everything without asking",
    ),
];

pub(crate) const PROVIDERS: [(Provider, &str); 3] = [
    (Provider::Claude, "Claude"),
    (Provider::Codex, "Codex"),
    (Provider::Opencode, "OpenCode"),
];

const EFFORTS: [Effort; 6] = [
    Effort::Low,
    Effort::Medium,
    Effort::High,
    Effort::Xhigh,
    Effort::Max,
    Effort::Ultra,
];

pub(crate) fn label_model(id: &str) -> String {
    match id {
        "opus" | "claude-opus-5-5" => "Opus 5.5",
        "sonnet" | "claude-sonnet-5-5" => "Sonnet 5.5",
        "haiku" | "claude-haiku-5-5" => "Haiku 5.5",
        "fable" | "claude-fable-5-2" => "Fable 5.2",
        "opencode:" => "Provider default",
        _ => id,
    }
    .into()
}

pub(super) fn effort_name(effort: &Effort) -> &str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
        Effort::Ultra => "ultra",
        Effort::Unknown(name) => name,
    }
}

fn catalog_efforts(efforts: &[String]) -> Vec<Effort> {
    EFFORTS
        .iter()
        .filter(|e| efforts.iter().any(|v| v == effort_name(e)))
        .cloned()
        .collect()
}

#[derive(Clone)]
pub(crate) struct Model {
    pub(crate) id: String,
    alias: Option<String>,
    pub(crate) name: String,
    description: String,
    efforts: Vec<Effort>,
    preferred: Effort,
    fast: bool,
}

impl Model {
    pub(crate) fn matches(&self, id: &str) -> bool {
        self.id == id || self.alias.as_deref() == Some(id)
    }

    pub(crate) fn compatible_effort(&self, effort: &Effort) -> Effort {
        if self.efforts.contains(effort) {
            effort.clone()
        } else if *effort == Effort::Ultra && self.efforts.contains(&Effort::Max) {
            Effort::Max
        } else {
            self.preferred.clone()
        }
    }
}

struct Catalog {
    models: Vec<Model>,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct SettingsPicker {
    catalogs: BTreeMap<Provider, Catalog>,
    viewing: Option<Provider>,
    model_scroll: gpui::ScrollHandle,
    effort_preview: Option<usize>,
    effort_fill: [Cell<Option<EffortFill>>; EFFORTS.len()],
    // Codex agent Fast support for the current session: (installed, available).
    agent_fast: Option<(bool, bool)>,
    pending: BTreeMap<String, PendingSettings>,
}

#[derive(Default)]
struct PendingSettings {
    mode: Option<(String, Mode)>,
    model: Option<(String, String, Effort)>,
}

impl SettingsPicker {
    pub(super) fn observe(&mut self, message: &ServerMessage) {
        let (provider, models, error) = match message {
            ServerMessage::CodexAgentFast {
                session_id: Some(_),
                installed,
                available,
            } => {
                self.agent_fast = Some((*installed, *available));
                return;
            }
            ServerMessage::ClaudeModels { models, error } => (
                Provider::Claude,
                models
                    .iter()
                    .map(|m| Model {
                        id: m.id.clone(),
                        alias: Some(m.alias.clone()),
                        name: m.name.clone(),
                        description: m.description.clone(),
                        efforts: m.efforts.clone(),
                        fast: false,
                        preferred: if m.efforts.contains(&Effort::High) {
                            Effort::High
                        } else {
                            m.efforts.first().cloned().unwrap_or(Effort::High)
                        },
                    })
                    .collect(),
                error,
            ),
            ServerMessage::CodexModels { models, error } => (
                Provider::Codex,
                models
                    .iter()
                    .map(|m| {
                        let efforts = catalog_efforts(&m.efforts);
                        let preferred = efforts
                            .iter()
                            .find(|e| effort_name(e) == m.default_effort)
                            .or(efforts.first())
                            .cloned()
                            .unwrap_or(Effort::Medium);
                        Model {
                            id: m.id.clone(),
                            name: m.name.clone(),
                            description: m.description.clone(),
                            alias: Some(m.model.clone()),
                            fast: m.service_tiers.as_ref().is_some_and(|tiers| {
                                tiers.iter().any(|tier| tier.id == "priority")
                            }),
                            efforts,
                            preferred,
                        }
                    })
                    .collect(),
                error,
            ),
            ServerMessage::OpencodeModels { models, error } => (
                Provider::Opencode,
                std::iter::once(Model {
                    id: "opencode:".into(),
                    name: "Provider default".into(),
                    description: "The model OpenCode picks".into(),
                    alias: None,
                    efforts: Vec::new(),
                    preferred: Effort::High,
                    fast: false,
                })
                .chain(models.iter().map(|m| {
                    let efforts = catalog_efforts(&m.efforts);
                    let preferred = efforts
                        .iter()
                        .find(|e| Some(effort_name(e)) == m.default_effort.as_deref())
                        .or(efforts.first())
                        .cloned()
                        .unwrap_or(Effort::High);
                    Model {
                        id: m.id.clone(),
                        name: m.name.clone(),
                        description: m.provider_name.clone(),
                        fast: false,
                        alias: None,
                        efforts,
                        preferred,
                    }
                }))
                .collect(),
                error,
            ),
            _ => return,
        };
        self.catalogs.insert(
            provider,
            Catalog {
                models,
                error: error.clone(),
            },
        );
    }

    fn model(&self, provider: &Provider, id: &str) -> Option<&Model> {
        self.catalogs
            .get(provider)?
            .models
            .iter()
            .find(|model| model.matches(id))
    }

    fn visible_models(&self, provider: &Provider, query: &str) -> impl Iterator<Item = &Model> {
        let query = query.trim().to_lowercase();
        self.catalogs.get(provider).into_iter().flat_map(|catalog| &catalog.models)
            .filter(move |model| {
                query.is_empty()
                    || model.name.to_lowercase().contains(&query)
                    || model.id.to_lowercase().contains(&query)
            })
    }
}

impl Desktop {
    pub(crate) fn open_composer_model_picker(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_write() {
            self.toggle_composer_picker(Picker::Model, window, cx);
        }
    }

    pub(super) fn load_composer_models(&mut self, provider: Provider) {
        self.composer_ui.settings.viewing = Some(provider.clone());
        self.reset_composer_model_cursor();
        self.load_model_catalog(provider);
    }

    pub(crate) fn load_model_catalog(&mut self, provider: Provider) {
        if self
            .composer_ui
            .settings
            .catalogs
            .get(&provider)
            .is_some_and(|c| c.error.is_none())
        {
            return;
        }
        let message = match provider {
            Provider::Claude => ClientMessage::ClaudeModels { account_id: None },
            Provider::Codex => ClientMessage::CodexModels,
            Provider::Opencode => ClientMessage::OpencodeModels,
            Provider::Unknown(_) => return,
        };
        self.request(message);
    }

    pub(super) fn reset_composer_model_cursor(&mut self) {
        self.composer_ui.settings.model_scroll.set_offset(point(px(0.), px(0.)));
        self.composer_ui.settings.effort_preview = None;
        for fill in &self.composer_ui.settings.effort_fill {
            fill.set(None);
        }
        let picker = &mut self.composer_ui.picker;
        picker.nav = false;
        picker.hovered = None;
        picker.row_highlight.set(None);
        picker.picked = None;
    }

    pub(super) fn scroll_composer_model(&self, index: usize) {
        self.composer_ui.settings.model_scroll.scroll_to_item(index + 2);
    }

    pub(super) fn set_composer_mode(&mut self, mode: Mode) {
        if let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) {
            let req = format!("composer-{}", rand::random::<u64>());
            if self.request(ClientMessage::SetMode {
                session_id: session_id.clone(),
                mode: mode.clone(),
                req: Some(req.clone()),
            }) {
                self.composer_ui.settings.pending.entry(session_id).or_default().mode = Some((req, mode));
            }
        }
    }

    fn set_composer_model(&mut self, model: String, effort: Effort) {
        if let Some(session_id) = self.store.current.clone().filter(|_| self.can_write()) {
            let req = format!("composer-{}", rand::random::<u64>());
            if self.request(ClientMessage::SetModel {
                session_id: session_id.clone(),
                model: model.clone(),
                effort: effort.clone(),
                speed: None,
                req: Some(req.clone()),
            }) {
                self.composer_ui.settings.pending.entry(session_id).or_default().model = Some((req, model, effort));
            }
        }
    }

    pub(super) fn observe_composer_settings(&mut self, message: &ServerMessage) {
        self.composer_ui.settings.observe(message);
        let pending = &mut self.composer_ui.settings.pending;
        match message {
            ServerMessage::SettingsResult { session_id, req, settings, .. } => {
                let Some(change) = pending.get_mut(session_id) else { return };
                let mode = change.mode.as_ref().is_some_and(|(id, _)| id == req);
                let model = change.model.as_ref().is_some_and(|(id, ..)| id == req);
                if let Some(session) = self.store.roster.iter_mut().find(|session| session.id == *session_id) {
                    if mode {
                        session.mode.clone_from(&settings.mode);
                    }
                    if model {
                        session.model.clone_from(&settings.model);
                        session.effort.clone_from(&settings.effort);
                    }
                }
                if mode { change.mode = None; }
                if model { change.model = None; }
                if change.mode.is_none() && change.model.is_none() {
                    pending.remove(session_id);
                }
            }
            ServerMessage::Sessions { open, .. } => {
                pending.retain(|id, _| open.iter().any(|session| session.id == *id));
            }
            _ => {}
        }
    }

    pub(super) fn displayed_composer_mode(&self) -> Option<(&Mode, bool)> {
        let session = self.store.selected()?;
        Some(self.composer_ui.settings.pending.get(&session.id)
            .and_then(|pending| pending.mode.as_ref())
            .map_or((&session.mode, false), |(_, mode)| (mode, true)))
    }

    pub(super) fn displayed_composer_model(&self) -> Option<(&str, &Effort, bool)> {
        let session = self.store.selected()?;
        Some(self.composer_ui.settings.pending.get(&session.id)
            .and_then(|pending| pending.model.as_ref())
            .map_or((&session.model, &session.effort, false), |(_, model, effort)| (model, effort, true)))
    }

    fn select_composer_model(&mut self, model: &Model) {
        let Some((_, effort, _)) = self.displayed_composer_model() else {
            return;
        };
        let effort = model.compatible_effort(effort);
        self.set_composer_model(model.id.clone(), effort);
    }

    pub(super) fn composer_model_command(&mut self, query: &str) {
        let Some(session) = self.store.selected() else {
            return;
        };
        let model = self
            .composer_ui
            .settings
            .catalogs
            .get(&session.provider)
            .and_then(|catalog| {
                catalog
                    .models
                    .iter()
                    .find(|m| m.matches(query))
                    .or_else(|| {
                        catalog
                            .models
                            .iter()
                            .find(|m| m.name.to_lowercase().contains(query))
                    })
            })
            .cloned();
        if let Some(model) = model {
            self.select_composer_model(&model);
        } else {
            self.store.notice = Some(
                tr("No loaded model matches that name. Open the model menu to see available models.")
                    .into(),
            );
        }
    }

    pub(super) fn composer_effort_command(&mut self, query: &str) {
        let Some((model, _, _)) = self.displayed_composer_model() else {
            return;
        };
        if let Some(effort) = self
            .composer_efforts()
            .iter()
            .find(|e| effort_name(e) == query)
        {
            self.set_composer_model(model.to_owned(), effort.clone());
        } else {
            self.store.notice = Some(tr("That effort is unavailable for this model").into());
        }
    }

    fn composer_efforts(&self) -> &[Effort] {
        let Some(session) = self.store.selected() else {
            return &[];
        };
        self.model_efforts(&session.provider, self.displayed_composer_model().map_or(&session.model, |(model, _, _)| model))
    }

    pub(crate) fn model_efforts(&self, provider: &Provider, model: &str) -> &[Effort] {
        self.composer_ui
            .settings
            .model(provider, model)
            .map(|m| m.efforts.as_slice())
            .unwrap_or(match provider {
                Provider::Claude => &EFFORTS[..5],
                Provider::Codex => &EFFORTS,
                _ => &[],
            })
    }

    pub(super) fn composer_settings_controls(
        &self,
        compact: bool,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(session) = self.store.selected() else {
            return Vec::new();
        };
        let (current_model, current_effort, model_pending) = self.displayed_composer_model()
            .unwrap_or((&session.model, &session.effort, false));
        let (current_mode, mode_pending) = self.displayed_composer_mode().unwrap_or((&session.mode, false));
        let picker = &self.composer_ui.settings;
        let name = picker
            .model(&session.provider, current_model)
            .or_else(|| picker.viewing.as_ref().and_then(|provider| picker.model(provider, current_model)))
            .map(|m| m.name.clone())
            .unwrap_or_else(|| label_model(current_model));
        let (mode, desc) = MODES
            .iter()
            .find(|(value, _, _)| value == current_mode)
            .map_or(("Mode", ""), |(_, label, desc)| (*label, tr(desc)));
        // The key stays English for the Accept edits check; every place the user reads gets the translation.
        let mode_name = tr(mode);
        let advisor = session.provider == Provider::Claude && session.advisor == Some(true);
        let effort = effort_name(current_effort);
        let model_open = self.composer_ui.picker.opened_by(Picker::Model);
        let model = Button::new("composer-model").cursor_pointer()
            .track_focus(&self.composer_triggers.model)
            .small()
            .ghost()
            .h(px(28.))
            .when(model_open, |button| button.bg(self.palette.soft))
            .accessibility_label(trf(
                if advisor { "Model and effort, {name}, {effort}, Fable advisor on" }
                else { "Model and effort, {name}, {effort}" },
                &[("name", &name), ("effort", &effort)],
            ))
            .tooltip(tr("Model and effort"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
                    .text_color(self.palette.faint)
                    .child(div().max_w(px(125.)).truncate().when(model_pending, |label| label.opacity(0.55)).child(name))
                    .children((!compact).then(|| format!("· {effort}")))
                    .children(advisor.then(|| {
                        div()
                            .px(px(7.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(self
                                .palette
                                .appearance
                                .color("--coral-wash")
                                .unwrap_or(self.palette.selection))
                            .text_color(self.palette.accent_text)
                            .text_size(px(11.))
                            .child("+ Fable")
                    }))
                    .children((!compact && !narrow).then(|| {
                        crate::dock::path_icon(12, "M3 4.5 6 7.5l3-3").size(px(12.))
                    })),
            )
            .disabled(!self.can_write())
            .on_click(cx.listener(|app, _, window, cx| {
                app.toggle_composer_trigger(Picker::Model, window, cx)
            }));
        let p = self.palette;
        let mode_open = self.composer_ui.picker.opened_by(Picker::Mode);
        let color = if *current_mode == Mode::BypassPermissions {
            p.accent_text
        } else if mode_open {
            p.ink
        } else {
            p.faint
        };
        let mode = Button::new("composer-mode").cursor_pointer()
            .track_focus(&self.composer_triggers.mode)
            .group("composer-mode-hover")
            .small()
            .ghost()
            .h(px(28.))
            .when(mode_open, |button| button.bg(p.soft))
            .accessibility_label(trf("Permission mode, {mode}", &[("mode", &mode_name)]))
            .tooltip(trf("Permission mode: {mode}. {desc} (Shift+Tab cycles)", &[
                ("mode", &mode_name), ("desc", &desc),
            ]))
            .child(
                div()
                    .id("composer-mode-label")
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(self.text_scale.reading_size(TypeRole::Ui))
                    .text_color(color)
                    .group_hover("composer-mode-hover", |label| label.text_color(p.ink))
                    .child(
                        crate::dock::path_icon(14,
                            "M7 1.6 2.6 3.2v3.3c0 2.7 1.9 4.9 4.4 5.9 2.5-1 4.4-3.2 4.4-5.9V3.2z")
                            .size(px(14.)),
                    )
                    .children(
                        (!narrow || *current_mode == Mode::BypassPermissions).then(|| {
                            div().when(mode_pending, |label| label.opacity(0.55)).child(if mode == "Accept edits" {
                                tr("Edits")
                            } else {
                                mode_name
                            })
                        }),
                    ),
            )
            .disabled(!self.can_write())
            .on_click(cx.listener(|app, _, window, cx| {
                app.toggle_composer_trigger(Picker::Mode, window, cx)
            }));
        let anchors = &self.composer_triggers.anchors;
        let mode = div()
            .id("composer-mode-state").role(gpui::Role::Group)
            .a11y_synthetic_children(move |tree| {
                if mode_pending { tree.parent_node().set_busy(); }
            })
            .relative()
            .child(mode)
            .child(super::anchor_probe(anchors, |a| &a.mode))
            .into_any_element();
        if compact && narrow {
            self.composer_account(narrow, cx).into_iter().chain([mode]).collect()
        } else {
            let model = div()
                .id("composer-model-state").role(gpui::Role::Group)
                .a11y_synthetic_children(move |tree| {
                    if model_pending { tree.parent_node().set_busy(); }
                })
                .relative()
                .min_w_0()
                .child(model)
                .child(super::anchor_probe(anchors, |a| &a.model));
            self.composer_account(narrow, cx).into_iter().chain([model.into_any_element(), mode]).collect()
        }
    }

    // The plan limits of the open session's Claude account.
    pub(crate) fn current_limits(&self) -> Option<&crate::protocol::Limits> {
        let account = self.store.selected().and_then(|session| session.account_id.as_deref());
        self.panel_ui.limits.get(account.unwrap_or("main"))
    }

    // Which Claude account this session runs on; hidden while there is only one.
    fn composer_account(&self, narrow: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let session = self.store.selected()?;
        let id = session.account_id.clone()?;
        let account = self.panel_ui.accounts.iter().flatten().find(|account| account.id == id);
        let name = account.map(|account| &account.name).or(session.account_name.as_ref())?;
        let name = crate::panels::claude_accounts::account_name(&id, name);
        let out = account.is_some_and(|account| account.logged_in == Some(false));
        let label = trf(if out { "Sign in to {name}" } else { "Account: {name}" }, &[("name", &name)]);
        Some(Button::new("composer-account").cursor_pointer().small().ghost().h(px(28.))
            .accessibility_label(label.clone())
            .tooltip(label.clone())
            .child(div().flex().items_center().gap(px(5.)).min_w_0()
                .text_size(self.text_scale.reading_size(TypeRole::Ui))
                .text_color(if out { self.palette.amber } else { self.palette.faint })
                .child(crate::dock::path_icon(14, crate::panels::claude_accounts::PERSON).size(px(13.)))
                .children((out || !narrow).then(|| div().max_w(px(if out { 220. } else { 150. })).truncate().child(if out { label } else { name }))))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.panel_ui.account_wanted = Some(id.clone());
                app.show_account_settings(window, cx);
            }))
            .into_any_element())
    }

    pub(super) fn composer_mode_index(&self) -> Option<usize> {
        let (displayed, _) = self.displayed_composer_mode()?;
        MODES.iter().position(|(mode, _, _)| mode == displayed)
    }

    pub(super) fn render_composer_modes(&self, cx: &Context<Self>) -> AnyElement {
        let current = self.composer_mode_index();
        let highlight = self.composer_ui.picker.highlight(current);
        let scroll = self.composer_ui.picker.scroll.clone();
        div()
            .id("composer-mode-rows")
            .relative()
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .child(self.render_model_highlight(scroll, highlight))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(self.palette.faint)
                    .child(tr("Permissions"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(self.composer_kbd("⇧⇥").mr(px(5.)))
                            .child(tr("cycles")),
                    ),
            )
            .children(MODES.iter().enumerate().map(|(index, (_, label, desc))| {
                self.composer_menu_row(
                    ("mode-option", index),
                    None,
                    tr(label),
                    Some(tr(desc).into()),
                    Some(self.composer_check_side(current == Some(index), Some(index))),
                    false,
                    (15., 13.),
                )
                .role(gpui::Role::MenuItemRadio)
                .aria_label(tr(label))
                .aria_toggled(if current == Some(index) { gpui::accesskit::Toggled::True } else { gpui::accesskit::Toggled::False })
                .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                    app.hover_composer_row(index, *on, cx)
                }))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.activate_composer_row(index, window, cx)
                }))
            }))
            .into_any_element()
    }

    fn render_model_highlight(&self, scroll: gpui::ScrollHandle, index: Option<usize>) -> impl gpui::IntoElement + use<> {
        let motion = self.composer_ui.picker.row_highlight.clone();
        let blink = self.composer_ui.picker.picked.map(|(_, started)| started);
        let color = self.palette.soft;
        let lite = self.lite_mode();
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let Some((index, child, surface)) = index.and_then(|index| {
                    Some((index, scroll.bounds_for_item(index + 2)?, scroll.bounds_for_item(0)?))
                }) else {
                    motion.set(None);
                    return;
                };
                let target = gpui::Bounds::new(child.origin - surface.origin, child.size);
                let now = Instant::now();
                let animate = !lite && !cx.reduce_motion() && window.is_visible();
                let previous = motion.get();
                let state = match previous {
                    Some(old) if animate && old.index != index => {
                        RowHighlight { index, from: old.sample(now), target, started: now }
                    }
                    Some(old) if animate && old.target == target && old.index == index => old,
                    _ => RowHighlight { index, from: target, target, started: now },
                };
                motion.set(Some(state));
                let moving = state.from != state.target && state.started.elapsed() < Duration::from_millis(200);
                let blinking = animate && blink.is_some_and(|start| start.elapsed() < Duration::from_millis(90));
                if animate && (moving || blinking) {
                    window.request_animation_frame();
                }
                if !blinking {
                    let frame = if animate && moving { state.sample(now) } else { target };
                    let frame = gpui::Bounds::new(bounds.origin + frame.origin, frame.size);
                    window.paint_quad(gpui::quad(frame, px(8.), color, px(0.), color, gpui::BorderStyle::Solid));
                }
            },
        ).absolute().inset_0()
    }

    pub(super) fn render_composer_efforts(&self, window: &gpui::Window, cx: &Context<Self>) -> Option<AnyElement> {
        let (_, effort, _) = self.displayed_composer_model()?;
        let desktop = cx.weak_entity();
        self.render_effort_slider(self.composer_efforts(), effort, Some((window, cx)), move |effort, cx| {
            let _ = desktop.update(cx, |app, cx| {
                if let Some((model, _, _)) = app.displayed_composer_model() {
                    app.set_composer_model(model.to_owned(), effort);
                    cx.notify();
                }
            });
        })
    }

    pub(crate) fn render_model_efforts(
        &self,
        efforts: &[Effort],
        current: &Effort,
        pick: impl Fn(Effort, &mut gpui::App) + Clone + 'static,
    ) -> Option<AnyElement> {
        self.render_effort_slider(efforts, current, None, pick)
    }

    fn render_effort_slider(
        &self,
        efforts: &[Effort],
        current: &Effort,
        context: Option<(&gpui::Window, &Context<Self>)>,
        pick: impl Fn(Effort, &mut gpui::App) + Clone + 'static,
    ) -> Option<AnyElement> {
        if efforts.is_empty() {
            return None;
        }
        let at = efforts
            .iter()
            .position(|effort| effort == current)
            .unwrap_or(0);
        let cx = context.map(|(_, cx)| cx);
        let preview = cx.and(self.composer_ui.settings.effort_preview)
            .filter(|&index| index < efforts.len());
        let displayed = &efforts[preview.unwrap_or(at)];
        let hint = match displayed {
            Effort::Low => tr("Quick answers"),
            Effort::Medium => tr("Balanced"),
            Effort::High => tr("Thinks it through"),
            Effort::Xhigh => tr("Very thorough, slower"),
            Effort::Max => tr("Everything it has"),
            Effort::Ultra => tr("Deepest, hands parts to helper agents"),
            _ => "",
        };
        let p = self.palette;
        let track = p.appearance.color("--track").unwrap_or(p.line2);
        let dot = p.appearance.color("--dot").unwrap_or(p.line2);
        let now = Instant::now();
        let motion = context.filter(|(window, cx)| window.is_visible() && !cx.reduce_motion() && !self.lite_mode());
        let steps = efforts.len().saturating_sub(1).max(1) as f32;
        let key_pick = pick.clone();
        let left = efforts[at.saturating_sub(1)].clone();
        let right = efforts[(at + 1).min(efforts.len() - 1)].clone();
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(self.composer_menu_separator())
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_baseline()
                        .px(px(10.))
                        .pt(px(4.))
                        .pb(px(8.))
                        .text_size(px(13.5))
                        .line_height(px(20.))
                        .child(tr("Effort"))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(format!("{} · {hint}", effort_name(displayed))),
                        ),
                )
                .child(
                    div()
                        .id("composer-effort")
                        .role(gpui::Role::Slider)
                        .aria_label(tr("Effort"))
                        .aria_value(effort_name(current).to_owned())
                        .mx(px(10.))
                        .h(px(30.))
                        .flex()
                        .items_end()
                        .gap(px(4.))
                        .when_some(cx, |slider, cx| {
                            slider
                                .track_focus(&self.composer_triggers.effort)
                                .tab_stop(true)
                                .rounded(px(4.))
                                .focus_visible(|style| style.border_1().border_color(p.accent))
                                .on_hover(cx.listener(|app, inside: &bool, _, cx| {
                                    if !inside && app.composer_ui.settings.effort_preview.take().is_some() {
                                        cx.notify();
                                    }
                                }))
                                .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                                    let next = match event.keystroke.key.as_str() {
                                        "left" => &left,
                                        "right" => &right,
                                        _ => return,
                                    };
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    key_pick(next.clone(), cx);
                                })
                        })
                        .children(efforts.iter().enumerate().map(|(index, effort)| {
                            let label = effort_name(effort);
                            let effort = effort.clone();
                            let pick = pick.clone();
                            let target = match preview {
                                Some(preview) if index <= preview => p.ink,
                                Some(_) if index <= at => dot,
                                None if index <= at => p.ink,
                                _ => track,
                            };
                            let color = self.composer_ui.settings.effort_fill.get(index).zip(context)
                                .map_or(target, |(slot, (window, _))| {
                                    let previous = slot.get();
                                    let fill = match (motion, previous) {
                                        (Some(_), Some(old)) if old.to == target => old,
                                        (Some(_), Some(old)) => EffortFill { from: old.sample(now), to: target, started: now },
                                        _ => EffortFill { from: target, to: target, started: now },
                                    };
                                    slot.set(Some(fill));
                                    if fill.from != target && now.duration_since(fill.started) < Duration::from_millis(120) {
                                        window.request_animation_frame();
                                        fill.sample(now)
                                    } else {
                                        target
                                    }
                                });
                            div()
                                .id(("effort-option", index))
                                .flex_1()
                                .h_full()
                                .flex()
                                .items_end()
                                .cursor_pointer()
                                .aria_label(label.to_owned())
                                .when_some(cx, |bar, cx| {
                                    bar.on_mouse_move(cx.listener(move |app, _, _, cx| {
                                        if app.composer_ui.settings.effort_preview != Some(index) {
                                            app.composer_ui.settings.effort_preview = Some(index);
                                            cx.notify();
                                        }
                                    }))
                                })
                                .child(
                                    div()
                                        .w_full()
                                        .h(px((8. + index as f32 * 20. / steps).round()))
                                        .rounded(px(3.))
                                        .bg(color),
                                )
                                .on_click(move |_, _, cx| pick(effort.clone(), cx))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .px(px(10.))
                        .py(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(p.faint)
                        .child(tr("faster"))
                        .child(tr("deeper")),
                )
                .into_any_element(),
        )
    }

    // The web `.set-seg.sm` segmented control.
    fn composer_segments<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        value: &T,
        options: Vec<(T, &'static str, bool)>,
        cx: &Context<Self>,
        pick: fn(&mut Self, T, &mut Context<Self>),
    ) -> Div {
        let desktop = cx.weak_entity();
        self.render_segments(id, value, options, move |option, cx| {
            let _ = desktop.update(cx, |app, cx| {
                pick(app, option, cx);
                cx.notify();
            });
        })
    }

    pub(crate) fn render_segments<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        value: &T,
        options: Vec<(T, &'static str, bool)>,
        pick: impl Fn(T, &mut gpui::App) + Clone + 'static,
    ) -> Div {
        let p = self.palette;
        div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(p.soft)
            .children(options.into_iter().enumerate().map(|(index, (option, label, enabled))| {
                let active = &option == value;
                div()
                    .id((id, index))
                    .h(px(24.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(if active { p.ink } else { p.muted })
                    .when(active, |segment| {
                        segment.bg(p.surface).shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)),
                        ])
                    })
                    .when(!enabled, |segment| segment.opacity(0.45))
                    .when(enabled && !active, |segment| segment.cursor_pointer())
                    .role(gpui::Role::RadioButton)
                    .aria_label(label)
                    .child(label)
                    .when(enabled && !active, |segment| {
                        let pick = pick.clone();
                        segment.on_click(move |_, _, cx| pick(option.clone(), cx))
                    })
            }))
    }

    fn composer_switch(&self, on: bool) -> Div {
        let p = self.palette;
        div()
            .relative()
            .flex_none()
            .w(px(34.))
            .h(px(20.))
            .rounded_full()
            .bg(if on { p.accent } else { p.appearance.color("--track").unwrap_or(p.line2) })
            .when(!on, |track| track.border_1().border_color(p.muted))
            .child(
                div()
                    .absolute()
                    .top(px(if on { 2. } else { 1. }))
                    .left(px(if on { 16. } else { 1. }))
                    .size(px(16.))
                    .rounded_full()
                    .bg(p.surface)
                    .shadow(vec![gpui::BoxShadow::new(
                        px(0.),
                        px(1.),
                        gpui::black().opacity(0.18),
                    )
                    .blur_radius(px(2.))]),
            )
    }

    pub(super) fn composer_model_rows(&self, query: &str) -> (Vec<Model>, Option<usize>) {
        let Some(session) = self.store.selected() else {
            return (Vec::new(), None);
        };
        let provider = self.composer_ui.settings.viewing.as_ref().unwrap_or(&session.provider);
        let models: Vec<Model> = self.model_catalog(provider, query).0.cloned().collect();
        let displayed = self.displayed_composer_model().map_or(session.model.as_str(), |(model, _, _)| model);
        let checked = models.iter().position(|model| model.matches(displayed));
        (models, checked)
    }

    pub(crate) fn model_catalog<'a>(
        &'a self,
        provider: &Provider,
        query: &str,
    ) -> (impl Iterator<Item = &'a Model>, Option<SharedString>) {
        let note = match self.composer_ui.settings.catalogs.get(provider) {
            None => Some(tr("Loading models…").into()),
            Some(catalog) => catalog.error.clone().map(SharedString::from),
        };
        (self.composer_ui.settings.visible_models(provider, query), note)
    }

    pub(crate) fn render_model_option(
        &self,
        model: &Model,
        index: usize,
        selected: bool,
        highlight: bool,
        shortcut: Option<usize>,
    ) -> Stateful<Div> {
        let description = model.description.lines().next().unwrap_or_default();
        let description: SharedString = if description.chars().count() > 60 {
            let cut: String = description.chars().take(57).collect();
            let cut = cut.rsplit_once(char::is_whitespace).map_or(cut.as_str(), |(head, _)| head);
            format!("{}…", cut.trim_end()).into()
        } else {
            description.to_owned().into()
        };
        self.composer_menu_row(
            ("model-option", index),
            None,
            model.name.clone(),
            (!description.is_empty()).then_some(description),
            Some(self.composer_check_side(selected, shortcut)),
            highlight,
            (13.5, 12.),
        )
        .role(gpui::Role::MenuItemRadio)
        .aria_label(model.name.clone())
    }

    pub(super) fn pick_composer_model_row(&mut self, index: usize, query: &str, cx: &mut Context<Self>) {
        if let Some(model) = self.composer_model_rows(query).0.get(index).cloned() {
            self.select_composer_model(&model);
            cx.notify();
        }
    }

    // Children of the model popover, in the web `.model-pop` order.
    pub(super) fn render_composer_models(
        &self,
        query: &str,
        search: Option<&Entity<InputState>>,
        window: &gpui::Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(session) = self.store.selected() else {
            return Vec::new();
        };
        let p = self.palette;
        let settings = &self.composer_ui.settings;
        let provider = settings.viewing.clone().unwrap_or(session.provider.clone());
        let catalog = settings.catalogs.get(&provider);
        let (models, checked) = self.composer_model_rows(query);
        let highlight = self.composer_ui.picker.highlight(checked);
        let caption = |text: SharedString| {
            div()
                .px(px(10.))
                .pt(px(2.))
                .pb(px(6.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(p.muted)
                .whitespace_normal()
                .child(text)
        };
        let mut children = vec![
            div()
                .flex()
                .flex_none()
                .px(px(4.))
                .pt(px(4.))
                .pb(px(6.))
                .child(self.composer_segments(
                    "composer-provider",
                    &provider,
                    PROVIDERS.iter().map(|(option, name)| (option.clone(), *name, true)).collect(),
                    cx,
                    |app, provider, _| app.load_composer_models(provider),
                ))
                .into_any_element(),
        ];
        children.extend(search.map(|search| {
            div()
                .flex_none()
                .mt(px(2.))
                .mb(px(4.))
                .h(px(34.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .bg(p.soft)
                .text_size(px(12.6))
                .child(
                    Input::new(search)
                        .appearance(false)
                        .w_full()
                        .h(px(34.))
                        .px(px(0.))
                        .py(px(0.))
                        .text_size(px(12.6))
                        .aria_label(tr("Search models")),
                )
                .into_any_element()
        }));
        let note = match catalog {
            None => Some(SharedString::from(tr("Loading models…"))),
            Some(catalog) => catalog.error.clone().map(SharedString::from),
        }
        .or_else(|| models.is_empty().then(|| tr("No models found").into()));
        let list = div()
            .id("composer-model-list")
            .track_scroll(&settings.model_scroll)
            .overflow_y_scroll()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.render_model_highlight(settings.model_scroll.clone(), highlight))
            .child(
                div()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.faint)
                    .child(PROVIDERS.iter().find(|(option, _)| *option == provider).map_or(tr("Models"), |(_, name)| *name)),
            )
            .children(models.iter().enumerate().map(|(index, model)| {
                self.render_model_option(model, index, checked == Some(index), false, (index < 9).then_some(index))
                .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                    app.hover_composer_row(index, *on, cx)
                }))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.activate_composer_row(index, window, cx)
                }))
            }))
            .children(note.map(caption));
        children.push(
            div()
                .relative()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(list)
                .child(Self::overlay_list_fade(settings.model_scroll.clone(), p.surface, 28.))
                .into_any_element(),
        );
        if catalog.is_some_and(|catalog| catalog.error.is_some()) {
            children.push(
                self.composer_menu_row("composer-retry-models", None, tr("Retry loading models"), None, None, false, (13.5, 12.))
                    .flex_none()
                    .hover(|row| row.bg(p.soft))
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(provider) = app.composer_ui.settings.viewing.clone() {
                            app.composer_ui.settings.catalogs.remove(&provider);
                            app.load_composer_models(provider);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }
        if session.provider == Provider::Codex {
            let speed = session.speed.clone().unwrap_or(CodexSpeed::Standard);
            let available = settings.model(&Provider::Codex, &session.model).is_some_and(|m| m.fast);
            let mut options = vec![(CodexSpeed::Standard, tr("Standard"), true)];
            if available || speed == CodexSpeed::Fast {
                options.push((CodexSpeed::Fast, if available { tr("Fast") } else { tr("Fast unavailable") }, available));
            }
            children.push(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(self.composer_menu_separator())
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .px(px(10.))
                            .pt(px(4.))
                            .pb(px(8.))
                            .text_size(px(13.5))
                            .child(tr("Speed"))
                            .child(self.composer_segments(
                                "composer-session-speed",
                                &speed,
                                options,
                                cx,
                                |app, speed, _| {
                                    if let Some(session_id) = app.store.current.clone().filter(|_| app.can_write()) {
                                        app.request(ClientMessage::SetSpeed {
                                            session_id,
                                            speed,
                                            req: Some(format!("composer-{}", rand::random::<u64>())),
                                        });
                                    }
                                },
                            )),
                    )
                    .into_any_element(),
            );
        }
        if matches!(session.provider, Provider::Claude | Provider::Codex)
            && let Some((installed, available)) = settings.agent_fast
            && installed
        {
            let speed = session.codex_agent_speed.clone().unwrap_or(CodexSpeed::Standard);
            children.push(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(self.composer_menu_separator())
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .px(px(10.))
                            .pt(px(4.))
                            .pb(px(8.))
                            .text_size(px(13.5))
                            .child(tr("Codex agents"))
                            .child(self.composer_segments(
                                "composer-agent-speed",
                                &speed,
                                vec![
                                    (CodexSpeed::Standard, tr("Standard"), true),
                                    (CodexSpeed::Fast, tr("Fast"), available),
                                ],
                                cx,
                                |app, speed, _| {
                                    if let Some(session_id) = app.store.current.clone().filter(|_| app.can_write()) {
                                        app.request(ClientMessage::SetCodexAgentSpeed {
                                            session_id,
                                            speed,
                                            req: Some(format!("composer-{}", rand::random::<u64>())),
                                        });
                                    }
                                },
                            )),
                    )
                    .child(caption(if available {
                        tr("Fast uses more of your Codex plan.").into()
                    } else {
                        tr("Fast is unavailable for the default Codex agent model.").into()
                    }))
                    .into_any_element(),
            );
        }
        children.extend(self.render_composer_efforts(window, cx));
        if session.provider == Provider::Claude && provider == Provider::Claude {
            let on = session.advisor == Some(true);
            children.push(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(self.composer_menu_separator())
                    .child(
                        div()
                            .id("composer-fable-advisor")
                            .role(gpui::Role::Switch)
                            .aria_label(tr("Fable advisor"))
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .px(px(10.))
                            .pt(px(6.))
                            .pb(px(8.))
                            .rounded(px(9.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(div().text_size(px(13.5)).line_height(px(20.)).child(tr("Fable advisor")))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .text_color(p.muted)
                                            .child(tr("Claude asks Fable at key moments")),
                                    ),
                            )
                            .child(self.composer_switch(on))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(session_id) = app.store.current.clone().filter(|_| app.can_write()) {
                                    app.request(ClientMessage::SetAdvisor {
                                        session_id,
                                        on: !on,
                                        req: Some(format!("composer-{}", rand::random::<u64>())),
                                    });
                                    cx.notify();
                                }
                            })),
                    )
                    .children(on.then(|| {
                        div()
                            .mx(px(10.))
                            .mb(px(6.))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .bg(p.amber_bg)
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .whitespace_normal()
                            .child(tr("Each review reads the whole conversation again, so it costs more as the chat grows."))
                    }))
                    .into_any_element(),
            );
        }
        children
    }

    pub(super) fn composer_kbd(&self, key: impl Into<SharedString>) -> Div {
        let p = self.palette;
        div()
            .flex_none()
            .font_family(CODE_FONT)
            .text_size(px(12.))
            .line_height(px(15.))
            .px(px(5.))
            .rounded(px(5.))
            .border_1()
            .border_b_2()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .child(key.into())
    }

    // The web `.mi` row: title over a muted line, an optional icon, and a side column.
    pub(super) fn composer_menu_row(
        &self,
        id: impl Into<ElementId>,
        icon: Option<Icon>,
        title: impl Into<SharedString>,
        detail: Option<SharedString>,
        side: Option<AnyElement>,
        highlight: bool,
        (title_size, detail_size): (f32, f32),
    ) -> Stateful<Div> {
        let p = self.palette;
        let has_icon = icon.is_some();
        div()
            .id(id)
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(highlight, |row| row.bg(p.soft))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .text_size(px(title_size))
                            .line_height(px(title_size * 1.5))
                            .text_color(p.ink)
                            .children(icon.map(|icon| icon.size(px(14.)).text_color(p.muted)))
                            .child(div().min_w_0().child(title.into())),
                    )
                    .children(detail.map(|detail| {
                        div()
                            .when(has_icon, |line| line.pl(px(23.)))
                            .whitespace_normal()
                            .text_size(px(detail_size))
                            .line_height(px((detail_size * 1.3).round()))
                            .text_color(p.muted)
                            .child(detail)
                    })),
            )
            .children(side.map(|side| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(p.faint)
                    .child(side)
            }))
    }

    // Check slot and number chip on the right of a picker row.
    pub(super) fn composer_check_side(&self, checked: bool, key: Option<usize>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(12.)).flex_none().when(checked, |slot| {
                slot.child(
                    menu_icon(12, "M2.5 6.2l2.3 2.3 4.7-5", 1.6)
                        .size(px(12.))
                        .text_color(self.palette.accent_text),
                )
            }))
            .children(key.map(|key| self.composer_kbd((key + 1).to_string()).mr(px(5.))))
            .into_any_element()
    }

    pub(super) fn composer_menu_separator(&self) -> Div {
        // 6px margins around a 1px line; the extra top pixel absorbs the web rows' fractional heights.
        div().mx(px(4.)).mt(px(7.)).mb(px(6.)).h(px(1.)).flex_none().bg(self.palette.soft)
    }

    pub(super) fn composer_option(
        &self,
        id: (&'static str, usize),
        title: impl Into<gpui::SharedString>,
        detail: impl Into<gpui::SharedString>,
        selected: bool,
    ) -> Button {
        let detail = detail.into();
        let title = title.into();
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(2.))
            .child(div().w_full().truncate().child(title.clone()));
        let button = Button::new(id).cursor_pointer()
            .ghost()
            .selected(selected)
            .w_full()
            .h_auto()
            .min_h(px(30.))
            .py(px(4.))
            .accessibility_label(title)
            .child(if detail.is_empty() {
                content
            } else {
                content.child(
                    div()
                        .w_full()
                        .truncate()
                        .text_color(self.palette.muted)
                        .text_size(px(12.))
                        .child(detail),
                )
            });
        if selected {
            button.bg(self.palette.soft)
        } else {
            button
        }
    }
}
