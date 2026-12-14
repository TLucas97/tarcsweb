//! Content tools (marketing media): providers in Settings → Integrations, the Assets side tab,
//! and the job and review cards. Mirrors web/src/content/.

mod assets;
mod job;
mod media;
mod providers;
mod review;

pub(crate) use job::job_card;
pub(crate) use media::assets_icon;
pub(crate) use providers::ProvidersSection;
pub(crate) use review::review_card;

use crate::{
    protocol::{ClientMessage, ContentAssetView, ContentJob, ContentProviderView, ServerMessage},
    shell::Desktop,
    theme::{CODE_FONT, Palette, TextScale, TypeRole},
};
use gpui::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div, px,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use crate::i18n::{tr, trf};

// Caps match web/src/content/state.ts: jobs and assets seen this app life, oldest first out.
const JOBS_MAX: usize = 200;
const ASSETS_MAX: usize = 400;
const REPLIES_MAX: usize = 20;
const ASKED_MAX: usize = 50;
// A folder's asset list is asked again only after this long.
const ASK_AGAIN: Duration = Duration::from_secs(5);

pub(crate) struct AssetList {
    pub folder: String,
    pub project: String,
    pub ids: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Store {
    pub providers: Option<Vec<ContentProviderView>>,
    replies: VecDeque<(String, Option<String>)>,
    providers_asked: Option<Instant>,
    pub list: Option<AssetList>,
    pub by_id: HashMap<String, ContentAssetView>,
    by_id_order: VecDeque<String>,
    pub jobs: HashMap<String, ContentJob>,
    jobs_order: VecDeque<String>,
    asked: VecDeque<(String, Instant)>,
    fixture: bool,
}

impl Store {
    pub fn reply(&self, id: &str) -> Option<&Option<String>> {
        self.replies.iter().rev().find(|(r, _)| r == id).map(|(_, error)| error)
    }

    fn keep_asset(&mut self, asset: ContentAssetView) {
        self.by_id_order.retain(|id| id != &asset.id);
        self.by_id_order.push_back(asset.id.clone());
        self.by_id.insert(asset.id.clone(), asset);
        while self.by_id_order.len() > ASSETS_MAX {
            if let Some(old) = self.by_id_order.pop_front() {
                self.by_id.remove(&old);
            }
        }
    }

    fn apply(&mut self, message: &ServerMessage) {
        match message {
            ServerMessage::ContentProviders { providers, reply } => {
                self.providers = Some(providers.clone());
                if let Some(reply) = reply {
                    self.replies.push_back((reply.id.clone(), reply.error.clone()));
                    if self.replies.len() > REPLIES_MAX {
                        self.replies.pop_front();
                    }
                }
            }
            ServerMessage::ContentAssets { folder, project, assets } => {
                let mut sorted = assets.iter().collect::<Vec<_>>();
                sorted.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
                let ids = sorted.iter().map(|a| a.id.clone()).collect();
                for asset in assets {
                    self.keep_asset(asset.clone());
                }
                self.list = Some(AssetList { folder: folder.clone(), project: project.clone(), ids });
            }
            ServerMessage::ContentAsset { asset } => {
                if let Some(list) = self.list.as_mut().filter(|list| list.project == asset.project) {
                    list.ids.retain(|id| id != &asset.id);
                    list.ids.insert(0, asset.id.clone());
                }
                self.keep_asset(asset.clone());
            }
            ServerMessage::ContentJob { job } => {
                self.jobs_order.retain(|id| id != &job.id);
                self.jobs_order.push_back(job.id.clone());
                self.jobs.insert(job.id.clone(), job.clone());
                while self.jobs_order.len() > JOBS_MAX {
                    if let Some(old) = self.jobs_order.pop_front() {
                        self.jobs.remove(&old);
                    }
                }
            }
            _ => {}
        }
    }

