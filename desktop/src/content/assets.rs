//! Side tab: the current session's content assets, newest first; a row opens its revisions, player and notes
//! (web/src/content/AssetsPane.tsx).

use super::{Desktop, media, muted, row, send, tr, trf, usd, want_assets, when};
use crate::{
    protocol::{ClientMessage, ContentAssetView, ContentAssetViewKind, ContentNoteAuthor},
    theme::{CODE_FONT, Palette, TextScale, TypeRole},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _,
    button::Button,
    input::{Input, InputEvent, InputState},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Video,
    Image,
    Audio,
}

const FILTERS: [(Filter, &str); 4] = [(Filter::All, "All"), (Filter::Video, "Video"), (Filter::Image, "Images"), (Filter::Audio, "Audio")];

fn matches(filter: Filter, kind: &ContentAssetViewKind) -> bool {
    match filter {
        Filter::All => true,
        Filter::Video => *kind == ContentAssetViewKind::Video,
        Filter::Image => *kind == ContentAssetViewKind::Image,
        Filter::Audio => *kind == ContentAssetViewKind::Audio,
    }
}

fn kind_name(kind: &ContentAssetViewKind) -> &'static str {
    match kind {
        ContentAssetViewKind::Video => tr("Video"),
        ContentAssetViewKind::Audio => tr("Audio"),
        _ => tr("Image"),
    }
}

struct AssetsUi {
    filter: Filter,
    folder: Option<String>,
    open: Option<String>,
    revision: Option<f64>,
    newest: Option<f64>,
    note: Entity<InputState>,
    hint: String,
    // The note count when Add was clicked; the asset message with one more note ends the wait.
    adding: Option<(String, usize)>,
    desktop: WeakEntity<Desktop>,
    _note: Subscription,
}

impl AssetsUi {
    fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.note.read(cx).value().trim().to_owned();
        let Some(id) = self.open.clone() else { return };
        let Some(asset) = super::with(|store| store.by_id.get(&id).cloned()) else { return };
        if text.is_empty() || self.adding.is_some() {
            return;
        }
        let revision = asset.revisions.iter().find(|r| Some(r.revision) == self.revision).or(asset.revisions.last()).map(|r| r.revision);
        let message = ClientMessage::ContentAssetNote { project: asset.project.clone(), asset_id: asset.id.clone(), revision, text };
        if send(&self.desktop, cx, message) {
            self.adding = Some((asset.id.clone(), asset.notes.len()));
            self.note.update(cx, |input, cx| input.set_value("", window, cx));
            cx.notify();
        }
    }
}

impl Desktop {
    pub(crate) fn render_assets(&self, cx: &Context<Self>) -> AnyElement {
        AssetsPane {
            desktop: cx.weak_entity(),
            folder: self.store.selected().map(|row| row.cwd.clone()),
            enabled: self.store.connected() && self.can_write(),
            palette: self.palette,
            scale: self.text_scale,
        }
        .into_any_element()
    }
}

#[derive(IntoElement)]
struct AssetsPane {
    desktop: WeakEntity<Desktop>,
    folder: Option<String>,
    enabled: bool,
    palette: Palette,
    scale: TextScale,
}

impl RenderOnce for AssetsPane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let scale = self.scale;
        let desktop = self.desktop.clone();
        let ui = window.use_keyed_state("content-assets", cx, |window, cx| {
            let note = cx.new(|cx| InputState::new(window, cx));
            let sub = cx.subscribe_in(&note, window, |this: &mut AssetsUi, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_note(window, cx);
                }
            });
            AssetsUi { filter: Filter::All, folder: None, open: None, revision: None, newest: None, note, hint: String::new(), adding: None, desktop, _note: sub }
        });
        if let Some(folder) = &self.folder
            && self.enabled
        {
            want_assets(&self.desktop, folder, ui.read(cx).folder.as_ref() != Some(folder), cx);
        }
        if ui.read(cx).folder != self.folder {
            let folder = self.folder.clone();
            ui.update(cx, |ui, _| {
                ui.folder = folder;
                ui.open = None;
                ui.adding = None;
            });
        }
        let (all, open_asset) = super::with(|store| {
            let all = store.list.as_ref().filter(|list| Some(&list.folder) == self.folder.as_ref()).map(|list| {
                list.ids.iter().filter_map(|id| store.by_id.get(id).cloned()).collect::<Vec<_>>()
            });
            (all, ui.read(cx).open.as_ref().and_then(|id| store.by_id.get(id).cloned()))
        });
        // A new revision arriving while open becomes the one shown; a note arriving ends the wait.
        if let Some(asset) = &open_asset {
            let newest = asset.revisions.last().map(|r| r.revision);
            let notes = asset.notes.len();
            ui.update(cx, |ui, _| {
                if ui.newest != newest {
                    ui.newest = newest;
                    ui.revision = newest;
                }
                if ui.adding.as_ref().is_some_and(|(id, count)| id == &asset.id && notes > *count) {
                    ui.adding = None;
                }
            });
            let shown = ui.read(cx).revision.or(newest).unwrap_or(1.);
            let placeholder = trf("Add a note to r{n}", &[("n", &shown)]);
            if ui.read(cx).hint != placeholder {
                let note = ui.read(cx).note.clone();
                note.update(cx, |input, cx| input.set_placeholder(placeholder.clone(), window, cx));
                ui.update(cx, |ui, _| ui.hint = placeholder);
            }
        }
        let state = ui.read(cx);
        let filter = state.filter;
        let count = |f: Filter| all.as_ref().map_or(0, |all| all.iter().filter(|a| matches(f, &a.kind)).count());
        let tabs = row().id("content-filters").gap(px(2.)).px(px(8.)).border_b_1().border_color(p.line).role(Role::TabList)
            .aria_label(tr("Filter by kind"))
            .children(FILTERS.iter().map(|(f, name)| {
                let on = *f == filter;
                let f = *f;
                let ui = ui.clone();
                div().id(SharedString::from(format!("content-filter-{name}"))).role(Role::Tab).aria_selected(on)
                    .relative().h(px(36.)).px(px(8.)).flex().items_center().gap(px(5.)).cursor_pointer()
                    .text_size(scale.reading_size(TypeRole::Ui))
                    .text_color(if on { p.ink } else { p.muted }).hover(|t| t.text_color(p.ink))
                    .child(tr(name))
                    .when(all.is_some(), |t| t.child(div().text_size(scale.reading_size(TypeRole::Caption)).text_color(p.faint).child(count(f).to_string())))
                    .when(on, |t| t.child(div().absolute().bottom(px(-1.)).left(px(8.)).right(px(8.)).h(px(2.)).rounded(px(2.)).bg(p.ink)))
                    .on_click(move |_, _, cx| ui.update(cx, |ui, cx| { ui.filter = f; cx.notify(); }))
            }));
        let empty = |text: &'static str| {
            div().flex().flex_col().items_center().gap(px(10.)).py(px(48.)).px(px(16.)).text_color(p.muted)
                .child(media::assets_icon().size(px(28.)))
                .child(div().text_size(scale.reading_size(TypeRole::Ui)).child(tr(text)))
                .into_any_element()
        };
        let body = match (&self.folder, &all) {
            (None, _) => empty("Open a session to see its assets"),
            (_, None) => div().flex().flex_col().children((0..3).map(|i| {
                row().gap(px(10.)).px(px(12.)).py(px(8.))
                    .child(div().size(px(44.)).rounded(px(7.)).bg(p.line2))
                    .child(div().w(px(180. - i as f32 * 30.)).h(px(14.)).rounded(px(5.)).bg(p.line2))
            })).into_any_element(),
            (_, Some(all)) => {
                let shown = all.iter().filter(|a| matches(filter, &a.kind)).collect::<Vec<_>>();
                if shown.is_empty() {
                    empty(if filter == Filter::All { "No assets in this project yet" } else { "No assets of this kind" })
                } else {
                    div().flex().flex_col().children(shown.into_iter().map(|asset| {
                        let open = state.open.as_ref() == Some(&asset.id);
                        let detail = open.then(|| self.detail(asset, &ui, state));
                        div().flex().flex_col().border_b_1().border_color(p.line)
                            .child(self.row_button(asset, open, &ui))
                            .children(detail)
                    })).into_any_element()
                }
            }
        };
        div()
            .id("content-assets-pane")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(tabs)
            .child(div().id("content-assets-list").flex_1().min_h_0().overflow_y_scroll().child(body))
    }
}