    // Capture fixture: `TARCSWEB_GPUI_CONTENT_FIXTURE` names a JSON array of server messages, read in isolated captures only.
    fn load_fixture(&mut self) {
        if self.fixture {
            return;
        }
        self.fixture = true;
        if std::env::var("WAYLAND_DISPLAY").as_deref() != Ok("tarcsweb-shot") {
            return;
        }
        let Some(path) = std::env::var_os("TARCSWEB_GPUI_CONTENT_FIXTURE") else { return };
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let Ok(messages) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else { return };
        for message in messages {
            if let Ok(message) = serde_json::from_value::<ServerMessage>(message) {
                self.apply(&message);
            }
        }
    }
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

pub(crate) fn with<R>(f: impl FnOnce(&Store) -> R) -> R {
    STORE.with_borrow_mut(|store| {
        store.load_fixture();
        f(store)
    })
}

pub(crate) fn observe(message: &ServerMessage) {
    if matches!(
        message,
        ServerMessage::ContentProviders { .. }
            | ServerMessage::ContentAssets { .. }
            | ServerMessage::ContentAsset { .. }
            | ServerMessage::ContentJob { .. }
    ) {
        STORE.with_borrow_mut(|store| store.apply(message));
    }
}

pub(crate) fn send(desktop: &WeakEntity<Desktop>, cx: &mut App, message: ClientMessage) -> bool {
    desktop.update(cx, |app, _| app.request(message)).unwrap_or(false)
}

/// Asks for a folder's assets unless the list is there or was asked for a moment ago.
pub(crate) fn want_assets(desktop: &WeakEntity<Desktop>, folder: &str, force: bool, cx: &mut App) {
    let due = STORE.with_borrow_mut(|store| {
        let fresh = store.list.as_ref().is_some_and(|list| list.folder == folder);
        let recent = store.asked.iter().any(|(f, at)| f == folder && at.elapsed() < ASK_AGAIN);
        if recent || (fresh && !force) {
            return false;
        }
        store.asked.retain(|(f, _)| f != folder);
        store.asked.push_back((folder.to_owned(), Instant::now()));
        if store.asked.len() > ASKED_MAX {
            store.asked.pop_front();
        }
        true
    });
    if due {
        let desktop = desktop.clone();
        let folder = folder.to_owned();
        cx.defer(move |cx| {
            send(&desktop, cx, ClientMessage::ContentAssetsLoad { folder });
        });
    }
}

/// Providers are read when Integrations shows them, at most every 20 seconds (the read includes balances).
pub(crate) fn want_providers(desktop: &WeakEntity<Desktop>, cx: &mut App) {
    let due = STORE.with_borrow_mut(|store| {
        if store.providers_asked.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) {
            return false;
        }
        store.providers_asked = Some(Instant::now());
        true
    });
    if due {
        let desktop = desktop.clone();
        cx.defer(move |cx| {
            if !send(&desktop, cx, ClientMessage::ContentProvidersLoad) {
                STORE.with_borrow_mut(|store| store.providers_asked = None);
            }
        });
    }
}

/// Micro-USD as "$1.20" (pt-BR "US$ 1,20"); amounts under a cent keep up to four decimals.
pub(crate) fn usd(micro: f64) -> String {
    let value = micro / 1e6;
    let mut text = if micro > 0. && micro < 10_000. {
        let fine = format!("{value:.4}");
        let trimmed = fine.trim_end_matches('0');
        let decimals = trimmed.split('.').nth(1).map_or(0, str::len);
        if decimals < 2 { format!("{value:.2}") } else { trimmed.to_owned() }
    } else {
        format!("{value:.2}")
    };
    if crate::i18n::pt_br() {
        text = text.replace('.', ",");
        format!("US$ {text}")
    } else {
        format!("${text}")
    }
}

pub(crate) fn bytes_text(bytes: f64) -> String {
    if bytes < 1024. {
        format!("{bytes:.0} B")
    } else if bytes < 1_048_576. {
        format!("{:.0} KB", bytes / 1024.)
    } else {
        format!("{:.1} MB", bytes / 1_048_576.)
    }
}

pub(crate) fn when(ms: f64) -> String {
    use crate::conversation::local_time::{clock, month_day, same_day};
    let time = clock(ms).unwrap_or_default();
    if same_day(ms, crate::display_time::now()) {
        trf("today {time}", &[("time", &time)])
    } else {
        format!("{} {time}", month_day(ms).unwrap_or_default())
    }
}

/// m:ss.cc, for anchors.
pub(crate) fn stamp(seconds: f64) -> String {
    let cs = (seconds.max(0.) * 100.).round() as u64;
    format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

pub(crate) fn green(p: Palette) -> Hsla {
    p.appearance.color("--green").unwrap_or(p.accent_text)
}

pub(crate) fn surface2(p: Palette) -> Hsla {
    p.appearance.color("--surface2").unwrap_or(p.soft)
}

/// The card shell every content card shares: tool chip, title, an end slot, then the body.
pub(crate) fn frame(
    p: Palette,
    scale: TextScale,
    tool: &str,
    title: String,
    end: Option<AnyElement>,
    body: impl IntoElement,
) -> gpui::Stateful<Div> {
    div()
        .id("content-card")
        .role(Role::Group)
        .aria_label(title.clone())
        .w(px(720.))
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .bg(p.surface)
        .text_color(p.ink)
        .text_size(scale.reading_size(TypeRole::Ui))
        .line_height(px(21. * scale.multiplier()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(7.))
                .border_b_1()
                .border_color(p.line)
                .bg(surface2(p))
                .text_size(scale.reading_size(TypeRole::Meta))
                .child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .rounded(px(5.))
                        .bg(p.soft)
                        .text_color(p.muted)
                        .font_family(CODE_FONT)
                        .text_size(scale.reading_size(TypeRole::Caption))
                        .child(tool.to_owned()),
                )
                .child(div().flex_1().min_w_0().truncate().child(title))
                .children(end),
        )
        .child(body)
}

/// A small status pill.
pub(crate) fn chip(_: Palette, scale: TextScale, text: impl Into<gpui::SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(8.))
        .py(px(1.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(scale.reading_size(TypeRole::Caption))
        .child(text.into())
}

pub(crate) fn muted(p: Palette, text: impl Into<gpui::SharedString>) -> Div {
    div().text_color(p.muted).child(text.into())
}

pub(crate) fn row() -> Div {
    div().flex().items_center().gap(px(8.)).min_w_0()
}