impl AssetsPane {
    fn row_button(&self, asset: &ContentAssetView, open: bool, ui: &Entity<AssetsUi>) -> impl IntoElement {
        let p = self.palette;
        let scale = self.scale;
        let cost = asset.revisions.iter().filter_map(|r| r.source.as_ref()?.cost_micro_usd).sum::<f64>();
        let revisions = asset.revisions.len();
        let notes = asset.notes.len();
        let mut meta = vec![
            kind_name(&asset.kind).to_owned(),
            trf(if revisions == 1 { "{n} revision" } else { "{n} revisions" }, &[("n", &revisions)]),
        ];
        if cost > 0. {
            meta.push(usd(cost));
        }
        if notes > 0 {
            meta.push(trf(if notes == 1 { "{n} note" } else { "{n} notes" }, &[("n", &notes)]));
        }
        let id = asset.id.clone();
        let ui = ui.clone();
        div()
            .id(SharedString::from(format!("content-asset-row:{}", asset.id)))
            .role(Role::Button)
            .aria_expanded(open)
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .py(px(8.))
            .cursor_pointer()
            .when(open, |el| el.bg(p.soft))
            .hover(|el| el.bg(p.hover))
            .child(media::Thumb {
                source: asset.revisions.last().map(media::Source::revision),
                size: 44.,
                desktop: self.desktop.clone(),
                palette: p,
            })
            .child(
                div().flex_1().min_w_0().flex().flex_col()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).text_size(scale.reading_size(TypeRole::Ui)).child(asset.title.clone()))
                    .child(muted(p, meta.join(" · ")).truncate().text_size(scale.reading_size(TypeRole::Meta))),
            )
            .child(muted(p, when(asset.updated_at)).flex_none().text_size(scale.reading_size(TypeRole::Caption)))
            .on_click(move |_, _, cx| {
                ui.update(cx, |ui, cx| {
                    ui.open = if ui.open.as_ref() == Some(&id) { None } else { Some(id.clone()) };
                    ui.newest = None;
                    ui.adding = None;
                    cx.notify();
                })
            })
    }

    fn detail(&self, asset: &ContentAssetView, ui: &Entity<AssetsUi>, state: &AssetsUi) -> AnyElement {
        let p = self.palette;
        let scale = self.scale;
        let rev = asset.revisions.iter().find(|r| Some(r.revision) == state.revision).or(asset.revisions.last());
        let fact = |label: &'static str, value: String, code: bool| {
            row().items_start().gap(px(10.)).text_size(scale.reading_size(TypeRole::Meta))
                .child(div().w(px(84.)).flex_none().text_color(p.muted).child(tr(label)))
                .child(div().flex_1().min_w_0().when(code, |el| el.font_family(CODE_FONT)).child(value))
        };
        let revisions = (asset.revisions.len() > 1).then(|| {
            row().id("content-revisions").gap(px(4.)).role(Role::RadioGroup).aria_label(tr("Revisions")).children(asset.revisions.iter().map(|r| {
                let on = Some(r.revision) == rev.map(|rev| rev.revision);
                let revision = r.revision;
                let ui = ui.clone();
                div().id(SharedString::from(format!("content-rev:{}:{}", asset.id, r.revision))).role(Role::RadioButton).aria_selected(on)
                    .px(px(8.)).py(px(1.)).rounded_full().cursor_pointer().font_family(CODE_FONT)
                    .text_size(scale.reading_size(TypeRole::Meta))
                    .border_1().border_color(if on { p.ink } else { p.line })
                    .bg(if on { p.ink } else { p.surface }).text_color(if on { p.bg } else { p.muted })
                    .child(format!("r{}", r.revision))
                    .on_click(move |_, _, cx| ui.update(cx, |ui, cx| { ui.revision = Some(revision); cx.notify(); }))
            }))
        });
        let player = rev.map(|rev| {
            div().w_full().max_w(px(560.)).rounded(px(10.)).border_1().border_color(p.line).bg(p.surface).overflow_hidden().child(media::Media {
                key: format!("asset:{}:{}", asset.id, rev.revision).into(),
                source: media::Source::revision(rev),
                title: asset.title.clone().into(),
                desktop: self.desktop.clone(),
                palette: p,
                anchor_target: Default::default(),
                marks: Vec::new(),
            })
        });
        let facts = rev.map(|rev| {
            let mut size = super::bytes_text(rev.bytes);
            if let (Some(w), Some(h)) = (rev.width, rev.height) {
                size.push_str(&format!(" · {w:.0}×{h:.0}"));
            }
            div().flex().flex_col().gap(px(3.))
                .children(rev.source.as_ref().map(|src| fact("Made with", match &src.model {
                    _ if src.provider == "local" => tr("Local").to_owned(),
                    Some(model) => format!("{} · {model}", src.provider),
                    None => src.provider.clone(),
                }, false)))
                // Imported local files (content_import) cost nothing, so they show no cost line.
                .children(rev.source.as_ref().filter(|src| src.provider != "local").and_then(|src| src.cost_micro_usd).map(|cost| {
                    fact("Cost", if cost > 0. { usd(cost) } else { tr("Free").to_owned() }, true)
                }))
                .child(fact("Size", size, true))
                .child(fact("Saved", when(rev.created_at), false))
        });
        let notes = (!asset.notes.is_empty()).then(|| {
            div().id("content-notes").flex().flex_col().gap(px(8.)).role(Role::List).aria_label(tr("Notes")).children(asset.notes.iter().map(|note| {
                div().flex().flex_col().gap(px(2.))
                    .child(row().gap(px(6.)).text_size(scale.reading_size(TypeRole::Caption)).text_color(p.muted)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.ink)
                            .child(if note.author == ContentNoteAuthor::Owner { tr("You") } else { tr("Agent") }))
                        .children(note.revision.map(|r| div().font_family(CODE_FONT).child(format!("r{r}"))))
                        .child(when(note.at)))
                    .child(div().text_size(scale.reading_size(TypeRole::Ui)).child(note.text.clone()))
            }))
        });
        let adding = state.adding.is_some();
        let note = state.note.clone();
        let add = {
            let ui = ui.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| ui.update(cx, |ui, cx| ui.add_note(window, cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(12.))
            .pb(px(14.))
            .pt(px(4.))
            .bg(p.soft)
            .children(revisions)
            .children(player)
            .children(facts)
            .children(notes)
            .child(
                row()
                    .child(div().flex_1().min_w_0().child(Input::new(&note).disabled(adding || !self.enabled)))
                    .child(if adding {
                        muted(p, tr("Adding…")).text_size(scale.reading_size(TypeRole::Meta)).into_any_element()
                    } else {
                        Button::new(SharedString::from(format!("content-note-add:{}", asset.id))).cursor_pointer()
                            .label(tr("Add note")).disabled(!self.enabled).on_click(add).into_any_element()
                    }),
            )
            .into_any_element()
    }
}
